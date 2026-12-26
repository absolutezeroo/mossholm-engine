//! The server's own tick loop and its bounded final save (step S4b-7 of `reports/Chunk
//! persistence S4b.md`, as corrected by `reports/Chunk loads and server shutdown.md`).
//!
//! [`run`] replaces `App::run` in both binaries: one `app.update()` per `TICK_DURATION`, like
//! Bevy's `ScheduleRunnerPlugin` (disabled in `add_server_plugins`), until the app writes
//! `AppExit` or the stop flag is raised. Then [`Stopping`] is inserted and two more frames
//! run: in the first, lightyear's `Stop` is triggered **inside the frame** (its disconnect
//! packets leave in that frame's `PostUpdate`; triggered between frames, the next
//! `PreUpdate` would drop the links first and clients would only time out after 3 s) and
//! generation is cancelled; the second starts by closing the server (`close_servers`); in both, edits, streaming, generation, unloading and new players
//! are off ([`running`]), so the state being saved stops moving. Then the final save: the [`FinalSave`] schedule
//! (where each persistence owner queues what it still holds), a barrier request
//! (`Request::Flush`, served after everything queued before it), and a poll of the replies
//! until the barrier answers or the deadline of `shutdown_save_timeout_ms` minus
//! `shutdown_close_reserve_ms` passes. Then the app is dropped; the caller closes the world.
//!
//! Every committed tick is already durable (the journal, ADR 0024): an expired deadline only
//! loses what was never queued. Usually a checkpoint, which costs replay time; the last ticks
//! themselves when the queue stayed full, and the report says so. Logs go through
//! `tracing` only: a console being closed may refuse writes, and `println!` panics then.

#[cfg(test)]
mod tests;

use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bevy::app::PluginsState;
use bevy::ecs::message::MessageUpdateSystems;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::log::{error, info, warn};
use bevy::prelude::{
    App, AppExit, Commands, Entity, First, IntoScheduleConfigs as _, Query, Res, ResMut, Resource,
    Update, With, World, resource_added, resource_exists,
};
use game_persistence::{Reply, Request, RequestId, SendError};
use game_sim::TICK_DURATION;
use lightyear::connection::server::Stopping as ServerStopping;
use lightyear::prelude::server::{NetcodeServer, Stop, Stopped};
use lightyear::prelude::{Unlink, UnlinkReason};

use crate::world::{ChunkGeneration, ChunkSaves, WorldDatabase};

/// Default `shutdown_save_timeout_ms`: under Windows' 5 s console close, Docker's 10 s and
/// systemd's 90 s.
pub const DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS: u32 = 4_000;
pub const SHUTDOWN_SAVE_TIMEOUT_MS_RANGE: RangeInclusive<u32> = 100..=60_000;
/// Default `shutdown_close_reserve_ms`: kept for closing the database (its last WAL
/// checkpoint) inside the timeout. Provisional until measured.
pub const DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS: u32 = 500;
pub const SHUTDOWN_CLOSE_RESERVE_MS_RANGE: RangeInclusive<u32> = 0..=10_000;
/// `shutdown_save_timeout_ms - shutdown_close_reserve_ms` is at least this: the two stopping
/// frames (about 67 ms) and a drain both fit in it.
pub const MIN_SHUTDOWN_DRAIN_MS: u32 = 100;

/// Frames run after the stop request: the first sends lightyear's disconnect packets and
/// despawns the links, the second closes the server.
const STOP_FRAMES: usize = 2;

/// Time between two polls of the database replies during the final save.
const POLL: Duration = Duration::from_millis(1);

/// How long the final save may take (validated by the configuration: reserve < timeout).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShutdownSettings {
    /// From the stop request: the drain gets this minus `close_reserve`; closing the database
    /// after it is not bounded (a write another program locks out waits `busy_timeout`, and is
    /// tried again for `commit_retry`).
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

/// Present from the stop request on: the server is saving and closing.
#[derive(Resource, Debug)]
pub struct Stopping;

/// Present once the final save is answered: the time left goes to the explored chunks that still
/// wait for their first save ([`save_explored`]).
#[derive(Resource, Debug)]
pub(crate) struct SavingExplored;

/// Run condition of everything that changes the world or lets players in: false while
/// [`Stopping`].
pub fn running(stopping: Option<Res<'_, Stopping>>) -> bool {
    stopping.is_none()
}

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        stop_server
            .in_set(crate::schedule::ServerSet::Stop)
            .run_if(resource_added::<Stopping>),
    );
    app.add_systems(
        First,
        close_servers
            .after(MessageUpdateSystems)
            .run_if(resource_exists::<Stopping>),
    );
}

