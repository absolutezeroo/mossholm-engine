//! Server metrics (step D4 of `reports/Debug tooling.md`): the wall time of every server tick,
//! split by phase, a few counters the server already keeps, and a rate-limited `warn!` when a
//! tick is slow (`slow_tick.rs`); every tick also goes into histograms (`histogram.rs`, ADR
//! 0030), summarised when the server stops, and the dedicated server may write them to a
//! JSON Lines file (`file.rs`, `metrics_file`). Both binaries get them through `ServerPlugin`: the dedicated
//! server only logs; the `game` binary also hands each snapshot to its client app
//! ([`publish_metrics`]), which graphs it (F3+2) and shows it in the F3 overlay and the agent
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

use crate::world::{ACQUIRE_UPDATE_BUCKETS, LOOKUP_WAIT_BUCKETS};

pub use file::{
    DEFAULT_METRICS_INTERVAL_MS, FORMAT_VERSION, METRICS_INTERVAL_MS_RANGE, MetricsFile,
    MetricsFileError, start_metrics_file,
};
pub use histogram::{
    MAX_RECORDED, Percentiles, PhaseHistograms, TickHistograms, TickPhase, lateness,
};
pub use publish::publish_metrics;
pub use slow_tick::{
    DEFAULT_SLOW_TICK_LOG_INTERVAL_MS, DEFAULT_SLOW_TICK_MS, SLOW_TICK_LOG_INTERVAL_MS_RANGE,
    SLOW_TICK_MS_RANGE, SlowTickLog, SlowTickSettings,
};
pub use tick::{SendStart, SimulationStart, TickEnd, TickStart, UpdateStart};

/// The server's state at the end of its last tick: a resource of the server app, rewritten by
/// the last system of every tick (schedule [`TickEnd`]).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerMetrics {
    /// The simulation tick at the end of the last server tick (`game_sim::Tick`, lightyear's).
    pub tick: u32,
    /// The world's clock at the end of that tick, in game ticks (ADR 0052): it goes on from one
    /// run to the next.
    pub world_clock: u64,
    /// Server ticks measured since start.
    pub ticks: u64,
    /// Where the last tick's wall time went.
    pub times: TickTimes,
    /// What the last tick did.
    pub work: TickWork,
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
    pub lookup_waits: [u64; LOOKUP_WAIT_BUCKETS],
    /// Acquires integrated since start, by server updates from start to integration: 1 (no
    /// update added), 2, 3 and more.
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
    /// Ticks slower than `slow_tick_ms` since start (logged or not).
    pub slow_ticks: u64,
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
    /// Block updates (step B1-10b): blocks broken for want of a support since start, and
    /// cells waiting in the queue.
    pub blocks_broken: u64,
    pub block_updates_queued: usize,
    /// Support catch-up (ADR 0038): owed checks judged and blocks they broke since start
    /// (flat while the world idles), cells to judge, cells waiting for a chunk to load, and
    /// cells held by the modified-chunk cap.
    pub support_checks: u64,
    pub support_breaks: u64,
    pub support_candidates: usize,
    pub support_waiting: usize,
    pub support_held: usize,
    /// Fluid cells that had their turn and changes they made, since the start; cells waiting
    /// (ADR 0047), borders between chunks waiting, and those left out for want of room since the
    /// start.
    pub fluid_steps: u64,
    pub fluid_changes: u64,
    pub fluid_waiting: usize,
    pub fluid_borders_waiting: usize,
    pub fluid_borders_dropped: u64,
    /// Changes blocks were owed made since the start (ADR 0052) and times one was put off (a
    /// player in the way, no room to save it); those pending.
    pub scheduled_made: u64,
    pub scheduled_put_off: u64,
    pub scheduled_waiting: usize,
    /// Structures brought down since the start (ADR 0045), and their cells.
    pub collapses_made: u64,
    pub collapses_cells: u64,
    /// Falls made since the start (ADR 0045), the blocks they brought down and those of them
    /// that broke; falls put off for a player in the way, and for want of room to save them;
    /// blocks whose turn is to come.
    pub falls_made: u64,
    pub falls_cells: u64,
    pub falls_broken: u64,
    pub falls_put_off: u64,
    pub falls_refused: u64,
    pub falls_waiting: usize,
    /// Pushes made since the start (ADR 0057), the blocks they moved and those they broke; pushes
    /// put off for a player in the way, and for want of room to save them; blocks stopped that
    /// are not remembered; blocks that push whose turn is to come, and those stopped now.
    pub pushes_made: u64,
    pub pushes_moved: u64,
    pub pushes_broken: u64,
    pub pushes_put_off: u64,
    pub pushes_refused: u64,
    pub pushes_forgotten: u64,
    pub pushes_waiting: usize,
    pub pushes_stopped: usize,
    /// Rules blocks ran since the start (ADR 0058), and the words they told; changes put off for a
    /// player in the way or for want of room; events lost past the queue's bound, and past the
    /// longest chain; events waiting to be judged.
    pub responses_made: u64,
    pub responses_told: u64,
    pub responses_put_off: u64,
    pub responses_dropped: u64,
    pub responses_ended: u64,
    pub responses_waiting: usize,
    /// Stages blocks came to since the start as time passed (ADR 0053), and those they came to before
    /// their chunk did; how fast they go judged; changes put off for a player in the way or a part not
    /// loaded; blocks left as they are past what their chunk may hold; blocks something is kept of,
    /// and chunks with some to judge.
    pub timed_made: u64,
    pub timed_caught_up: u64,
    pub timed_checks: u64,
    pub timed_put_off: u64,
    pub timed_dormant: u64,
    pub timed_waiting: usize,
    pub timed_checking: usize,
    /// Cells taken by the blocks around them since the start (ADR 0060), and cells judged; changes put
    /// off for a player in the way; cells left as they are past what may wait; cells that wait, and
    /// chunks with some to judge.
    pub spreads_made: u64,
    pub spreads_checks: u64,
    pub spreads_put_off: u64,
    pub spreads_dropped: u64,
    pub spreads_waiting: usize,
    pub spreads_checking: usize,
    /// The biomes where the host's player is (single player's `HostLink`), by their indices in
    /// the world's settings: the client's debug overlay names them. None without a host or a
    /// generator that knows biomes.
    pub host_biomes: crate::world::BlockBiomes,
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

