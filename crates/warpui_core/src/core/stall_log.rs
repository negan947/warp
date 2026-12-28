//! Names what kept the UI thread busy.
//!
//! The window cannot answer while the UI thread works, and a recording of a freeze says only where
//! the thread was at one moment. Here every piece of work that took longer than [`LONG`] leaves one
//! line in `%LOCALAPPDATA%\warp\WarpOss\data\ui-stalls.log`: the time, the milliseconds and the name
//! of the work. Short work costs two clock reads. Windows only; elsewhere nothing is measured.

#[cfg(windows)]
mod imp {
    use std::io::Write as _;
    use std::sync::LazyLock;
    use std::sync::mpsc::{Sender, channel};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const LONG: Duration = Duration::from_millis(150);
    /// The file starts again past this size.
    const MOST_BYTES: u64 = 4 * 1024 * 1024;

    static LINES: LazyLock<Option<Sender<String>>> = LazyLock::new(|| {
        let path = dirs::data_local_dir()?.join("warp/WarpOss/data/ui-stalls.log");
        let (lines, to_write) = channel::<String>();
        std::thread::Builder::new()
            .name("UI stall log".into())
            .spawn(move || {
                while let Ok(line) = to_write.recv() {
                    let full = std::fs::metadata(&path).is_ok_and(|file| file.len() > MOST_BYTES);
                    let file = std::fs::OpenOptions::new()
                        .create(true)
                        .write(true)
                        .append(!full)
                        .truncate(full)
                        .open(&path);
                    if let Ok(mut file) = file {
                        let _ = file.write_all(line.as_bytes());
                    }
                }
            })
            .ok()?;
        Some(lines)
    });

    pub struct Watch(Instant);

    impl Watch {
        pub fn start() -> Self {
            Self(Instant::now())
        }

        /// `name` is only asked for when the work was long.
        pub fn done(self, kind: &str, name: impl FnOnce() -> String) {
            let took = self.0.elapsed();
            if took < LONG {
                return;
            }
            if let Some(lines) = LINES.as_ref() {
                let at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_millis());
                let _ = lines.send(format!("{at}\t{}\t{kind}\t{}\n", took.as_millis(), name()));
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct Watch;

    impl Watch {
        pub fn start() -> Self {
            Self
        }

        pub fn done(self, _kind: &str, _name: impl FnOnce() -> String) {}
    }
}

pub use imp::Watch;
