//! The game's log file: what the console shows, kept for a player who has none. Started by a
//! double click, the game closes its console together with the error that stopped it.
//!
//! `game.log`, in the `logs` folder of the player's data folder, holds this run: every line of
//! the log, a panic, and the error that ended the game. The run before is kept beside it, so that
//! a crash can still be read once the game was started again. The lines are written by a thread of
//! their own (`game_server::log_writer`), never by the frame nor by the integrated server's tick.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use game_server::log_writer::{self, LogGuard};

/// This run's log.
const FILE_NAME: &str = "game.log";
/// The run before's.
const PREVIOUS_FILE_NAME: &str = "game.previous.log";

/// Bytes a run may write: weeks of an ordinary log. A line repeated every frame stops here
/// rather than filling the player's disk.
const MAX_BYTES: u64 = 32 << 20;
/// Written once when [`MAX_BYTES`] is reached.
const FULL: &[u8] = b"(the log file is full: nothing more is written to it)\n";

/// The log file being written. Dropped, it waits for the last lines: keep it to the end of
/// `main`.
pub struct LogFile {
    pub path: PathBuf,
    _guard: LogGuard,
}

/// Starts this run's log file in `folder`, created if missing. Once per process, before
/// `game_client::build_app` is given [`log_writer::file_layer`].
pub fn start(folder: &Path) -> io::Result<LogFile> {
    let (path, file) = create(folder)?;
    let guard = log_writer::start_beside(Capped {
        out: file,
        left: Some(MAX_BYTES),
    })?;
    Ok(LogFile {
        path,
        _guard: guard,
    })
}

/// A new, empty log in `folder`; the last run's takes the place of the one before it.
fn create(folder: &Path) -> io::Result<(PathBuf, File)> {
    fs::create_dir_all(folder)?;
    let path = folder.join(FILE_NAME);
    // Refused on the first run (nothing to keep), or when another program holds one of the two
    // files: this run's log matters more than the last one's.
    let _ = fs::rename(&path, folder.join(PREVIOUS_FILE_NAME));
    let file = File::create(&path)?;
    Ok((path, file))
}

/// An output that takes `left` more bytes, then says once that it is full and drops the rest.
struct Capped<W> {
    out: W,
    /// `None` once a line did not fit.
    left: Option<u64>,
}

impl<W: Write> Write for Capped<W> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if let Some(left) = self.left {
            self.left = left.checked_sub(len);
            let fits = self.left.is_some();
            self.out.write_all(if fits { line } else { FULL })?;
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use bevy::app::App;
    use bevy::log::tracing::subscriber;
    use bevy::log::tracing_subscriber::Registry;
    use bevy::log::tracing_subscriber::layer::SubscriberExt as _;
    use bevy::log::warn;

    use super::*;

    /// An empty folder of this test, removed at its end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("voxel-log-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap_or_default()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// What a player sends after a failure: the log, a panic and the error that ended the game are
    /// in the file once the game has ended, without any console. The only test that starts the
    /// process's log thread (once per process).
    #[test]
    fn the_log_a_panic_and_the_last_error_are_in_the_file_once_the_game_ended() {
        let folder = Folder::new("failure");
        let log = start(&folder.0.join("logs")).unwrap();
        assert_eq!(log.path, folder.0.join("logs").join(FILE_NAME));
        let layer = log_writer::file_layer(&mut App::new());
        assert!(layer.is_some(), "the file is one of the log's outputs");
        subscriber::with_default(Registry::default().with(layer), || {
            warn!(tries = 3, "an ordinary line");
        });
        let panicked = std::thread::Builder::new()
            .name("somewhere".to_owned())
            .spawn(|| panic!("a broken promise"))
            .unwrap()
            .join();
        assert!(panicked.is_err());
        log_writer::note("the game stopped on an error: no content folder");
        drop(log);

        let written = fs::read_to_string(folder.0.join("logs").join(FILE_NAME)).unwrap();
        // As the console shows it, without the colours' escape codes.
        assert!(written.contains("an ordinary line tries=3"), "{written}");
        assert!(!written.contains('\u{1b}'), "{written}");
        assert!(written.contains("a broken promise"), "{written}");
        assert!(written.contains("'somewhere'"), "{written}");
        assert!(written.contains("no content folder"), "{written}");
    }

    #[test]
    fn the_last_runs_log_is_kept_beside_the_new_one() {
        let folder = Folder::new("previous");
        for run in ["first", "second", "third"] {
            let (_, mut file) = create(&folder.0).unwrap();
            file.write_all(run.as_bytes()).unwrap();
        }
        assert_eq!(folder.read(FILE_NAME), "third");
        assert_eq!(folder.read(PREVIOUS_FILE_NAME), "second");
    }

    #[test]
    fn a_full_log_says_so_once_and_takes_nothing_more() {
        // The second line does not fit in 10 bytes; it fills 12 to the last one, and the third
        // is the one that says so.
        for (left, kept) in [(10, "12345\n"), (12, "12345\n67890\n")] {
            let mut out: Vec<u8> = Vec::new();
            let mut log = Capped {
                out: &mut out,
                left: Some(left),
            };
            for line in ["12345\n", "67890\n", "1\n", "2\n"] {
                assert_eq!(log.write(line.as_bytes()).unwrap(), line.len());
            }
            assert_eq!(out, [kept.as_bytes(), FULL].concat(), "{left} bytes");
        }
    }
}
