//! The dedicated server's log, and the game's log file, written by a thread of its own (INV-09).
//!
//! `tracing` formats a line on the thread that logs it, and Bevy's `LogPlugin` writes it there
//! too, straight to the standard error. A slow output (a disk, a paused console) then holds the
//! tick that logged, and one that takes nothing more (a pipe nobody reads) stops the server.
//!
//! Here the line goes to a bounded queue ([`QUEUE_LINES`]) with `try_send`, and the `log` thread
//! writes it:
//! - **a full queue drops the line and counts it**; the next line that gets through is preceded
//!   by how many were lost;
//! - **a refused write is forgotten** (a closing console refuses them) and the next line tries
//!   again: the thread never stops, so the queue never stays full because of an error;
//! - **nothing is lost at the end**: [`LogGuard`] (the end of `main`, an error or a panic there)
//!   and [`flush`] (before `std::process::exit`) wait for the queued lines, at most
//!   [`FLUSH_TIMEOUT`];
//! - **a panic's message goes through the queue** too: the standard hook writes it on the
//!   thread that panicked, which may be the tick's (a caught panic), and out of order;
//! - **a line a peer can cause at will** (the network library's) is written a few times a minute
//!   for each place it comes from, the rest counted ([`repeated`]);
//! - **an output may be bounded** ([`Room`]): the ordinary lines stop when theirs is used, and
//!   what says why the process ended has a room of its own, or a line repeated every frame would
//!   take the place of the one line somebody looks for.
//!
//! The queue is process-wide because the `tracing` subscriber is. The dedicated binary starts it
//! on the standard error ([`start`]). The `game` binary, whose integrated server logs through the
//! client's `LogPlugin`, starts it on a file **beside** the console's log ([`start_beside`]),
//! which that plugin still writes on the thread that logs.

mod repeated;
#[cfg(test)]
mod tests;

use std::backtrace::{Backtrace, BacktraceStatus};
use std::fmt::Write as _;
use std::io::{self, Write};
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bevy::log::tracing::Metadata;
use bevy::log::tracing_subscriber::fmt::{self, MakeWriter};
use bevy::log::{BoxedFmtLayer, BoxedLayer, LogPlugin};
use bevy::prelude::App;

use repeated::Repeated;

/// Name of the thread that writes the log.
pub const LOG_THREAD_NAME: &str = "log";

/// Lines waiting for the `log` thread: minutes of a busy server's log, a few MB at most.
const QUEUE_LINES: usize = 8_192;

/// How long the end of the process waits for the queued lines. With the final save's budget
/// (4 s by default) it stays under Windows' 5 s console close.
const FLUSH_TIMEOUT: Duration = Duration::from_millis(500);

/// Time between two tries to queue a flush while the queue is full.
const FLUSH_POLL: Duration = Duration::from_millis(1);

/// Written once when the ordinary lines' room is used.
const LINES_FULL: &str =
    "(this log is full: from here on, only a panic or the error that ends the process)\n";
/// Written once when the failures' room is used.
const FAILURES_FULL: &str = "(too many failures: nothing more is written to this log)\n";

/// Bytes an output takes from the start of the process.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Room {
    /// For the log's lines.
    pub lines: u64,
    /// For the panics and [`note`], once and for all apart from the lines.
    pub failures: u64,
}

impl Room {
    /// An output nobody has to keep small (a console).
    const UNLIMITED: Self = Self {
        lines: u64::MAX,
        failures: u64::MAX,
    };
}

/// The process's log queue, once [`start`] ran.
static QUEUE: OnceLock<LogQueue> = OnceLock::new();

/// Starts the `log` thread on the standard error and sends the panics' messages through it.
/// Call it once, before adding the `LogPlugin` that [`fmt_layer`] is given to, and keep the
/// guard to the end of `main` (declared first, so dropped last).
pub fn start() -> io::Result<LogGuard> {
    let queue = install(io::stderr(), Room::UNLIMITED)?;
    std::panic::set_hook(Box::new(move |panic| {
        queue.push(Kind::Failure, &panic_text(panic));
    }));
    Ok(LogGuard(()))
}

/// Starts the `log` thread on `out`, within `room`, beside the console's log, which stays as it
/// is: give [`file_layer`] to the `LogPlugin` as a custom layer. A panic is still printed as
/// before, then written to `out`; on the main thread it is waited for, because a panic in a
/// window's callback ends the process there. Once, and the guard kept, as [`start`].
pub fn start_beside(out: impl Write + Send + 'static, room: Room) -> io::Result<LogGuard> {
    let queue = install(out, room)?;
    let console = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        console(panic);
        queue.push(Kind::Failure, &panic_text(panic));
        // Never on another thread: it may be the integrated server's tick (a caught panic).
        if std::thread::current().name() == Some("main") {
            queue.flush(FLUSH_TIMEOUT);
        }
    }));
    Ok(LogGuard(()))
}

