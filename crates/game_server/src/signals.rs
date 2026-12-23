//! Stop requests from the operating system (step S4b-8 of `reports/Chunk persistence
//! S4b.md`, as corrected by `reports/Chunk loads and server shutdown.md`): a thread named
//! `signals` turns them into one call of the caller's `on_stop`, which raises the stop flag
//! `run` (`shutdown.rs`) checks after every tick, so the world is saved before the process
//! ends.
//!
//! - Windows: Ctrl+C, Ctrl+Break, the console window closed, the user logging off, the system
//!   shutting down. tokio's handler keeps the process alive while a listener for that event
//!   exists (the `ctrlc` crate, Bevy's choice, answers at once and Windows ends the process
//!   before any save): the console close grace period is about 5 seconds. A process that
//!   loads `user32.dll` (any window: `game.exe`) gets no logoff or shutdown event at all.
//! - Unix: `SIGINT`, `SIGTERM`, `SIGHUP`. `SIGKILL` cannot be caught; `SIGQUIT` keeps its
//!   default (core dump), the emergency exit.
//!
//! [`StopPolicy`]: the first request stops cleanly; a second **interactive** one (Ctrl+C,
//! Ctrl+Break) quits at once with code 130; a repeated termination request is only logged
//! (systemd and Docker escalate to `SIGKILL` themselves). Everything is logged through
//! `tracing`: a console being closed may refuse writes.

#[cfg(test)]
mod tests;

use std::fmt;
use std::io;

use async_channel::Sender;
use bevy::log::{info, warn};

/// Name of the thread that waits for stop requests.
pub const SIGNALS_THREAD_NAME: &str = "signals";

/// Exit code of a forced quit (a second Ctrl+C), as shells report an interrupted process.
pub const FORCED_EXIT_CODE: i32 = 130;

/// A stop request from the operating system.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StopSignal {
    /// Ctrl+C (Windows), `SIGINT` (Unix).
    Interrupt,
    /// Ctrl+Break (Windows).
    Break,
    /// The console window was closed (Windows).
    ConsoleClosed,
    /// The user is logging off (Windows).
    Logoff,
    /// The system is shutting down (Windows).
    Shutdown,
    /// `SIGTERM` (Unix): `systemctl stop`, `docker stop`, `kill`.
    Terminate,
    /// `SIGHUP` (Unix): the terminal was closed.
    Hangup,
}

impl StopSignal {
    /// Typed by a person at the console: asking again means "now".
    pub const fn interactive(self) -> bool {
        matches!(self, Self::Interrupt | Self::Break)
    }
}

impl fmt::Display for StopSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Interrupt => "Ctrl+C",
            Self::Break => "Ctrl+Break",
            Self::ConsoleClosed => "console closed",
            Self::Logoff => "user logging off",
            Self::Shutdown => "system shutting down",
            Self::Terminate => "SIGTERM",
            Self::Hangup => "SIGHUP",
        })
    }
}

/// What to do with a stop request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StopAction {
    /// The first request: stop cleanly (save the world).
    Stop,
    /// A second interactive request: quit at once.
    ForceExit,
    /// Already stopping: only log it.
    AlreadyStopping,
}

/// The stop rule, pure (tested on its own).
#[derive(Debug, Default)]
pub struct StopPolicy {
    stopping: bool,
}

impl StopPolicy {
    pub fn on(&mut self, signal: StopSignal) -> StopAction {
        if !self.stopping {
            self.stopping = true;
            StopAction::Stop
        } else if signal.interactive() {
            StopAction::ForceExit
        } else {
            StopAction::AlreadyStopping
        }
    }
}

