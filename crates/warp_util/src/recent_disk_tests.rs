use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{FRESH, Recent};

/// A disk that counts how often it is asked and answers with that count, slowly from the second time on.
static ASKED: AtomicUsize = AtomicUsize::new(0);

fn slow_disk(_: &Path) -> usize {
    let nth = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    if nth > 1 {
        std::thread::sleep(Duration::from_millis(400));
    }
    nth
}

#[test]
fn a_path_is_asked_once_and_an_old_answer_never_makes_the_caller_wait() {
    let recent: &'static Recent<usize> = Box::leak(Box::new(Recent::new(slow_disk)));
    let path = Path::new("/some/directory");

    for _ in 0..1000 {
        assert_eq!(recent.get(path), 1);
    }
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);

    std::thread::sleep(FRESH + Duration::from_millis(100));
    let started = Instant::now();
    for _ in 0..1000 {
        // The last answer, while the slow disk is asked on the other thread, once.
        assert_eq!(recent.get(path), 1);
    }
    assert!(started.elapsed() < Duration::from_millis(200));

    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(recent.get(path), 2);
    assert_eq!(ASKED.load(Ordering::SeqCst), 2);
}

#[test]
fn a_directory_and_a_missing_path_are_told_apart() {
    let here = std::env::temp_dir();
    assert!(super::is_dir(&here));
    assert!(!super::is_dir(&here.join("no-such-directory-5f1c")));
    assert!(super::canonicalize(&here).is_some());
    assert!(super::canonicalize(&here.join("no-such-directory-5f1c")).is_none());
    assert!(super::read_link(&here).is_none() || here.is_symlink());
}