/// The process's queue, its thread writing to `out`.
fn install(out: impl Write + Send + 'static, room: Room) -> io::Result<LogQueue> {
    let queue = LogQueue::start(out, QUEUE_LINES, room)?;
    QUEUE.set(queue.clone()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the log thread is already started",
        )
    })?;
    Ok(queue)
}

/// What compiles and runs the mods' scripts tells each rewriting of each instruction at `trace`: gigabytes, before the
/// first tick, on the thread that starts the server. A more precise directive of the `log_filter` setting
/// (`cranelift=trace`) brings it back, a plain level does not.
const SCRIPT_RUNTIME_LOG_FILTER: &str = "cranelift=info,wasmtime=info";

/// For `LogPlugin::filter`: Bevy's default directives, the network library's
/// (`game_net::LIGHTYEAR_LOG_FILTER`), the script runtime's, then `configured` (the `log_filter` setting). For one
/// target the later directive wins.
pub fn filter(configured: &str) -> String {
    [
        LogPlugin::default().filter.as_str(),
        game_net::LIGHTYEAR_LOG_FILTER,
        SCRIPT_RUNTIME_LOG_FILTER,
        configured,
    ]
    .join(",")
}

/// For `LogPlugin::fmt_layer`: Bevy's own format, written by the `log` thread. `None` (Bevy's
/// default, straight to the standard error) if [`start`] did not run.
pub fn fmt_layer(_app: &mut App) -> Option<BoxedFmtLayer> {
    let queue = QUEUE.get()?.clone();
    Some(Box::new(fmt::Layer::default().with_writer(queue)))
}

/// For `LogPlugin::custom_layer`, after [`start_beside`]: the same lines as the console's, without
/// its colours. `None` (no file) if it did not run.
pub fn file_layer(_app: &mut App) -> Option<BoxedLayer> {
    let queue = QUEUE.get()?.clone();
    Some(Box::new(
        fmt::Layer::default().with_ansi(false).with_writer(queue),
    ))
}

/// Writes `text` as a line of its own, whatever the log's filter and even before logging is up:
/// the program's version, the error that ends the process. Nothing without a `log` thread.
pub fn note(text: &str) {
    if let Some(queue) = QUEUE.get() {
        queue.push(Kind::Failure, format!("{text}\n").as_bytes());
    }
}

/// Waits until every line logged so far is written, at most [`FLUSH_TIMEOUT`]: before a
/// `std::process::exit`, which runs no destructor. Nothing without a `log` thread. Never in the
/// tick.
pub fn flush() {
    if let Some(queue) = QUEUE.get() {
        queue.flush(FLUSH_TIMEOUT);
    }
}

/// Writes the queued lines when dropped ([`flush`]).
#[must_use = "dropped at once, it would not wait for the last lines"]
pub struct LogGuard(());

impl Drop for LogGuard {
    fn drop(&mut self) {
        flush();
    }
}

/// Which room of the output a line takes ([`Room`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Line,
    Failure,
}

/// What the `log` thread receives.
enum Message {
    Line {
        kind: Kind,
        /// Lines dropped since the last one that was queued.
        dropped_before: u64,
        text: Vec<u8>,
    },
    /// Answered once every message before it is written.
    Flush(SyncSender<()>),
}

/// The loggers' side of the queue. A clone sends to the same thread.
#[derive(Clone)]
struct LogQueue {
    sender: SyncSender<Message>,
    /// Lines dropped and not reported yet.
    dropped: Arc<AtomicU64>,
    repeated: Arc<Repeated>,
}

impl LogQueue {
    /// Starts a `log` thread that writes to `out` within `room`; at most `lines` wait for it.
    fn start(out: impl Write + Send + 'static, lines: usize, room: Room) -> io::Result<Self> {
        let (sender, messages) = mpsc::sync_channel(lines);
        let dropped = Arc::new(AtomicU64::new(0));
        let unreported = Arc::clone(&dropped);
        std::thread::Builder::new()
            .name(LOG_THREAD_NAME.to_owned())
            .spawn(move || write_messages(&messages, &unreported, Bounded::new(out, room)))?;
        Ok(Self {
            sender,
            dropped,
            repeated: Arc::default(),
        })
    }