/// Starts the `signals` thread. The listeners are created here, before it returns (call it
/// early in `main`), and live as long as the process. `on_stop` runs once, on the thread, at
/// the first request; it must only raise flags (never block, never save).
pub fn listen(on_stop: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let mut builder = tokio::runtime::Builder::new_current_thread();
    // Unix signals go through the runtime's I/O driver; Windows console events do not (a
    // process-wide `SetConsoleCtrlHandler` feeding the listeners), and there the driver needs
    // tokio's `net` feature, which this crate does not ask for.
    #[cfg(unix)]
    builder.enable_io();
    let runtime = builder.build()?;
    let (events, received) = async_channel::unbounded();
    // Created on this thread, inside the runtime: on Unix the signal driver needs it.
    let forwarders = {
        let _entered = runtime.enter();
        listeners(&events)?
    };
    std::thread::Builder::new()
        .name(SIGNALS_THREAD_NAME.to_owned())
        .spawn(move || {
            runtime.block_on(async move {
                for forwarder in forwarders {
                    tokio::spawn(forwarder);
                }
                let mut on_stop = Some(on_stop);
                let mut policy = StopPolicy::default();
                while let Ok(signal) = received.recv().await {
                    if let Some(code) = dispatch(&mut policy, signal, &mut on_stop) {
                        // `exit` runs no destructor: the last lines are waited for here.
                        crate::log_writer::flush();
                        std::process::exit(code);
                    }
                }
            });
        })?;
    Ok(())
}

/// One request: logs it, runs `on_stop` at the first (it is taken, so it runs once at most),
/// and answers the exit code when the process must quit at once.
pub(crate) fn dispatch<F: FnOnce()>(
    policy: &mut StopPolicy,
    signal: StopSignal,
    on_stop: &mut Option<F>,
) -> Option<i32> {
    match policy.on(signal) {
        StopAction::Stop => {
            info!(
                %signal,
                "stop requested: saving the world (a second Ctrl+C quits at once)"
            );
            if let Some(on_stop) = on_stop.take() {
                on_stop();
            }
            None
        }
        StopAction::ForceExit => {
            warn!(%signal, "second stop request: quitting without saving");
            Some(FORCED_EXIT_CODE)
        }
        StopAction::AlreadyStopping => {
            info!(%signal, "stop requested again: already saving the world");
            None
        }
    }
}

/// A future per listener, forwarding each request it receives.
type Forwarder = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

/// The forwarder of one tokio listener (every listener type has `recv(&mut self)` answering
/// `None` once it can deliver no more).
macro_rules! forward {
    ($events:expr, $signal:expr, $listener:expr) => {{
        let mut listener = $listener;
        let events = $events.clone();
        let forwarder: Forwarder = Box::pin(async move {
            while listener.recv().await.is_some() {
                let _ = events.send($signal).await;
            }
        });
        forwarder
    }};
}

#[cfg(windows)]
fn listeners(events: &Sender<StopSignal>) -> io::Result<Vec<Forwarder>> {
    use tokio::signal::windows;

    Ok(vec![
        forward!(events, StopSignal::Interrupt, windows::ctrl_c()?),
        forward!(events, StopSignal::Break, windows::ctrl_break()?),
        forward!(events, StopSignal::ConsoleClosed, windows::ctrl_close()?),
        forward!(events, StopSignal::Logoff, windows::ctrl_logoff()?),
        forward!(events, StopSignal::Shutdown, windows::ctrl_shutdown()?),
    ])
}

#[cfg(unix)]
fn listeners(events: &Sender<StopSignal>) -> io::Result<Vec<Forwarder>> {
    use tokio::signal::unix::{SignalKind, signal};

    Ok(vec![
        forward!(
            events,
            StopSignal::Interrupt,
            signal(SignalKind::interrupt())?
        ),
        forward!(
            events,
            StopSignal::Terminate,
            signal(SignalKind::terminate())?
        ),
        forward!(events, StopSignal::Hangup, signal(SignalKind::hangup())?),
    ])
}

#[cfg(not(any(windows, unix)))]
fn listeners(_events: &Sender<StopSignal>) -> io::Result<Vec<Forwarder>> {
    Ok(Vec::new())
}