/// The counters read at the end of a tick, before they become a [`ServerMetrics`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    pub tick: u32,
    pub world_clock: u64,
    pub clients: usize,
    pub chunks_loaded: usize,
    pub chunks_generating: usize,
    pub chunks_generated: u64,
    pub chunks_read: u64,
    pub chunk_loads_failed: u64,
    pub chunks_quarantined: u64,
    pub lookup_waits: [u64; LOOKUP_WAIT_BUCKETS],
    pub acquire_updates: [u64; ACQUIRE_UPDATE_BUCKETS],
    pub chunks_in_flight: usize,
    pub chunks_sent: u64,
    pub bytes_sent: u64,
    pub edits_accepted: u64,
    pub edits_rejected: u64,
    pub system_failures: u64,
    pub db_pending: usize,
    pub db_full_sends: u64,
    pub visible_pairs: usize,
    pub interest_received: usize,
    pub interest_shown: u64,
    pub interest_hidden: u64,
    pub interest_queued: usize,
    pub players_online: usize,
    pub players_joining: usize,
    pub joins_refused: u64,
    pub inputs_rejected: u64,
    pub edit_requests_dropped: u64,
    pub acks_dropped: u64,
    pub throttled_links: usize,
    pub blocks_broken: u64,
    pub block_updates_queued: usize,
    pub support_checks: u64,
    pub support_breaks: u64,
    pub support_candidates: usize,
    pub support_waiting: usize,
    pub support_held: usize,
    /// Fluid cells that had their turn and changes they made, since the start; cells waiting
    /// (ADR 0047), borders between chunks waiting, and those left out for want of room since the
    /// start.
    pub fluid_steps: u64,
    pub fluid_changes: u64,
    pub fluid_waiting: usize,
    pub fluid_borders_waiting: usize,
    pub fluid_borders_dropped: u64,
    /// Changes blocks were owed made since the start (ADR 0052) and times one was put off (a
    /// player in the way, no room to save it); those pending.
    pub scheduled_made: u64,
    pub scheduled_put_off: u64,
    pub scheduled_waiting: usize,
    /// Structures brought down since the start (ADR 0045), and their cells.
    pub collapses_made: u64,
    pub collapses_cells: u64,
    /// Falls made since the start (ADR 0045), the blocks they brought down and those of them
    /// that broke; falls put off for a player in the way, and for want of room to save them;
    /// blocks whose turn is to come.
    pub falls_made: u64,
    pub falls_cells: u64,
    pub falls_broken: u64,
    pub falls_put_off: u64,
    pub falls_refused: u64,
    pub falls_waiting: usize,
    /// Pushes made since the start (ADR 0057), the blocks they moved and those they broke; pushes
    /// put off for a player in the way, and for want of room to save them; blocks stopped that
    /// are not remembered; blocks that push whose turn is to come, and those stopped now.
    pub pushes_made: u64,
    pub pushes_moved: u64,
    pub pushes_broken: u64,
    pub pushes_put_off: u64,
    pub pushes_refused: u64,
    pub pushes_forgotten: u64,
    pub pushes_waiting: usize,
    pub pushes_stopped: usize,
    /// Rules blocks ran since the start (ADR 0058), and the words they told; changes put off for a
    /// player in the way or for want of room; events lost past the queue's bound, and past the
    /// longest chain; events waiting to be judged.
    pub responses_made: u64,
    pub responses_told: u64,
    pub responses_put_off: u64,
    pub responses_dropped: u64,
    pub responses_ended: u64,
    pub responses_waiting: usize,
    /// Stages blocks came to since the start as time passed (ADR 0053), and those they came to before
    /// their chunk did; how fast they go judged; changes put off for a player in the way or a part not
    /// loaded; blocks left as they are past what their chunk may hold; blocks something is kept of,
    /// and chunks with some to judge.
    pub timed_made: u64,
    pub timed_caught_up: u64,
    pub timed_checks: u64,
    pub timed_put_off: u64,
    pub timed_dormant: u64,
    pub timed_waiting: usize,
    pub timed_checking: usize,
    /// Cells taken by the blocks around them since the start (ADR 0060), and cells judged; changes put
    /// off for a player in the way; cells left as they are past what may wait; cells that wait, and
    /// chunks with some to judge.
    pub spreads_made: u64,
    pub spreads_checks: u64,
    pub spreads_put_off: u64,
    pub spreads_dropped: u64,
    pub spreads_waiting: usize,
    pub spreads_checking: usize,
    pub far_tiles_built: u64,
    pub far_tiles_cached: usize,
    pub far_builds: usize,
    pub far_tiles_sent: u64,
    pub far_tile_bytes: u64,
}

