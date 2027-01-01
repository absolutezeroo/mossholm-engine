//! The integrated server's metrics (single player, step D4 of `reports/Debug tooling.md`): the
//! `game` binary's server thread publishes one [`ServerMetricsSample`] per server tick into a
//! latest-wins mailbox ([`server_metrics_feed`]), and the client reads it once per frame into
//! Bevy diagnostics under `server/...` (a graph of F3 draws `server/tick/ms`; the agent channel's
//! telemetry records them all) and into [`LatestServerMetrics`] (F3 overlay, `game/status`).
//! Against a remote server nothing is published: no diagnostic is registered, the overlay and
//! `game/status` have no server part and the graph says "no data".
//!
//! The mailbox never blocks either thread (`try_lock` on both sides) and holds one sample.
//! An unread sample is folded into the next ([`ServerMetricsSample::absorb`]): the counters
//! are the newest, the tick times are those of the slowest tick since the client's last read,
//! so a spike is never lost to a client frame slower than a server tick.
//!
//! The sample is the client's own type: `game_client` may not depend on `game_server`
//! (`cargo xtask deps-check`); the `game` binary converts the server's `ServerMetrics`.

use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use bevy::diagnostic::{Diagnostic, DiagnosticPath, Diagnostics, RegisterDiagnostic};
use bevy::prelude::*;

use crate::debug_options::DebugSettings;

/// The slowest server tick since the previous sample the client read, in ms (a graph of
/// F3).
pub const TICK_MS: DiagnosticPath = DiagnosticPath::const_new("server/tick/ms");
/// That tick's period (from the previous tick's start) and phases, in ms.
pub const TICK_PERIOD_MS: DiagnosticPath = DiagnosticPath::const_new("server/tick/period_ms");
pub const TICK_RECEIVE_MS: DiagnosticPath = DiagnosticPath::const_new("server/tick/receive_ms");
pub const TICK_SIMULATION_MS: DiagnosticPath =
    DiagnosticPath::const_new("server/tick/simulation_ms");
pub const TICK_UPDATE_MS: DiagnosticPath = DiagnosticPath::const_new("server/tick/update_ms");
pub const TICK_SEND_MS: DiagnosticPath = DiagnosticPath::const_new("server/tick/send_ms");
/// Simulation steps that tick ran (more than 1: catching up).
pub const TICK_FIXED_STEPS: DiagnosticPath = DiagnosticPath::const_new("server/tick/fixed_steps");
/// Server ticks the sample covers (more than 1: the client read less often than the server
/// ticked).
pub const TICK_COUNT: DiagnosticPath = DiagnosticPath::const_new("server/tick/count");
/// Slow ticks since the server started (a running total).
pub const SLOW_TICKS: DiagnosticPath = DiagnosticPath::const_new("server/tick/slow");
pub const CLIENTS: DiagnosticPath = DiagnosticPath::const_new("server/clients");
pub const CHUNKS_LOADED: DiagnosticPath = DiagnosticPath::const_new("server/chunks/loaded");
/// Generation tasks in flight.
pub const CHUNKS_GENERATING: DiagnosticPath = DiagnosticPath::const_new("server/chunks/generating");
/// Chunks generated since the server started (a running total): never saved, so misses.
pub const CHUNKS_GENERATED: DiagnosticPath = DiagnosticPath::const_new("server/chunks/generated");
/// Chunks read back from the world database since the server started (hits).
pub const CHUNKS_READ: DiagnosticPath = DiagnosticPath::const_new("server/chunks/read");
/// Chunk loads that failed for a passing reason (each retried) and saved chunks found
/// unreadable (quarantined), since the server started: both should stay 0.
pub const CHUNK_LOADS_FAILED: DiagnosticPath =
    DiagnosticPath::const_new("server/chunks/load_failures");
pub const CHUNKS_QUARANTINED: DiagnosticPath =
    DiagnosticPath::const_new("server/chunks/quarantined");
/// World database lookups since the server started, by wait from the acquire's start to the
/// answer (running totals per bucket): under 1 ms, 1 to 5, 5 to 33 (a tick), 33 and over.
pub const LOOKUP_UNDER_1MS: DiagnosticPath =
    DiagnosticPath::const_new("server/acquire/lookup_under_1ms");
pub const LOOKUP_1_TO_5MS: DiagnosticPath =
    DiagnosticPath::const_new("server/acquire/lookup_1_to_5ms");
