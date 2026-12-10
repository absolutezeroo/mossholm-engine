//! The server's own tick loop and its bounded final save (step S4b-7 of `reports/Chunk
//! persistence S4b.md`, as corrected by `reports/Chunk loads and server shutdown.md`).
//!
//! [`run`] replaces `App::run` in both binaries: one `app.update()` per `TICK_DURATION`, like
//! Bevy's `ScheduleRunnerPlugin` (disabled in `add_server_plugins`), until the app writes
//! `AppExit` or the stop flag is raised. Then the final save: the [`FinalSave`] schedule
//! (where each persistence owner queues what it still holds), a barrier request
//! (`Request::Flush`, served after everything queued before it), and a poll of the replies
//! until the barrier answers or the deadline of `shutdown_save_timeout_ms` minus
//! `shutdown_close_reserve_ms` passes. Then the app is dropped; the caller closes the world.
//!
//! Every committed tick is already durable (the journal, ADR 0024): an expired deadline only
//! loses what was never queued, which costs replay time, never history. Logs go through
//! `tracing` only: a console being closed may refuse writes, and `println!` panics then.

#[cfg(test)]
mod tests;

use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bevy::app::PluginsState;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::log::{error, info, warn};
use bevy::prelude::{App, AppExit};
use game_persistence::{Reply, Request, RequestId, SendError};
use game_sim::TICK_DURATION;

use crate::world::WorldDatabase;

/// Default `shutdown_save_timeout_ms`: under Windows' 5 s console close, Docker's 10 s and
/// systemd's 90 s.
pub const DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS: u32 = 4_000;
pub const SHUTDOWN_SAVE_TIMEOUT_MS_RANGE: RangeInclusive<u32> = 100..=60_000;
/// Default `shutdown_close_reserve_ms`: kept for closing the database (its last WAL
/// checkpoint) inside the timeout. Provisional until measured (step S4b-10).
pub const DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS: u32 = 500;
pub const SHUTDOWN_CLOSE_RESERVE_MS_RANGE: RangeInclusive<u32> = 0..=10_000;

/// Time between two polls of the database replies during the final save.
const POLL: Duration = Duration::from_millis(1);

/// How long the final save may take (validated by the configuration: reserve < timeout).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShutdownSettings {
    /// From the stop request: the drain gets this minus `close_reserve`; closing the database
    /// after it is not bounded (a write locked by another program waits `busy_timeout`).
    pub save_timeout: Duration,
    /// The part of it kept for closing the database after the drain.
    pub close_reserve: Duration,
}

impl Default for ShutdownSettings {
    fn default() -> Self {
        Self {
            save_timeout: Duration::from_millis(u64::from(DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS)),
            close_reserve: Duration::from_millis(u64::from(DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS)),
        }
    }
}

/// Run once when the server stops, after the last tick, with full `World` access: each
/// persistence owner adds a system that queues what it still holds (`try_send` on
/// `WorldDatabase`). The barrier is queued after it.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FinalSave;

/// How [`run`] ended.
#[derive(Debug, PartialEq, Eq)]
pub struct RunOutcome {
    /// What the app wrote to stop, or `None` when the stop flag stopped it.
    pub exit: Option<AppExit>,
    pub save: FinalSaveReport,
}

/// How the final save went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinalSaveReport {
    /// Everything queued before the barrier was answered, and nothing failed.
    pub saved: bool,
    /// Requests that failed during the drain (each one logged).
    pub failed_requests: usize,
}

/// Runs `app` (finished and cleaned up first if the caller did not) one update per `TICK_DURATION` until it
/// writes `AppExit` or `stop` is raised, then saves within `settings` and drops the app. The
/// caller closes the world after (`WorldCloser::close`).
pub fn run(mut app: App, stop: &AtomicBool, settings: ShutdownSettings) -> RunOutcome {
    // What Bevy's runner does for a caller that did not finish the app: the plugins' `finish`
    // (lightyear, `ServerPlugin`) must run before the first tick. No server plugin waits in
    // `ready`; a render plugin would also need the task pools ticked on the main thread.
    while app.plugins_state() == PluginsState::Adding {
        std::thread::yield_now();
    }
    if app.plugins_state() == PluginsState::Ready {
        app.finish();
    }
    if app.plugins_state() == PluginsState::Finished {
        app.cleanup();
    }
    let exit = loop {
        let started = Instant::now();
        app.update();
        if let Some(exit) = app.should_exit() {
            break Some(exit);
        }
        if stop.load(Ordering::Relaxed) {
            break None;
        }
        if let Some(rest) = TICK_DURATION.checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    };
    let deadline = Instant::now() + settings.save_timeout.saturating_sub(settings.close_reserve);
    info!("server stopping: saving the world");
    let save = final_save(&mut app, deadline);
    // The generation pool, the sockets and the tick's side of the database go now, before
    // the caller closes the world.
    drop(app);
    RunOutcome { exit, save }
}

/// Runs [`FinalSave`], queues the barrier and drains the replies until it answers or
/// `deadline` passes. Without a world database (tests, a server without one) there is
/// nothing to wait for.
fn final_save(app: &mut App, deadline: Instant) -> FinalSaveReport {
    let world = app.world_mut();
    // Absent until a persistence owner adds a system to it: nothing to run then.
    let _ = world.try_run_schedule(FinalSave);
    let Some(mut database) = world.get_resource_mut::<WorldDatabase>() else {
        return FinalSaveReport {
            saved: true,
            failed_requests: 0,
        };
    };
    let client = &mut database.0;
    let mut barrier: Option<RequestId> = None;
    let mut failed_requests = 0;
    loop {
        if barrier.is_none() {
            match client.try_send(Request::Flush) {
                Ok(id) => barrier = Some(id),
                // The writer is behind: the replies drained below make room.
                Err(SendError::Full(_)) => {}
                Err(SendError::Closed(_)) => {
                    error!("final save: the world database has stopped");
                    return unsaved(failed_requests);
                }
            }
        }
        // Drain every reply, not only the barrier's: a full reply queue stalls the writer.
        loop {
            match client.try_recv() {
                Ok(Some(Reply { id, result })) => {
                    if let Err(e) = &result {
                        failed_requests += 1;
                        error!(request = id.0, error = %e, "final save: a request failed");
                    }
                    if Some(id) == barrier {
                        let saved = result.is_ok() && failed_requests == 0;
                        if saved {
                            info!("world saved");
                        }
                        return FinalSaveReport {
                            saved,
                            failed_requests,
                        };
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    error!(error = %e, "final save: the world database has stopped");
                    return unsaved(failed_requests);
                }
            }
        }
        if Instant::now() >= deadline {
            warn!(
                unanswered = client.pending(),
                "final save: deadline passed; what is queued still commits while the world \
                 closes, the rest is in the journal"
            );
            return unsaved(failed_requests);
        }
        std::thread::sleep(POLL);
    }
}

fn unsaved(failed_requests: usize) -> FinalSaveReport {
    FinalSaveReport {
        saved: false,
        failed_requests,
    }
}