impl ServerMetrics {
    /// The snapshot after this one: the tick measured as `times` (`slow` if over the
    /// threshold), the counters `now`, and what changed in between.
    pub(crate) fn next(&self, times: TickTimes, now: Counters, slow: bool) -> Self {
        let answered = |accepted: u64, rejected: u64| accepted.saturating_add(rejected);
        Self {
            tick: now.tick,
            world_clock: now.world_clock,
            ticks: self.ticks.saturating_add(1),
            times,
            work: TickWork {
                // The first tick has no previous tick to count from.
                fixed_steps: if self.ticks == 0 {
                    0
                } else {
                    now.tick.wrapping_sub(self.tick)
                },
                chunks_generated: now.chunks_generated.saturating_sub(self.chunks_generated),
                chunks_read: now.chunks_read.saturating_sub(self.chunks_read),
                chunks_sent: now.chunks_sent.saturating_sub(self.chunks_sent),
                bytes_sent: now.bytes_sent.saturating_sub(self.bytes_sent),
                edits: answered(now.edits_accepted, now.edits_rejected)
                    .saturating_sub(answered(self.edits_accepted, self.edits_rejected)),
            },
            clients: now.clients,
            chunks_loaded: now.chunks_loaded,
            chunks_generating: now.chunks_generating,
            chunks_generated: now.chunks_generated,
            chunks_read: now.chunks_read,
            chunk_loads_failed: now.chunk_loads_failed,
            chunks_quarantined: now.chunks_quarantined,
            lookup_waits: now.lookup_waits,
            acquire_updates: now.acquire_updates,
            chunks_in_flight: now.chunks_in_flight,
            chunks_sent: now.chunks_sent,
            bytes_sent: now.bytes_sent,
            edits_accepted: now.edits_accepted,
            edits_rejected: now.edits_rejected,
            slow_ticks: self.slow_ticks.saturating_add(u64::from(slow)),
            system_failures: now.system_failures,
            db_pending: now.db_pending,
            db_full_sends: now.db_full_sends,
            visible_pairs: now.visible_pairs,
            interest_received: now.interest_received,
            interest_shown: now.interest_shown,
            interest_hidden: now.interest_hidden,
            interest_queued: now.interest_queued,
            players_online: now.players_online,
            players_joining: now.players_joining,
            joins_refused: now.joins_refused,
            inputs_rejected: now.inputs_rejected,
            edit_requests_dropped: now.edit_requests_dropped,
            acks_dropped: now.acks_dropped,
            throttled_links: now.throttled_links,
            blocks_broken: now.blocks_broken,
            block_updates_queued: now.block_updates_queued,
            support_checks: now.support_checks,
            support_breaks: now.support_breaks,
            support_candidates: now.support_candidates,
            support_waiting: now.support_waiting,
            support_held: now.support_held,
            fluid_steps: now.fluid_steps,
            fluid_changes: now.fluid_changes,
            fluid_waiting: now.fluid_waiting,
            fluid_borders_waiting: now.fluid_borders_waiting,
            fluid_borders_dropped: now.fluid_borders_dropped,
            scheduled_made: now.scheduled_made,
            scheduled_put_off: now.scheduled_put_off,
            scheduled_waiting: now.scheduled_waiting,
            collapses_made: now.collapses_made,
            collapses_cells: now.collapses_cells,
            falls_made: now.falls_made,
            falls_cells: now.falls_cells,
            falls_broken: now.falls_broken,
            falls_put_off: now.falls_put_off,
            falls_refused: now.falls_refused,
            falls_waiting: now.falls_waiting,
            pushes_made: now.pushes_made,
            pushes_moved: now.pushes_moved,
            pushes_broken: now.pushes_broken,
            pushes_put_off: now.pushes_put_off,
            pushes_refused: now.pushes_refused,
            pushes_forgotten: now.pushes_forgotten,
            pushes_waiting: now.pushes_waiting,
            pushes_stopped: now.pushes_stopped,
            responses_made: now.responses_made,
            responses_told: now.responses_told,
            responses_put_off: now.responses_put_off,
            responses_dropped: now.responses_dropped,
            responses_ended: now.responses_ended,
            responses_waiting: now.responses_waiting,
            timed_made: now.timed_made,
            timed_caught_up: now.timed_caught_up,
            timed_checks: now.timed_checks,
            timed_put_off: now.timed_put_off,
            timed_dormant: now.timed_dormant,
            timed_waiting: now.timed_waiting,
            timed_checking: now.timed_checking,
            spreads_made: now.spreads_made,
            spreads_checks: now.spreads_checks,
            spreads_put_off: now.spreads_put_off,
            spreads_dropped: now.spreads_dropped,
            spreads_waiting: now.spreads_waiting,
            spreads_checking: now.spreads_checking,
            // Set by `end_tick` from the host's position, after this.
            host_biomes: self.host_biomes,
            far_tiles_built: now.far_tiles_built,
            far_tiles_cached: now.far_tiles_cached,
            far_builds: now.far_builds,
            far_tiles_sent: now.far_tiles_sent,
            far_tile_bytes: now.far_tile_bytes,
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
