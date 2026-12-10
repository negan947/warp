use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use async_process::Child;
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    GetProcessIdOfThread, GetThreadTimes, OpenThread, ResumeThread,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
};

pub(super) fn assign_and_resume(child: &Child) -> io::Result<win32job::Job> {
    let job = win32job::Job::create().map_err(io::Error::other)?;
    let mut limits = job.query_extended_limit_info().map_err(io::Error::other)?;
    limits.limit_kill_on_job_close();
    job.set_extended_limit_info(&limits)
        .map_err(io::Error::other)?;
    job.assign_process(child.as_raw_handle() as isize)
        .map_err(io::Error::other)?;

    // The initial thread remains suspended until job assignment, so a launcher cannot race
    // descendant creation ahead of its cancellation scope.
    let snapshot =
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }.map_err(io::Error::other)?;
    let _snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    unsafe { Thread32First(snapshot, &mut entry) }.map_err(io::Error::other)?;
    let mut threads = Vec::new();
    loop {
        if entry.th32OwnerProcessID == child.id() {
            let thread = unsafe {
                OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                    false,
                    entry.th32ThreadID,
                )
            }
            .map_err(io::Error::other)?;
            let owned_thread = unsafe { OwnedHandle::from_raw_handle(thread.0) };
            if unsafe { GetProcessIdOfThread(thread) } != child.id() {
                return Err(io::Error::other("suspended child thread changed ownership"));
            }
            let mut created = FILETIME::default();
            let mut exited = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            unsafe { GetThreadTimes(thread, &mut created, &mut exited, &mut kernel, &mut user) }
                .map_err(io::Error::other)?;
            let created =
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            threads.push((created, owned_thread));
        }
        if let Err(error) = unsafe { Thread32Next(snapshot, &mut entry) } {
            if error.code() != windows::core::HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                return Err(io::Error::other(error));
            }
            break;
        }
    }
    threads.sort_unstable_by_key(|(created, _)| *created);
    let Some((created, thread)) = threads.first() else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "suspended child thread was not found",
        ));
    };
    if threads.get(1).is_some_and(|(next, _)| next == created) {
        return Err(io::Error::other(
            "suspended child's initial thread is ambiguous",
        ));
    }
    let thread = HANDLE(thread.as_raw_handle());
    if unsafe { ResumeThread(thread) } != 1 {
        return Err(io::Error::other(
            "child's initial thread was not suspended exactly once",
        ));
    }
    Ok(job)
}