pub const LOOKUP_5_TO_33MS: DiagnosticPath =
    DiagnosticPath::const_new("server/acquire/lookup_5_to_33ms");
pub const LOOKUP_33MS_AND_OVER: DiagnosticPath =
    DiagnosticPath::const_new("server/acquire/lookup_33ms_and_over");
/// Acquires integrated since the server started, by server updates from start to integration
/// (running totals per bucket): 1 (no update added), 2, 3 and more.
pub const ACQUIRE_UPDATES_1: DiagnosticPath = DiagnosticPath::const_new("server/acquire/updates_1");
pub const ACQUIRE_UPDATES_2: DiagnosticPath = DiagnosticPath::const_new("server/acquire/updates_2");
pub const ACQUIRE_UPDATES_3_AND_MORE: DiagnosticPath =
    DiagnosticPath::const_new("server/acquire/updates_3_and_more");
/// Chunks sent and not acknowledged yet.
pub const CHUNKS_IN_FLIGHT: DiagnosticPath = DiagnosticPath::const_new("server/chunks/in_flight");
/// Chunks and bytes sent to the connected clients (running totals).
pub const CHUNKS_SENT: DiagnosticPath = DiagnosticPath::const_new("server/chunks/sent");
pub const BYTES_SENT: DiagnosticPath = DiagnosticPath::const_new("server/chunks/sent_bytes");
/// Edits accepted and refused (running totals).
pub const EDITS_ACCEPTED: DiagnosticPath = DiagnosticPath::const_new("server/edits/accepted");
pub const EDITS_REJECTED: DiagnosticPath = DiagnosticPath::const_new("server/edits/rejected");
/// Cells of fluids that had their turn since the server started (a running total).
pub const FLUID_STEPS: DiagnosticPath = DiagnosticPath::const_new("server/work/fluid_steps");
/// Cells of fluids that wait for theirs: more and more, when the server's limit holds them back.
pub const FLUID_WAITING: DiagnosticPath = DiagnosticPath::const_new("server/work/fluid_waiting");
/// Carriers of signals whose strength changed (a running total), and those that wait.
pub const SIGNALS_WRITTEN: DiagnosticPath =
    DiagnosticPath::const_new("server/work/signals_written");
pub const SIGNALS_WAITING: DiagnosticPath =
    DiagnosticPath::const_new("server/work/signals_waiting");
/// Rules blocks ran (a running total), and events that wait to be judged.
pub const RESPONSES_MADE: DiagnosticPath = DiagnosticPath::const_new("server/work/responses_made");
pub const RESPONSES_WAITING: DiagnosticPath =
    DiagnosticPath::const_new("server/work/responses_waiting");
/// Changes blocks were owed after a time (a running total), and those pending.
pub const SCHEDULED_MADE: DiagnosticPath = DiagnosticPath::const_new("server/work/scheduled_made");
pub const SCHEDULED_WAITING: DiagnosticPath =
    DiagnosticPath::const_new("server/work/scheduled_waiting");
/// Blocks moved by others that push (a running total), and those that wait to push.
pub const PUSHES_MOVED: DiagnosticPath = DiagnosticPath::const_new("server/work/pushes_moved");
pub const PUSHES_WAITING: DiagnosticPath = DiagnosticPath::const_new("server/work/pushes_waiting");
/// Stacks of items that lie in the loaded chunks, and those of them that move.
pub const LYING: DiagnosticPath = DiagnosticPath::const_new("server/work/lying");
pub const LYING_MOVING: DiagnosticPath = DiagnosticPath::const_new("server/work/lying_moving");
/// Creatures in the world, and those of them being moved.
pub const CREATURES: DiagnosticPath = DiagnosticPath::const_new("server/work/creatures");
pub const CREATURES_MOVING: DiagnosticPath =
    DiagnosticPath::const_new("server/work/creatures_moving");

