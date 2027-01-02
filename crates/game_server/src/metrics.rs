//! Server metrics (step D4 of `reports/Debug tooling.md`): the wall time of every server tick,
//! split by phase, a few counters the server already keeps, and a rate-limited `warn!` when a
//! tick is slow (`slow_tick.rs`); every tick also goes into histograms (`histogram.rs`, ADR
//! 0030), summarised when the server stops, and the dedicated server may write them to a
//! JSON Lines file (`file.rs`, `metrics_file`). Both binaries get them through `ServerPlugin`: the dedicated
//! server only logs; the `game` binary also hands each snapshot to its client app
//! ([`publish_metrics`]), which graphs it and shows it in the F3 overlay and the agent
//! channel's `game/status`.
//!
//! **What a tick is.** The server runs one `App::update` per tick (`shutdown::run`, one per
//! `TICK_DURATION`), and its work is spread over the whole
//! `Main` schedule: lightyear receives in `PreUpdate`, the simulation runs in `FixedMain`
//! (inside `RunFixedMainLoop`: once per update while the server keeps up, more to catch up
//! after a slow one), edits, chunk streaming and generation run in `Update`, lightyear
//! replicates and sends in `PostUpdate`. Timing `FixedMain` alone would miss streaming and
//! generation, the heaviest work; so a tick is the whole update, from before `First` to after
//! `Last`, and marks in between give the phases (`tick.rs`). Measured with the wall clock
//! (`Instant`) here, in the server: never in `game_sim` (INV-05).
//!
//! Nothing here blocks or walks the world (INV-09): the counters are kept by their owners
//! (`VoxelWorld::len`, `ChunkGeneration`, each link's `ChunkStream` and `EditLimiter`), summed
//! over at most `max_players` links.

mod file;
mod histogram;
mod publish;
mod slow_tick;
mod tick;

#[cfg(test)]
mod tests;

use std::time::Duration;

use bevy::prelude::*;
use serde::Serialize;

use crate::mechanisms::BlockCounters;
use crate::world::{ACQUIRE_UPDATE_BUCKETS, LOOKUP_WAIT_BUCKETS};

pub use file::{
    DEFAULT_METRICS_INTERVAL_MS, METRICS_INTERVAL_MS_RANGE, MetricsFile, MetricsFileError,
    MetricsFileSettings, start_metrics_file,
};
pub use histogram::{Percentiles, TickHistograms, TickPhase};
#[cfg(test)]
pub(crate) use histogram::{PhaseHistograms, lateness};
pub use publish::publish_metrics;
#[cfg(test)]
pub(crate) use slow_tick::SlowTickLog;
pub use slow_tick::{
    DEFAULT_SLOW_TICK_LOG_INTERVAL_MS, DEFAULT_SLOW_TICK_MS, SLOW_TICK_LOG_INTERVAL_MS_RANGE,
    SLOW_TICK_MS_RANGE, SlowTickSettings,
};
#[cfg(test)]
pub(crate) use tick::{SendStart, SimulationStart, TickStart, UpdateStart};

/// The server's state at the end of its last tick: a resource of the server app, rewritten by
/// the last system of every tick (schedule [`TickEnd`](crate::schedule::TickEnd)).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerMetrics {
    /// Server ticks measured since start.
    pub ticks: u64,
    /// Where the last tick's wall time went.
    pub times: TickTimes,
    /// What the last tick did.
    pub work: TickWork,
    /// Ticks slower than `slow_tick_ms` since start (logged or not).
    pub slow_ticks: u64,
    /// What the server counts, read at the end of that tick.
    pub counters: Counters,
    /// The biomes where the host's player is (single player's `HostLink`), by their indices in
    /// the world's settings: the client's debug overlay names them. None without a host or a
    /// generator that knows biomes.
    pub host_biomes: crate::world::BlockBiomes,
}