/// The first stopping frame: lightyear's `Stop` on the server (queued by `Commands`, applied
/// in this `Update`, so its disconnect packets leave in this frame's `PostUpdate`) and every
/// generation task cancelled (the running ones finish while the database drains).
pub(crate) fn stop_server(
    servers: Query<'_, '_, Entity, With<NetcodeServer>>,
    generation: Option<ResMut<'_, ChunkGeneration>>,
    mut commands: Commands<'_, '_>,
) {
    for server in &servers {
        commands.trigger(Stop { entity: server });
    }
    if let Some(mut generation) = generation {
        generation.cancel_all();
    }
}

/// The second stopping frame, before lightyear receives: closes the servers [`stop_server`]
/// stopped, exactly as lightyear's own `receive` would later in this frame (`Unlink`, then
/// `Stopped`), which then skips them.
///
/// lightyear 0.31.0 despawns the link of a client still connected at the `Stop` twice: in that
/// frame's `Last` (`Disconnecting`), then in the next `receive`, from the disconnections netcode
/// remembered. The second despawn finds no entity and Bevy warns; with `RUST_BACKTRACE` set,
/// formatting the warning's backtrace held the tick for 4.4 s in a build with debug
/// information, longer than the final save may last. `Stopped` makes netcode forget them.
fn close_servers(
    servers: Query<'_, '_, Entity, (With<NetcodeServer>, With<ServerStopping>)>,
    mut commands: Commands<'_, '_>,
) {
    for server in &servers {
        commands.trigger(Unlink {
            entity: server,
            reason: UnlinkReason::ServerStopped,
        });
        commands.entity(server).insert(Stopped);
    }
}

/// Run once when the server stops, after the last tick, with full `World` access: each
/// persistence owner adds a system that queues what it still holds (`try_send` on
/// `WorldDatabase`). The barrier is queued after it. The players are already gone then
/// (lightyear despawned them with their links in the first stopping frame): their state is
/// queued on `Disconnected`, or in `stop_server` before the `Stop`.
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
    /// Some of the last changes will never be in the database: a commit failed or the database
    /// stopped (nothing is written after that), or the deadline passed before every change was
    /// handed to it. Otherwise, when it is not `saved`, the database was only late: everything
    /// is queued, and still commits while the world closes.
    pub lost: bool,
}

impl FinalSaveReport {
    /// What the world is like at its next start when it is not `saved`, for the error the
    /// program ends with.
    pub fn next_start(&self) -> &'static str {
        if self.lost {
            "the world opens as the database last took it; the changes after that are lost"
        } else {
            "every change was handed to the database, which was late: the world opens with those \
             it wrote before it closed"
        }
    }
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
    // For the captures of a game whose client has its profiler on (single player): off, on a
    // dedicated server, the systems stay as they are.
    if game_profiler::is_on() {
        game_profiler_bevy::measure_systems(app.world_mut(), "server");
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
    // The budget counts from the stop request.
    let deadline = Instant::now() + settings.save_timeout.saturating_sub(settings.close_reserve);
    // The run's tick distribution, before the stopping frames add their own.
    crate::metrics::end_of_run(app.world_mut());
    info!("server stopping: saving the world");
    app.insert_resource(Stopping);
    // Part of the budget (about 2 ticks); no wait after the last one.
    for frame in 0..STOP_FRAMES {
        let started = Instant::now();
        app.update();
        if frame + 1 < STOP_FRAMES
            && let Some(rest) = TICK_DURATION.checked_sub(started.elapsed())
        {
            std::thread::sleep(rest);
        }
    }
    let save = final_save(&mut app, deadline);
    // The generation pool, the sockets and the tick's side of the database go now, before
    // the caller closes the world.
    drop(app);
    RunOutcome { exit, save }
}