/// Every `server/...` diagnostic with its suffix.
pub const PATHS: [(DiagnosticPath, &str); 42] = [
    (TICK_MS, " ms"),
    (TICK_PERIOD_MS, " ms"),
    (TICK_RECEIVE_MS, " ms"),
    (TICK_SIMULATION_MS, " ms"),
    (TICK_UPDATE_MS, " ms"),
    (TICK_SEND_MS, " ms"),
    (TICK_FIXED_STEPS, ""),
    (TICK_COUNT, ""),
    (SLOW_TICKS, ""),
    (CLIENTS, ""),
    (CHUNKS_LOADED, ""),
    (CHUNKS_GENERATING, ""),
    (CHUNKS_GENERATED, ""),
    (CHUNKS_READ, ""),
    (CHUNK_LOADS_FAILED, ""),
    (CHUNKS_QUARANTINED, ""),
    (LOOKUP_UNDER_1MS, ""),
    (LOOKUP_1_TO_5MS, ""),
    (LOOKUP_5_TO_33MS, ""),
    (LOOKUP_33MS_AND_OVER, ""),
    (ACQUIRE_UPDATES_1, ""),
    (ACQUIRE_UPDATES_2, ""),
    (ACQUIRE_UPDATES_3_AND_MORE, ""),
    (CHUNKS_IN_FLIGHT, ""),
    (CHUNKS_SENT, ""),
    (BYTES_SENT, " B"),
    (EDITS_ACCEPTED, ""),
    (EDITS_REJECTED, ""),
    (FLUID_STEPS, ""),
    (FLUID_WAITING, ""),
    (SIGNALS_WRITTEN, ""),
    (SIGNALS_WAITING, ""),
    (RESPONSES_MADE, ""),
    (RESPONSES_WAITING, ""),
    (SCHEDULED_MADE, ""),
    (SCHEDULED_WAITING, ""),
    (PUSHES_MOVED, ""),
    (PUSHES_WAITING, ""),
    (LYING, ""),
    (LYING_MOVING, ""),
    (CREATURES, ""),
    (CREATURES_MOVING, ""),
];

/// One server tick's wall time, by phase (`game_server::TickTimes`, plus its fixed steps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerTickTimes {
    pub total: Duration,
    /// From the previous tick's start: the tick period (33.3 ms while the server keeps up).
    pub period: Duration,
    /// lightyear's receive (`First`, `PreUpdate`).
    pub receive: Duration,
    /// The simulation steps (`FixedMain`).
    pub simulation: Duration,
    /// Edits, chunk streaming, generation, unloading (`Update`).
    pub update: Duration,
    /// lightyear's replication and send (`PostUpdate`, `Last`).
    pub send: Duration,
    pub fixed_steps: u32,
}

/// What the world does by itself (`game_server::ServerMetrics`): the totals since the server
/// started, and what waits or lies there now. The paths `server/work/...` say what each is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerWork {
    pub fluid_steps: u64,
    pub fluid_waiting: usize,
    pub signals_written: u64,
    pub signals_waiting: usize,
    pub responses_made: u64,
    pub responses_waiting: usize,
    pub scheduled_made: u64,
    pub scheduled_waiting: usize,
    pub pushes_moved: u64,
    pub pushes_waiting: usize,
    pub lying: usize,
    pub lying_moving: usize,
    pub creatures: usize,
    pub creatures_moving: usize,
}

/// What the integrated server reports, as the client shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerMetricsSample {
    /// The simulation tick at the end of the newest server tick.
    pub tick: u32,
    /// The slowest of the server ticks this sample covers.
    pub slowest: ServerTickTimes,
    /// Server ticks this sample covers: 1 while the client reads every one.
    pub ticks: u32,
    /// Ticks slower than the server's `slow_tick_ms` since it started.
    pub slow_ticks: u64,
    pub clients: usize,
    pub chunks_loaded: usize,
    pub chunks_generating: usize,
    pub chunks_generated: u64,
    /// Read back from the world database (`chunks_read` of the counters of `game_server::ServerMetrics`).
    pub chunks_read: u64,
    pub chunk_loads_failed: u64,
    pub chunks_quarantined: u64,
    /// Running totals per bucket (see [`LOOKUP_UNDER_1MS`] and [`ACQUIRE_UPDATES_1`]).
    pub lookup_waits: [u64; 4],
    pub acquire_updates: [u64; 3],
    pub chunks_in_flight: usize,
    pub chunks_sent: u64,
    pub bytes_sent: u64,
    pub edits_accepted: u64,
    pub edits_rejected: u64,
    pub work: ServerWork,
    /// The biome under the host's player, by name (`None`: no player yet). Only the
    /// integrated server reports it: a remote server's biomes are not on the wire yet.
    pub biome: Option<String>,
    /// The cave biome where that player is, by name; `None` above the ground or near it.
    pub cave_biome: Option<String>,
}