/// One tick's wall time, by phase (each phase ends where the next starts). A phase whose
/// mark is missing (a schedule order changed by another plugin) reads zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickTimes {
    /// From before `First` to after `Last`.
    pub total: Duration,
    /// From the previous tick's start to this one's: the runner keeps it at `TICK_DURATION`
    /// while ticks fit in it. Zero on the first tick.
    pub period: Duration,
    /// How late this tick started: the part of `period` past `TICK_DURATION` ([`lateness`]).
    /// A slow tick makes the next one late.
    pub lateness: Duration,
    /// `First` and `PreUpdate`: time update, lightyear's receive, input buffering.
    pub receive: Duration,
    /// `RunFixedMainLoop`: [`TickWork::fixed_steps`] simulation steps.
    pub simulation: Duration,
    /// `Update` and `SpawnScene`: edits, chunk streaming, generation, unloading.
    pub update: Duration,
    /// `PostUpdate` and `Last`: lightyear's replication and send.
    pub send: Duration,
    /// Part of `send`: from just before lightyear's `ReplicationSystems::Send` set (Replicon's
    /// change collection and message writing) to just after it, an upper bound of their wall
    /// time (other `PostUpdate` systems may run in parallel). Not a phase of its own: never
    /// added to the others.
    pub replication: Duration,
}

impl TickTimes {
    /// The phase that took longest, by name, for the slow-tick log. On a tie the earlier
    /// phase wins (a later one must be strictly longer to replace it), so all-zero times name
    /// `receive`.
    pub fn largest_phase(&self) -> (&'static str, Duration) {
        [
            ("receive", self.receive),
            ("simulation", self.simulation),
            ("update", self.update),
            ("send", self.send),
        ]
        .into_iter()
        .fold(("receive", Duration::ZERO), |largest, phase| {
            if phase.1 > largest.1 { phase } else { largest }
        })
    }
}

/// What one tick did: the differences between two snapshots' counters. The sums over the
/// connected clients drop when one leaves: that tick's difference then reads zero, never
/// negative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickWork {
    /// Simulation steps run (the simulation tick's advance).
    pub fixed_steps: u32,
    /// Generated chunks put in the world.
    pub chunks_generated: u64,
    /// Chunks read from the world database and put in the world.
    pub chunks_read: u64,
    pub chunks_sent: u64,
    pub bytes_sent: u64,
    /// Edits answered, accepted or refused.
    pub edits: u64,
}

