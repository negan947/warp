//! Answers about paths for code that runs while the window is drawn.
//!
//! "Is this a directory", "where does this link point" and "what is its canonical form" each ask
//! the disk. On a busy disk one question can take tens of milliseconds, and drawing the tabs asks
//! several for every tab, at every frame. Here a path is asked about once; after that the caller
//! gets the last answer at once, and an answer older than [`FRESH`] is asked again on a thread of
//! its own. So a directory that was removed is still reported for a few seconds.
//!
//! Not for a decision that changes files: that one has to ask the disk itself.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

const FRESH: Duration = Duration::from_secs(3);
/// Far more paths than a window shows. Past it everything is forgotten and asked again.
const MOST_PATHS: usize = 4096;

struct Answer<T> {
    value: T,
    asked_at: Instant,
    being_asked: bool,
}

struct Recent<T: 'static> {
    answers: Mutex<HashMap<PathBuf, Answer<T>>>,
    ask: fn(&Path) -> T,
}

impl<T: Clone + Send> Recent<T> {
    fn new(ask: fn(&Path) -> T) -> Self {
        Self {
            answers: Mutex::new(HashMap::new()),
            ask,
        }
    }

    fn get(&'static self, path: &Path) -> T {
        if let Some(answer) = self.answers.lock().get_mut(path) {
            if !answer.being_asked && answer.asked_at.elapsed() > FRESH {
                let path = path.to_path_buf();
                answer.being_asked = ask_later(Box::new(move || self.store(path)));
            }
            return answer.value.clone();
        }
        self.store(path.to_path_buf())
    }

    /// Asks the disk without holding the lock, then keeps the answer.
    fn store(&self, path: PathBuf) -> T {
        let value = (self.ask)(&path);
        let mut answers = self.answers.lock();
        if answers.len() >= MOST_PATHS {
            answers.clear();
        }
        answers.insert(
            path,
            Answer {
                value: value.clone(),
                asked_at: Instant::now(),
                being_asked: false,
            },
        );
        value
    }
}

type Question = Box<dyn FnOnce() + Send>;

/// Hands `question` to the one thread that asks again. False when there is no such thread; the
/// next caller then tries again and still gets the last answer.
fn ask_later<T: 'static>(question: Box<dyn FnOnce() -> T + Send>) -> bool {
    static QUESTIONS: LazyLock<Mutex<Option<Sender<Question>>>> = LazyLock::new(|| {
        let (questions, to_ask) = channel::<Question>();
        let thread = std::thread::Builder::new()
            .name("Recent disk answers".into())
            .spawn(move || {
                while let Ok(question) = to_ask.recv() {
                    question();
                }
            });
        Mutex::new(thread.is_ok().then_some(questions))
    });
    QUESTIONS.lock().as_ref().is_some_and(|questions| {
        questions
            .send(Box::new(move || {
                question();
            }))
            .is_ok()
    })
}

/// [`Path::is_dir`], at most a few seconds old.
pub fn is_dir(path: &Path) -> bool {
    static ANSWERS: LazyLock<Recent<bool>> = LazyLock::new(|| Recent::new(|path| path.is_dir()));
    ANSWERS.get(path)
}

/// [`std::fs::read_link`], at most a few seconds old. `None` when `path` is no link.
pub fn read_link(path: &Path) -> Option<PathBuf> {
    static ANSWERS: LazyLock<Recent<Option<PathBuf>>> =
        LazyLock::new(|| Recent::new(|path| std::fs::read_link(path).ok()));
    ANSWERS.get(path)
}

/// [`dunce::canonicalize`], at most a few seconds old. `None` when `path` does not exist.
pub fn canonicalize(path: &Path) -> Option<PathBuf> {
    static ANSWERS: LazyLock<Recent<Option<PathBuf>>> =
        LazyLock::new(|| Recent::new(|path| dunce::canonicalize(path).ok()));
    ANSWERS.get(path)
}

#[cfg(test)]
#[path = "recent_disk_tests.rs"]
mod tests;