impl ServerMetricsSample {
    /// Folds `older`, published before this one and never read, into this one: the counters
    /// stay this one's, the slowest tick of both is kept, the tick counts add up.
    pub fn absorb(&mut self, older: &Self) {
        if older.slowest.total > self.slowest.total {
            self.slowest = older.slowest;
        }
        self.ticks = self.ticks.saturating_add(older.ticks);
    }
}

/// The mailbox: one sample, latest wins (folded, see [`ServerMetricsSample::absorb`]).
type Slot = Arc<Mutex<Option<ServerMetricsSample>>>;

/// A new mailbox: the publisher goes to the server thread, the feed to the client app
/// ([`show_server_metrics`]).
pub fn server_metrics_feed() -> (ServerMetricsPublisher, ServerMetricsFeed) {
    let slot = Slot::default();
    (
        ServerMetricsPublisher {
            slot: Arc::clone(&slot),
            held: None,
        },
        ServerMetricsFeed { slot },
    )
}

/// The server thread's end of the mailbox. `Send` and `Sync`: it moves into the server's
/// `publish_metrics` sink.
#[derive(Debug)]
pub struct ServerMetricsPublisher {
    slot: Slot,
    /// A sample that found the mailbox locked by the reader: folded into the next one.
    held: Option<ServerMetricsSample>,
}

impl ServerMetricsPublisher {
    /// Puts `sample` in the mailbox, folding in any unread one. Never blocks: if the client
    /// is reading at that very moment, the sample is kept and goes out with the next one.
    pub fn publish(&mut self, mut sample: ServerMetricsSample) {
        if let Some(held) = self.held.take() {
            sample.absorb(&held);
        }
        match try_lock(&self.slot) {
            Some(mut slot) => {
                if let Some(unread) = slot.take() {
                    sample.absorb(&unread);
                }
                *slot = Some(sample);
            }
            None => self.held = Some(sample),
        }
    }
}

/// The client's end of the mailbox, a resource of the client app.
#[derive(Resource, Debug)]
pub struct ServerMetricsFeed {
    slot: Slot,
}

impl ServerMetricsFeed {
    /// The sample published since the last call, if any. Never blocks: if the server is
    /// publishing at that very moment, `None` (the sample is read next frame).
    pub fn take(&self) -> Option<ServerMetricsSample> {
        try_lock(&self.slot).and_then(|mut slot| slot.take())
    }
}

/// The lock if free. A poisoned lock is taken all the same: under it, only copies and
/// saturating additions run, which cannot leave the sample half written.
fn try_lock(slot: &Slot) -> Option<MutexGuard<'_, Option<ServerMetricsSample>>> {
    match slot.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// The last sample read, for the overlay and `game/status`. Absent without an integrated
/// server.
#[derive(Resource, Default, Debug)]
pub struct LatestServerMetrics(pub Option<ServerMetricsSample>);

/// Shows the integrated server's metrics in this client app: registers the `server/...`
/// diagnostics (history `DebugSettings::graph_history`) and [`LatestServerMetrics`], and reads
/// the [`ServerMetricsFeed`] resource in `PreUpdate` while there is one, so this frame's
/// overlay and status see the sample. The `game` binary calls it once, then inserts each
/// session's feed; a client of a remote server does not.
pub fn show_server_metrics(app: &mut App) {
    let history = app.world().get_resource::<DebugSettings>().map_or_else(
        || DebugSettings::default().graph_history,
        |s| s.graph_history,
    );
    for (path, suffix) in PATHS {
        app.register_diagnostic(
            Diagnostic::new(path)
                .with_suffix(suffix)
                .with_max_history_length(history),
        );
    }
    app.init_resource::<LatestServerMetrics>().add_systems(
        PreUpdate,
        read_server_metrics.run_if(resource_exists::<ServerMetricsFeed>),
    );
}