/// What the server counts, each read from its owner at the end of a tick (`tick.rs`). In the metrics file each is a
/// column under its own name, which never changes; the two that are lists are only shown.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// The simulation tick at the end of the last server tick (`game_sim::Tick`, lightyear's).
    pub tick: u32,
    /// The world's clock at the end of that tick, in game ticks (ADR 0052): it goes on from one
    /// run to the next.
    pub world_clock: u64,
    /// Connected clients (links with a chunk stream).
    pub clients: usize,
    /// Chunks in memory (`VoxelWorld::len`).
    pub chunks_loaded: usize,
    /// Acquire tasks in flight (`ChunkGeneration::in_progress_len`): a load from the world
    /// database, else a generation.
    pub chunks_generating: usize,
    /// Chunks generated and put in the world since start (never saved: misses only).
    pub chunks_generated: u64,
    /// Chunks read back from the world database and put in the world since start (hits).
    pub chunks_read: u64,
    /// Loads that failed for a passing reason since start (each retried later).
    pub chunk_loads_failed: u64,
    /// Saved chunks found unreadable since start (quarantined: should stay 0).
    pub chunks_quarantined: u64,
    /// Lookups answered by the world database since start, by wait: under 1 ms, 1 to 5,
    /// 5 to 33 (a tick), 33 and over (`world::LOOKUP_WAIT_BOUNDS_MS`).
    #[serde(skip)]
    pub lookup_waits: [u64; LOOKUP_WAIT_BUCKETS],
    /// Acquires integrated since start, by server updates from start to integration: 1 (no
    /// update added), 2, 3 and more.
    #[serde(skip)]
    pub acquire_updates: [u64; ACQUIRE_UPDATE_BUCKETS],
    /// Chunks sent and not acknowledged yet, every client together.
    pub chunks_in_flight: usize,
    /// Chunks and their bytes (`message_cost`) sent to the clients connected now, since each
    /// connected: a client that leaves takes its share with it.
    pub chunks_sent: u64,
    pub bytes_sent: u64,
    /// Edits accepted and refused for the clients connected now, since each connected.
    pub edits_accepted: u64,
    pub edits_rejected: u64,
    /// Failures of the server's systems, commands and observers since start (`failures.rs`), logged
    /// or not: should stay 0.
    pub system_failures: u64,
    /// Requests to the world database's writer not answered yet (`DbClient::pending`).
    pub db_pending: usize,
    /// Requests the writer's queue refused since start because it was full (the writer
    /// behind the tick: edits are refused meanwhile).
    pub db_full_sends: u64,
    /// Player interest (ADR 0032, `PlayerInterest`): candidate pairs (within the radius,
    /// each pair once); players shown to and hidden from a client since start; players whose
    /// cell change waits past the per-tick budget.
    pub visible_pairs: usize,
    /// Players received over all clients, after the visible cap (IM-10): the average a client
    /// receives is `interest_received / players`.
    pub interest_received: usize,
    pub interest_shown: u64,
    pub interest_hidden: u64,
    pub interest_queued: usize,
    /// Players online and identities whose player is loading (`Sessions`).
    pub players_online: usize,
    pub players_joining: usize,
    /// Logins refused since start, whatever the reason (`Sessions::refused`).
    pub joins_refused: u64,
    /// For the clients connected now, since each connected: movement inputs dropped by the
    /// rate limit (`game_net::RejectedInputs`), edit requests dropped past the per-frame cap
    /// (`EditLimiter::dropped`), chunk acks dropped past the window (`ChunkStream`).
    pub inputs_rejected: u64,
    pub edit_requests_dropped: u64,
    pub acks_dropped: u64,
    /// Connected clients whose chunk stream is throttled for abusing acks.
    pub throttled_links: usize,
    /// What blocks do on their own, since start and now (`mechanisms::BlockUpdates`).
    #[serde(flatten)]
    pub blocks: BlockCounters,
    /// Structures brought down since the start (ADR 0045), and their cells.
    pub collapses_made: u64,
    pub collapses_cells: u64,
    /// Realms made on demand since the start (ADR 0109), and those of them that ended.
    pub realms_made: u64,
    pub realms_ended: u64,
    /// Stacks that lie in the loaded chunks (ADR 0091), and those of them that move.
    pub lying: usize,
    pub lying_moving: usize,
    /// Creatures in the world, and those of them being moved.
    pub creatures: usize,
    pub creatures_moving: usize,
    /// The far view (ADR 0046, `ServerSurface`): tiles built and cached since start, tiles
    /// cached now, builds in flight.
    pub far_tiles_built: u64,
    pub far_tiles_cached: usize,
    pub far_builds: usize,
    /// Far view tiles and their bytes (`far::tile_cost`) sent to the clients connected now,
    /// since each connected.
    pub far_tiles_sent: u64,
    pub far_tile_bytes: u64,
}

impl ServerMetrics {
    /// The snapshot after this one: the tick measured as `times` (`slow` if over the
    /// threshold), the counters `now`, and what changed in between.
    pub(crate) fn next(&self, times: TickTimes, now: Counters, slow: bool) -> Self {
        let before = &self.counters;
        let answered =
            |counted: &Counters| (counted.edits_accepted).saturating_add(counted.edits_rejected);
        Self {
            ticks: self.ticks.saturating_add(1),
            times,
            work: TickWork {
                // The first tick has no previous tick to count from.
                fixed_steps: if self.ticks == 0 {
                    0
                } else {
                    now.tick.wrapping_sub(before.tick)
                },
                chunks_generated: (now.chunks_generated).saturating_sub(before.chunks_generated),
                chunks_read: now.chunks_read.saturating_sub(before.chunks_read),
                chunks_sent: now.chunks_sent.saturating_sub(before.chunks_sent),
                bytes_sent: now.bytes_sent.saturating_sub(before.bytes_sent),
                edits: answered(&now).saturating_sub(answered(before)),
            },
            slow_ticks: self.slow_ticks.saturating_add(u64::from(slow)),
            counters: now,
            // Set by `end_tick` from the host's position, after this.
            host_biomes: self.host_biomes,
        }
    }
}

/// When the server stops (`shutdown::run`, before the stopping frames): the run's tick
/// distribution in the log and, with a metrics file, its `end` row.
pub(crate) fn end_of_run(world: &mut World) {
    if let Some(histograms) = world.get_resource::<TickHistograms>() {
        histograms.log_summary();
    }
    file::write_end(world);
}

/// The tick measurement and the slow-tick log, in every server (`ServerPlugin`).
pub(crate) fn plugin(app: &mut App) {
    app.add_plugins(tick::plugin);
}
