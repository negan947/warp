# Local Git lifecycle fix — 2026-10-27

Implemented in source; **not built into or activated in the running Warp application**.

## Changes

- Each `LocalDiffStateModel` keeps one metadata refresh running. Notifications received during it merge into one queued refresh, preserving the requested diff-reload bit. Closing the consumer or switching repositories cancels the current generation; an old result cannot complete a new request. Existing visibility gating, tracked/untracked results, and metadata error UI remain intact. This is per model, not a cross-window global Git cache.
- Windows Git subprocesses use a new opt-in `Command::output_in_job` path. It creates the child suspended, assigns an anonymous owned `KILL_ON_JOB_CLOSE` job without breakaway permission, identifies the unique earliest-created owned thread, and resumes it. The job stays alive across output collection and is closed when its future is canceled or completes. This avoids assigning the job after a Git launcher has already created a child.
- Job setup/assignment/thread inspection failures return an error and kill/reap the exact suspended child. Thread ownership is checked, ambiguous creation times fail closed, and unexpected Toolhelp enumeration errors propagate.
- The opt-in method uses nested jobs, temporarily overriding only that builder's creation flags and kill policy. Normal terminal creation APIs, their default breakaway policy, and the caller's configured kill-on-drop policy remain unchanged. No process-name cleanup or existing-session termination is used.

## Exact source paths

1. `app/src/code_review/diff_state/local.rs`
2. `app/src/code_review/diff_state/metadata_refresh.rs` — new production state helper
3. `app/src/code_review/diff_state/metadata_refresh_tests.rs` — new focused state tests
4. `crates/command/Cargo.toml` — explicitly enables the Windows Toolhelp binding
5. `crates/command/src/async.rs`
6. `crates/command/src/async_job.rs` — new owned-job setup
7. `crates/command/src/async_job_tests.rs` — new real-process lifecycle tests
8. `crates/warp_util/src/git.rs`
9. `specs/local-git-lifecycle-2026-10-27.md` — this evidence record

`Cargo.lock` was not changed. The ignored `target/` directory contains the test harness/executable, command test log, and ordinary Cargo compilation outputs. Other sessions' app/library/workspace edits were left alone; a release build must first isolate the approved source changes so they are not accidentally packaged.

## Regression evidence

The metadata state test first failed with the former restart-on-every-request behavior: the second request returned a new generation rather than being coalesced. After the production helper was corrected, all three tests passed. They cover a slow refresh receiving 22 further requests, merging a requested diff reload, stale completion after repository cancellation, and closing/reopening the consumer.

```text
rustc --edition 2024 --test target/metadata_refresh_harness.rs -o target/metadata-refresh-tests.exe
target/metadata-refresh-tests.exe
3 passed; 0 failed
```

The harness only imports the exact production helper; it does not compile the surrounding application model. The application wiring still needs the app build below.

For the Windows regression, the newly exposed method initially used the original immediate-child output implementation. With `--features test-util`, output semantics passed while cancellation failed: the parent launcher exited and its implementation child was still alive (`WAIT_TIMEOUT`) two seconds after cancellation. That is the intended red proof. An earlier attempt without `test-util` failed at process creation because the pre-existing normal command `BREAKAWAY` flag was denied by the Codex parent job; that spawn denial was not counted as the regression proof.

The final owned-job path passes **without** `test-util`, using its real production flags under the Codex nested job. The final full command package run is saved in `target/desktop-lag-command-tests.log`:

```text
cargo test -p command --release --offline -j 2 -- --test-threads=1
7 unit tests passed; 0 failed; 1 fixture ignored
36 doctests passed; 0 failed
```

The ignored test is an explicitly launched child-process fixture, not omitted behavior coverage. The lifecycle test starts it as a launcher, which immediately creates a second fixture process and exits. It holds the leaf's exact Windows process handle, drops the output future, observes leaf termination, and proves an unrelated owned fixture is still alive. Cleanup targets only fixture handles created by the tests.

The additional builder-reuse regression uses `test-util` because it deliberately invokes the **normal** spawn API, whose existing production breakaway flag is unavailable under the Codex parent job:

```text
cargo test -p command --release --offline -j 2 --features test-util job_tests -- --test-threads=1
4 tests passed; 0 failed; 1 explicitly launched child fixture ignored
```

This covers real descendant cleanup, an injected setup failure before the child may execute, preservation of stdout/stderr/nonzero exit status, and restoration of both false and true kill-on-drop policies on a reused builder.

```text
cargo clippy -p command --release --offline -j 2 --features test-util --tests -- -D warnings
passed
rustfmt --edition 2024 --check <the seven touched Rust files>
passed
git diff --check
passed
```

No full workspace format/check/test was run. No Git staging, commit, push, application restart, executable replacement, configuration change, or non-fixture process termination was performed.

## Remaining validation and activation

The app-level metadata wiring and `warp_util` integration require an application build. The intended normal release command is:

```text
cargo build -p warp --bin warp-oss --release --offline -j 1 --features release_bundle
```

The root investigation found prior Rust compiler memory peaks around 17 GiB, so starting this while only 10–14 GiB is free would be unsafe. Build from an ownership-isolated snapshot with measured peak memory plus headroom available; keep only that build below normal priority. The running Apps installation differs from the existing source-tree release executable. Neither existing binary was replaced or launched, and source tests do not prove that live Warp has the fix.