/// Runs [`FinalSave`], queues the barrier and drains the replies until it answers or
/// `deadline` passes. Without a world database (tests, a server without one) there is
/// nothing to wait for.
pub(crate) fn final_save(app: &mut App, deadline: Instant) -> FinalSaveReport {
    let world = app.world_mut();
    if !world.contains_resource::<WorldDatabase>() {
        return FinalSaveReport {
            saved: true,
            failed_requests: 0,
            lost: false,
        };
    }
    let mut barrier: Option<RequestId> = None;
    let mut failed_requests = 0;
    if world
        .get_resource::<ChunkSaves>()
        .is_some_and(ChunkSaves::halted)
    {
        // A commit failed during the run: the ticks after it were refused, so whatever the
        // barrier says, the world is not saved.
        error!(
            "final save: chunk saves halted during the run; the world is saved up to the failure"
        );
        failed_requests += 1;
    }
    loop {
        if barrier.is_none() {
            // Each owner queues what it still holds; a full queue keeps some of it, so the
            // schedule runs again next round, and the barrier waits until all of it is queued
            // (the writer serves in order: the barrier then answers after all of it).
            let _ = world.try_run_schedule(FinalSave);
            let unsent = world
                .get_resource::<ChunkSaves>()
                .is_some_and(ChunkSaves::has_unsent);
            if !unsent {
                let Some(mut database) = world.get_resource_mut::<WorldDatabase>() else {
                    return unsaved(failed_requests);
                };
                match database.0.try_send(Request::Flush) {
                    Ok(id) => barrier = Some(id),
                    // The writer is behind: the replies drained below make room.
                    Err(SendError::Full(_)) => {}
                    Err(SendError::Closed(_)) => {
                        error!("final save: the world database has stopped");
                        return unsaved(failed_requests);
                    }
                }
            }
        }
        let Some(mut database) = world.get_resource_mut::<WorldDatabase>() else {
            return unsaved(failed_requests);
        };
        // Drain every reply, not only the barrier's: a full reply queue stalls the writer.
        let mut replies = Vec::new();
        let drained = loop {
            match database.0.try_recv() {
                Ok(Some(reply)) => replies.push(reply),
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
            }
        };
        let pending = database.0.pending();
        for reply in replies {
            // As `drain_replies` does in the run: a failed tick commit halts the chunk saves,
            // so the next round of `FinalSave` sends nothing after it.
            if let Some(mut saves) = world.get_resource_mut::<ChunkSaves>() {
                saves.on_reply(&reply);
            }
            let Reply { id, result } = reply;
            if let Err(e) = &result {
                failed_requests += 1;
                error!(request = id.0, error = %e, "final save: a request failed");
            }
            if Some(id) == barrier {
                let saved = result.is_ok() && failed_requests == 0;
                if saved {
                    info!("world saved");
                    save_explored(world, deadline);
                }
                return FinalSaveReport {
                    saved,
                    failed_requests,
                    lost: !saved,
                };
            }
        }
        if let Err(e) = drained {
            error!(error = %e, "final save: the world database has stopped");
            return unsaved(failed_requests);
        }
        if Instant::now() >= deadline {
            let unsent = world
                .get_resource::<ChunkSaves>()
                .is_some_and(ChunkSaves::has_unsent);
            if unsent {
                error!(
                    unanswered = pending,
                    "final save: deadline passed while the database was behind; what is queued \
                     still commits while the world closes, the changes never queued are lost"
                );
            } else {
                warn!(
                    unanswered = pending,
                    "final save: deadline passed; what is queued still commits while the world \
                     closes"
                );
            }
            return FinalSaveReport {
                lost: unsent || failed_requests > 0,
                ..unsaved(failed_requests)
            };
        }
        std::thread::sleep(POLL);
    }
}

/// Until `deadline`, saves the explored chunks that wait for their first save. After the world's own
/// changes, never before: a chunk nobody edited is made again identical, but for a world that goes on
/// with the land of another version of the generator one day (ADR 0020). What fails here is told
/// and loses nothing else.
fn save_explored(world: &mut World, deadline: Instant) {
    let waiting = |world: &World| {
        world.get_resource::<ChunkSaves>().map_or(0, |saves| {
            // A batch a full queue refused holds chunks no longer counted.
            saves.explored_waiting() + usize::from(saves.has_unsent())
        })
    };
    let first = waiting(world);
    if first == 0 {
        return;
    }
    world.insert_resource(SavingExplored);
    let mut left = first;
    while left > 0 && Instant::now() < deadline {
        let _ = world.try_run_schedule(FinalSave);
        let Some(mut database) = world.get_resource_mut::<WorldDatabase>() else {
            return;
        };
        let mut replies = Vec::new();
        while let Ok(Some(reply)) = database.0.try_recv() {
            replies.push(reply);
        }
        let idle = database.0.pending() == 0;
        for reply in replies {
            if let Err(e) = &reply.result {
                error!(request = reply.id.0, error = %e, "saving explored chunks: a request failed");
            }
            if let Some(mut saves) = world.get_resource_mut::<ChunkSaves>() {
                saves.on_reply(&reply);
            }
        }
        let now = waiting(world);
        if idle && now >= left {
            // Chunks whose bytes would have to be made again: there is no tick to do it in.
            break;
        }
        left = now;
        std::thread::sleep(POLL);
    }
    if left > 0 {
        warn!(
            left,
            of = first,
            "explored chunks left without their first save"
        );
    } else {
        info!(chunks = first, "explored chunks handed to the database");
    }
}

/// The save stopped before its barrier was answered.
fn unsaved(failed_requests: usize) -> FinalSaveReport {
    FinalSaveReport {
        saved: false,
        failed_requests,
        lost: true,
    }
}
