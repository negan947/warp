use std::fs;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::process::{Child as StdChild, Command as StdCommand};
use std::time::{Duration, Instant};

use futures_lite::future::{block_on, poll_once};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

use super::Command;

struct ProcessGuard(StdChild);

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct LeafGuard(OwnedHandle);

impl LeafGuard {
    fn handle(&self) -> HANDLE {
        use std::os::windows::io::AsRawHandle;
        HANDLE(self.0.as_raw_handle())
    }
}

impl Drop for LeafGuard {
    fn drop(&mut self) {
        unsafe { TerminateProcess(self.handle(), 1) }.ok();
    }
}

#[test]
#[ignore = "child fixture launched only by the process ownership tests"]
#[expect(
    clippy::zombie_processes,
    reason = "The fixture must exit before its child; the outer test owns and reaps the child's job"
)]
fn owned_job_child_fixture() {
    let Ok(mode) = std::env::var("WARP_JOB_TEST_MODE") else {
        return;
    };
    if mode == "launcher" {
        StdCommand::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "r#async::job_tests::owned_job_child_fixture",
                "--ignored",
            ])
            .env("WARP_JOB_TEST_MODE", "leaf")
            .spawn()
            .unwrap();
        return;
    }
    if mode == "complete" {
        return;
    }
    fs::write(
        std::env::var_os("WARP_JOB_TEST_READY").unwrap(),
        std::process::id().to_string(),
    )
    .unwrap();
    std::thread::sleep(Duration::from_secs(30));
}

#[test]
fn canceling_output_kills_a_launchers_descendant_but_not_an_unrelated_process() {
    let temp = tempfile::tempdir().unwrap();
    let ready = temp.path().join("leaf-pid");
    let mut unrelated = ProcessGuard(
        StdCommand::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "r#async::job_tests::owned_job_child_fixture",
                "--ignored",
            ])
            .env("WARP_JOB_TEST_MODE", "leaf")
            .env("WARP_JOB_TEST_READY", temp.path().join("unrelated-pid"))
            .spawn()
            .unwrap(),
    );
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "r#async::job_tests::owned_job_child_fixture",
            "--ignored",
        ])
        .env("WARP_JOB_TEST_MODE", "launcher")
        .env("WARP_JOB_TEST_READY", &ready)
        .kill_on_drop(true);
    let mut output = Box::pin(command.output_in_job());
    assert!(block_on(poll_once(output.as_mut())).is_none());

    let end = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        if let Ok(pid) = fs::read_to_string(&ready)
            && let Ok(pid) = pid.parse::<u32>()
        {
            break pid;
        }
        assert!(
            Instant::now() < end,
            "owned launcher did not create its child"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let leaf = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) }.unwrap();
    let leaf = LeafGuard(unsafe { OwnedHandle::from_raw_handle(leaf.0) });
    assert_eq!(
        unsafe { WaitForSingleObject(leaf.handle(), 0) },
        WAIT_TIMEOUT
    );
    drop(output);
    assert_eq!(
        unsafe { WaitForSingleObject(leaf.handle(), 2_000) },
        WAIT_OBJECT_0,
        "cancellation left the launcher's implementation child alive"
    );
    assert!(unrelated.0.try_wait().unwrap().is_none());
}

#[test]
fn owned_output_preserves_stdout_stderr_and_exit_status() {
    let mut command = Command::new("cmd.exe");
    command.args(["/d", "/c", "echo output&echo error 1>&2&exit /b 7"]);
    let output = block_on(command.output_in_job()).unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&output.stdout).contains("output"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("error"));
}

#[test]
fn failed_job_setup_kills_and_reaps_the_suspended_child() {
    let temp = tempfile::tempdir().unwrap();
    let marker = temp.path().join("must-not-run");
    let mut child_handle = None;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "r#async::job_tests::owned_job_child_fixture",
            "--ignored",
        ])
        .env("WARP_JOB_TEST_MODE", "leaf")
        .env("WARP_JOB_TEST_READY", &marker);
    let error = block_on(command.output_in_job_with(|child| {
        let handle =
            unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, child.id()) }
                .unwrap();
        child_handle = Some(LeafGuard(unsafe { OwnedHandle::from_raw_handle(handle.0) }));
        Err(std::io::Error::other("injected job setup failure"))
    }))
    .unwrap_err();
    assert!(error.to_string().contains("injected job setup failure"));
    let child = child_handle.unwrap();
    assert_eq!(
        unsafe { WaitForSingleObject(child.handle(), 0) },
        WAIT_OBJECT_0
    );
    assert!(
        !marker.exists(),
        "the child ran before it belonged to the job"
    );
}

#[test]
#[cfg(feature = "test-util")]
fn owned_output_restores_the_builders_original_kill_policy() {
    let temp = tempfile::tempdir().unwrap();
    for kill_on_drop in [false, true] {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "r#async::job_tests::owned_job_child_fixture",
                "--ignored",
            ])
            .env("WARP_JOB_TEST_MODE", "complete")
            .kill_on_drop(kill_on_drop);
        assert!(block_on(command.output_in_job()).unwrap().status.success());
        command
            .env("WARP_JOB_TEST_MODE", "leaf")
            .env("WARP_JOB_TEST_READY", temp.path().join("reuse-pid"));
        let child = command.spawn().unwrap();
        let handle =
            unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, child.id()) }
                .unwrap();
        let child_handle = LeafGuard(unsafe { OwnedHandle::from_raw_handle(handle.0) });
        drop(child);
        assert_eq!(
            unsafe { WaitForSingleObject(child_handle.handle(), 1_000) },
            if kill_on_drop {
                WAIT_OBJECT_0
            } else {
                WAIT_TIMEOUT
            },
        );
    }
}