/// Takes the new sample, if any: one measurement per sample, so the graphs and the telemetry
/// get one point per read, never a repeated one.
fn read_server_metrics(
    feed: Res<'_, ServerMetricsFeed>,
    mut latest: ResMut<'_, LatestServerMetrics>,
    mut diagnostics: Diagnostics<'_, '_>,
) {
    let Some(sample) = feed.take() else {
        return;
    };
    latest.0 = Some(sample.clone());
    let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
    let (tick, work) = (sample.slowest, sample.work);
    for (path, value) in [
        (TICK_MS, ms(tick.total)),
        (TICK_PERIOD_MS, ms(tick.period)),
        (TICK_RECEIVE_MS, ms(tick.receive)),
        (TICK_SIMULATION_MS, ms(tick.simulation)),
        (TICK_UPDATE_MS, ms(tick.update)),
        (TICK_SEND_MS, ms(tick.send)),
        (TICK_FIXED_STEPS, f64::from(tick.fixed_steps)),
        (TICK_COUNT, f64::from(sample.ticks)),
        (SLOW_TICKS, sample.slow_ticks as f64),
        (CLIENTS, sample.clients as f64),
        (CHUNKS_LOADED, sample.chunks_loaded as f64),
        (CHUNKS_GENERATING, sample.chunks_generating as f64),
        (CHUNKS_GENERATED, sample.chunks_generated as f64),
        (CHUNKS_READ, sample.chunks_read as f64),
        (CHUNK_LOADS_FAILED, sample.chunk_loads_failed as f64),
        (CHUNKS_QUARANTINED, sample.chunks_quarantined as f64),
        (LOOKUP_UNDER_1MS, sample.lookup_waits[0] as f64),
        (LOOKUP_1_TO_5MS, sample.lookup_waits[1] as f64),
        (LOOKUP_5_TO_33MS, sample.lookup_waits[2] as f64),
        (LOOKUP_33MS_AND_OVER, sample.lookup_waits[3] as f64),
        (ACQUIRE_UPDATES_1, sample.acquire_updates[0] as f64),
        (ACQUIRE_UPDATES_2, sample.acquire_updates[1] as f64),
        (ACQUIRE_UPDATES_3_AND_MORE, sample.acquire_updates[2] as f64),
        (CHUNKS_IN_FLIGHT, sample.chunks_in_flight as f64),
        (CHUNKS_SENT, sample.chunks_sent as f64),
        (BYTES_SENT, sample.bytes_sent as f64),
        (EDITS_ACCEPTED, sample.edits_accepted as f64),
        (EDITS_REJECTED, sample.edits_rejected as f64),
        (FLUID_STEPS, work.fluid_steps as f64),
        (FLUID_WAITING, work.fluid_waiting as f64),
        (SIGNALS_WRITTEN, work.signals_written as f64),
        (SIGNALS_WAITING, work.signals_waiting as f64),
        (RESPONSES_MADE, work.responses_made as f64),
        (RESPONSES_WAITING, work.responses_waiting as f64),
        (SCHEDULED_MADE, work.scheduled_made as f64),
        (SCHEDULED_WAITING, work.scheduled_waiting as f64),
        (PUSHES_MOVED, work.pushes_moved as f64),
        (PUSHES_WAITING, work.pushes_waiting as f64),
        (LYING, work.lying as f64),
        (LYING_MOVING, work.lying_moving as f64),
        (CREATURES, work.creatures as f64),
        (CREATURES_MOVING, work.creatures_moving as f64),
    ] {
        diagnostics.add_measurement(&path, || value);
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use bevy::diagnostic::{DiagnosticsPlugin, DiagnosticsStore};

    use super::*;

    fn sample(tick: u32, total_ms: u64) -> ServerMetricsSample {
        ServerMetricsSample {
            tick,
            slowest: ServerTickTimes {
                total: Duration::from_millis(total_ms),
                ..ServerTickTimes::default()
            },
            ticks: 1,
            chunks_loaded: tick as usize,
            ..ServerMetricsSample::default()
        }
    }

    #[test]
    fn the_mailbox_keeps_the_newest_counters_and_the_slowest_tick() {
        let (mut publisher, feed) = server_metrics_feed();
        assert_eq!(feed.take(), None);
        publisher.publish(sample(1, 4));
        publisher.publish(sample(2, 90));
        publisher.publish(sample(3, 5));
        let read = feed.take().expect("published");
        assert_eq!(read.tick, 3);
        assert_eq!(read.chunks_loaded, 3, "the newest counters");
        assert_eq!(
            read.slowest.total,
            Duration::from_millis(90),
            "the spike kept"
        );
        assert_eq!(read.ticks, 3);
        assert_eq!(feed.take(), None, "read once");
        publisher.publish(sample(4, 6));
        let next = feed.take().expect("published");
        assert_eq!((next.tick, next.ticks), (4, 1));
        assert_eq!(
            next.slowest.total,
            Duration::from_millis(6),
            "a fresh window"
        );
    }

    /// Neither end waits for the other: a publish while the reader holds the lock keeps the
    /// sample for the next publish, a read while the publisher holds it reads nothing.
    #[test]
    fn neither_end_ever_blocks() {
        let (mut publisher, feed) = server_metrics_feed();
        {
            let _reader = feed.slot.lock().unwrap();
            publisher.publish(sample(1, 80));
            assert!(publisher.held.is_some(), "kept, not waited for");
        }
        publisher.publish(sample(2, 3));
        let read = feed.take().expect("published");
        assert_eq!((read.tick, read.ticks), (2, 2));
        assert_eq!(read.slowest.total, Duration::from_millis(80));

        publisher.publish(sample(3, 3));
        let guard = publisher.slot.lock().unwrap();
        assert_eq!(feed.take(), None, "not waited for");
        drop(guard);
        assert_eq!(feed.take().map(|s| s.tick), Some(3));
    }

    /// Across threads, as in the `game` binary: the publisher never waits, whatever the reader
    /// does, and the last sample is never lost.
    #[test]
    fn the_last_sample_always_arrives_across_threads() {
        let (mut publisher, feed) = server_metrics_feed();
        let server = thread::spawn(move || {
            for tick in 1..=10_000 {
                publisher.publish(sample(tick, u64::from(tick % 7)));
            }
            publisher
        });
        let mut last = None;
        let mut ticks = 0_u64;
        let mut read = |feed: &ServerMetricsFeed| {
            if let Some(got) = feed.take() {
                ticks += u64::from(got.ticks);
                last = Some(got.tick);
            }
        };
        while !server.is_finished() {
            read(&feed);
        }
        // The next tick flushes a sample held while the client was reading.
        let mut publisher = server.join().unwrap();
        publisher.publish(sample(10_001, 0));
        read(&feed);
        assert_eq!(last, Some(10_001));
        assert_eq!(ticks, 10_001, "every tick counted in exactly one sample");
    }

    fn app() -> (App, ServerMetricsPublisher) {
        let (publisher, feed) = server_metrics_feed();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiagnosticsPlugin));
        show_server_metrics(&mut app);
        app.insert_resource(feed);
        (app, publisher)
    }

    #[test]
    fn the_server_diagnostics_are_registered_and_fed_once_per_sample() {
        let (mut app, mut publisher) = app();
        let store = app.world().resource::<DiagnosticsStore>();
        for (path, _) in PATHS {
            let diagnostic = store.get(&path).expect("registered");
            assert_eq!(
                diagnostic.get_max_history_length(),
                DebugSettings::default().graph_history
            );
        }
        app.update();
        assert_eq!(app.world().resource::<LatestServerMetrics>().0, None);

        publisher.publish(ServerMetricsSample {
            work: ServerWork {
                fluid_steps: 900,
                lying_moving: 40,
                ..ServerWork::default()
            },
            ..sample(7, 12)
        });
        app.update();
        app.update();
        let store = app.world().resource::<DiagnosticsStore>();
        let tick = store.get(&TICK_MS).unwrap();
        assert_eq!(tick.value(), Some(12.0));
        assert_eq!(tick.history_len(), 1, "one point per sample, not per frame");
        assert_eq!(
            store.get(&CHUNKS_LOADED).and_then(Diagnostic::value),
            Some(7.0)
        );
        let value = |path: &DiagnosticPath| store.get(path).and_then(Diagnostic::value);
        assert_eq!(value(&FLUID_STEPS), Some(900.0));
        assert_eq!(value(&LYING_MOVING), Some(40.0));
        assert_eq!(
            app.world()
                .resource::<LatestServerMetrics>()
                .0
                .as_ref()
                .map(|s| s.tick),
            Some(7)
        );
    }

    #[test]
    fn a_remote_server_registers_nothing() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiagnosticsPlugin));
        let store = app.world().resource::<DiagnosticsStore>();
        assert!(store.get(&TICK_MS).is_none());
        assert!(app.world().get_resource::<LatestServerMetrics>().is_none());
    }
}