    /// Queues one line without waiting; a line that cannot be queued is counted.
    fn push(&self, kind: Kind, line: &[u8]) {
        let dropped_before = self.dropped.swap(0, Ordering::Relaxed);
        let message = Message::Line {
            kind,
            dropped_before,
            text: line.to_vec(),
        };
        if self.sender.try_send(message).is_err() {
            self.dropped
                .fetch_add(dropped_before.saturating_add(1), Ordering::Relaxed);
        }
    }

    /// Waits at most `timeout` for every line queued so far; whether they are all written.
    fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let (done, written) = mpsc::sync_channel(1);
        let mut message = Message::Flush(done);
        // The standard library's bounded queue has no send with a timeout.
        while let Err(refused) = self.sender.try_send(message) {
            let TrySendError::Full(again) = refused else {
                return false;
            };
            if Instant::now() >= deadline {
                return false;
            }
            message = again;
            std::thread::sleep(FLUSH_POLL);
        }
        written
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .is_ok()
    }
}

impl<'a> MakeWriter<'a> for LogQueue {
    type Writer = LineWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        LineWriter {
            queue: self,
            left_out: Some(0),
        }
    }

    fn make_writer_for(&'a self, place: &Metadata<'_>) -> Self::Writer {
        LineWriter {
            queue: self,
            left_out: self.repeated.admit(place, Instant::now()),
        }
    }
}

/// One event's writer: the `fmt` layer formats the whole event, then writes it in one call, so
/// one `write` is one line.
struct LineWriter<'a> {
    queue: &'a LogQueue,
    /// The lines of the same place left out before this one; `None` when this one is too.
    left_out: Option<u64>,
}

impl Write for LineWriter<'_> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        if let Some(left_out) = self.left_out.take() {
            if left_out > 0 {
                let text = format!("({left_out} line(s) like the next one left out here)\n");
                self.queue.push(Kind::Line, text.as_bytes());
            }
            self.queue.push(Kind::Line, line);
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An output that takes what its [`Room`] allows, then says once that it is full.
struct Bounded<W> {
    out: W,
    /// What is left for the lines; `None` once one did not fit.
    lines: Option<u64>,
    /// The same for the failures.
    failures: Option<u64>,
}

impl<W: Write> Bounded<W> {
    fn new(out: W, room: Room) -> Self {
        Self {
            out,
            lines: Some(room.lines),
            failures: Some(room.failures),
        }
    }

    /// Writes `text`, flushed: a killed process keeps every line written.
    fn write(&mut self, kind: Kind, text: &[u8]) -> io::Result<()> {
        let (left, full) = match kind {
            Kind::Line => (&mut self.lines, LINES_FULL),
            Kind::Failure => (&mut self.failures, FAILURES_FULL),
        };
        let Some(bytes) = *left else {
            return Ok(());
        };
        *left = bytes.checked_sub(u64::try_from(text.len()).unwrap_or(u64::MAX));
        let fits = left.is_some();
        self.out
            .write_all(if fits { text } else { full.as_bytes() })?;
        self.out.flush()
    }
}

/// The `log` thread.
fn write_messages<W: Write>(
    messages: &Receiver<Message>,
    dropped: &AtomicU64,
    mut out: Bounded<W>,
) {
    for message in messages {
        // A refused write has nowhere to be reported: the next line tries again.
        match message {
            Message::Line {
                kind,
                dropped_before,
                text,
            } => {
                let _ = write_dropped(&mut out, dropped_before);
                let _ = out.write(kind, &text);
            }
            Message::Flush(done) => {
                let _ = write_dropped(&mut out, dropped.swap(0, Ordering::Relaxed));
                // The one waiting may have given up.
                let _ = done.try_send(());
            }
        }
    }
}

fn write_dropped<W: Write>(out: &mut Bounded<W>, lines: u64) -> io::Result<()> {
    if lines == 0 {
        return Ok(());
    }
    let text = format!("({lines} log line(s) lost here: the log's output did not keep up)\n");
    out.write(Kind::Line, text.as_bytes())
}

/// A panic as the standard hook prints it (its backtrace when `RUST_BACKTRACE` asks for one).
/// Not a `tracing` event: the panic may come from inside the subscriber, and a panic in the hook
/// ends the process.
fn panic_text(panic: &PanicHookInfo<'_>) -> Vec<u8> {
    let thread = std::thread::current();
    let mut text = format!(
        "thread '{}' {panic}\n",
        thread.name().unwrap_or("<unnamed>")
    );
    let backtrace = Backtrace::capture();
    if backtrace.status() == BacktraceStatus::Captured {
        // Writing to a `String` cannot fail.
        let _ = writeln!(text, "stack backtrace:\n{backtrace}");
    }
    text.into_bytes()
}
