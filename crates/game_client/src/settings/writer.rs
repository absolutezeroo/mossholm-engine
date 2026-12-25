//! [`SettingsWriter`]: writes `client.ron` while the game runs (ADR 0048), on a thread of its
//! own, so the frame never waits for the disk.
//!
//! One write at a time and the latest text wins: a request replaces a text not written yet, so
//! saves are coalesced and never reordered (one task per save could run two at once). Each write
//! is the atomic write of the start-up (`disk::write_file_atomically`: a temporary file,
//! `sync_all`, a rename), tried again a few times while another program holds the file
//! ([`is_held`]: an antivirus or an indexer, for a moment). A backup asked for is owed until a
//! write succeeds:
//! whatever fails or is replaced meanwhile, no write replaces the player's file without it. Every outcome is reported back
//! ([`SettingsWriter::outcomes`]); the caller shows a failure, never swallows it. Dropping the
//! writer writes what is pending, then joins the thread.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};

/// Writes `text` to `path`, first copying the current file to `.bak` when `backup` is set.
pub(crate) type WriteFn = Arc<dyn Fn(&Path, &str, bool) -> io::Result<()> + Send + Sync>;

/// Attempts of one write while another program holds the file, and the wait between two. Not a player setting: the window an antivirus or an indexer holds a freshly
/// written file is short, and the failure is shown anyway.
const HELD_FILE_ATTEMPTS: u32 = 5;
const HELD_FILE_WAIT: Duration = Duration::from_millis(50);

/// The name of the writer's thread.
const THREAD_NAME: &str = "settings-writer";

/// What one write did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WriteOutcome {
    /// The request it answers ([`SettingsWriter::request`]'s number).
    pub request: u64,
    /// `None` when written, else why not.
    pub error: Option<String>,
}

/// A text waiting to be written.
struct Pending {
    request: u64,
    text: String,
    backup: bool,
}

#[derive(Default)]
struct State {
    pending: Option<Pending>,
    /// A write is in progress (taken from `pending`, not reported yet).
    writing: bool,
    stop: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock leaves a state that is still consistent (plain
        // fields): keep going rather than stop saving.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The writer of `client.ron` and its thread.
pub(crate) struct SettingsWriter {
    shared: Arc<Shared>,
    outcomes: Receiver<WriteOutcome>,
    thread: Option<JoinHandle<()>>,
    next_request: u64,
}

impl SettingsWriter {
    /// A writer of `path` through `write`, its thread started.
    pub fn start(path: PathBuf, write: WriteFn) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        });
        let (sender, outcomes) = unbounded();
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || run(&thread_shared, &path, &*write, &sender))?;
        Ok(Self {
            shared,
            outcomes,
            thread: Some(thread),
            next_request: 0,
        })
    }

    /// Asks for `text` to be written (with a backup first when `backup`), replacing a text not
    /// written yet; returns the request's number. Never waits.
    pub fn request(&mut self, text: String, backup: bool) -> u64 {
        self.next_request += 1;
        let request = self.next_request;
        let mut state = self.shared.lock();
        // A replaced text asked for a backup that was not made yet: the new one makes it.
        let backup = backup || state.pending.as_ref().is_some_and(|pending| pending.backup);
        state.pending = Some(Pending {
            request,
            text,
            backup,
        });
        drop(state);
        self.shared.changed.notify_all();
        request
    }

    /// The outcomes reported since the last call, oldest first. A replaced request has none.
    pub fn outcomes(&self) -> Vec<WriteOutcome> {
        self.outcomes.try_iter().collect()
    }

    /// Waits until what was asked is written, at most `timeout`; `true` when idle.
    pub fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.lock();
        while state.pending.is_some() || state.writing {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

impl Drop for SettingsWriter {
    /// Writes what is pending, then joins the thread (a write lasts milliseconds, at most a few
    /// retries).
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            // A panicked thread has nothing more to write.
            let _ = thread.join();
        }
    }
}

/// The thread: takes the latest text, writes it, reports, until stopped with nothing pending.
fn run(
    shared: &Shared,
    path: &Path,
    write: &dyn Fn(&Path, &str, bool) -> io::Result<()>,
    outcomes: &Sender<WriteOutcome>,
) {
    let mut backup_owed = false;
    loop {
        let pending = {
            let mut state = shared.lock();
            loop {
                if let Some(pending) = state.pending.take() {
                    state.writing = true;
                    break pending;
                }
                if state.stop {
                    return;
                }
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        backup_owed |= pending.backup;
        let result = write_with_retries(path, &pending.text, backup_owed, write);
        backup_owed &= result.is_err();
        // The receiver is gone only when the writer is dropped: nobody waits for it then.
        let _ = outcomes.send(WriteOutcome {
            request: pending.request,
            error: result.err().map(|error| error.to_string()),
        });
        shared.lock().writing = false;
        shared.changed.notify_all();
    }
}

/// Whether `error` says that another program holds the file for now. Windows answers "access
/// denied", or "sharing violation" (32) and "lock violation" (33), which `std` gives no kind.
pub(super) fn is_held(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)))
}

/// One write, tried again while another program holds the file.
fn write_with_retries(
    path: &Path,
    text: &str,
    backup: bool,
    write: &dyn Fn(&Path, &str, bool) -> io::Result<()>,
) -> io::Result<()> {
    let mut attempt = 1;
    loop {
        match write(path, text, backup) {
            Err(error) if is_held(&error) && attempt < HELD_FILE_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(HELD_FILE_WAIT);
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests;
