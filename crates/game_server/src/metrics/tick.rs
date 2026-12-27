//! Tick measurement: five marker schedules inserted into `Main`'s order, each with one system
//! that reads the clock ([`TickStart`] before `First`, [`SimulationStart`] before
//! `RunFixedMainLoop`, [`UpdateStart`] before `Update`, [`SendStart`] before `PostUpdate`,
//! [`TickEnd`] after `Last`), then `end_tick` turns the instants and the counters into the
//! [`ServerMetrics`] resource, records the tick in the [`TickHistograms`] and logs a slow tick.
//! Marker schedules rather than systems in `First` and `Last`: an ordering inside those would
//! miss whatever runs before or after it. The replication sub-phase is the one exception: two
//! systems in `PostUpdate`, ordered around lightyear's `ReplicationSystems::Send` set.

use std::time::Instant;

use bevy::app::MainScheduleOrder;
use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel, SingleThreadedExecutor};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_profiler::{Measure, count};
use game_sim::{Tick, VoxelWorld};
use game_voxel::BlockPos;
use lightyear::prelude::ReplicationSystems;

use super::histogram::{TickHistograms, lateness};
use super::slow_tick::{SlowTickLog, SlowTickSettings, log_if_slow};
use super::{Counters, ServerMetrics, TickTimes};
use game_net::RejectedInputs;

use crate::creatures::Creatures;
use crate::edit::EditLimiter;
use crate::far::{ServerSurface, TileStream};
use crate::lying::Lying;
use crate::mechanisms::{BlockCounters, BlockUpdates, CollapseRules};
use crate::player_interest::PlayerInterest;
use crate::session::Sessions;
use crate::streaming::ChunkStream;
use crate::world::{BlockBiomes, ChunkGeneration, WorldClock, WorldDatabase};

const TRACK: &str = "server ticks";
/// A tick for the profiler, and its phases: those of [`TickTimes`].
static TICK: Measure = Measure::turn_of(TRACK, "server tick");
static RECEIVE: Measure = Measure::on_track(TRACK, "tick.receive");
static SIMULATION: Measure = Measure::on_track(TRACK, "tick.simulation");
static UPDATE: Measure = Measure::on_track(TRACK, "tick.update");
static SEND: Measure = Measure::on_track(TRACK, "tick.send");
/// Inside the one before.
static REPLICATION: Measure = Measure::on_track(TRACK, "tick.replication");

/// Runs first in every server tick, before `First`.
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TickStart;

/// Runs before `RunFixedMainLoop`: the receive phase ends, the simulation starts.
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SimulationStart;

/// Runs before `Update`: the simulation ends.
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UpdateStart;

/// Runs before `PostUpdate`: replication and send start.
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SendStart;

/// Runs last in every server tick, after `Last`: the tick is measured here
/// ([`ServerMetrics`] is up to date after `end_tick`).
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TickEnd;

/// The instants of this tick's marks. Cleared at each start, so a mark that did not run reads
/// as missing, never as the previous tick's.
#[derive(Resource, Default, Debug)]
pub(super) struct TickClock {
    start: Option<Instant>,
    previous_start: Option<Instant>,
    simulation: Option<Instant>,
    update: Option<Instant>,
    send: Option<Instant>,
    replication_start: Option<Instant>,
    replication_end: Option<Instant>,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ServerMetrics>()
        .init_resource::<SlowTickSettings>()
        .init_resource::<SlowTickLog>()
        .init_resource::<TickClock>();
    match TickHistograms::new() {
        Ok(histograms) => {
            app.insert_resource(histograms);
        }
        // Constant bounds: never in practice. The ticks are still measured, only not kept.
        Err(error) => warn!(%error, "no tick histograms: the run's percentiles are not kept"),
    }
    match app.world_mut().get_resource_mut::<MainScheduleOrder>() {
        Some(mut order) => insert_marks(&mut order),
        None => {
            warn!("no MainScheduleOrder in this app: server ticks are not measured");
            return;
        }
    }
    for mark in [
        TickStart.intern(),
        SimulationStart.intern(),
        UpdateStart.intern(),
        SendStart.intern(),
        TickEnd.intern(),
    ] {
        // One or two systems each: a thread pool round trip would cost more than they do.
        app.edit_schedule(mark, |schedule| {
            schedule.set_executor(SingleThreadedExecutor::new());
        });
    }
    app.add_systems(TickStart, start_tick)
        .add_systems(SimulationStart, mark(|clock| &mut clock.simulation))
        .add_systems(UpdateStart, mark(|clock| &mut clock.update))
        .add_systems(SendStart, mark(|clock| &mut clock.send))
        .init_resource::<HostBiomes>()
        .add_systems(TickEnd, (track_host_biomes, end_tick).chain())
        // Lightyear puts Replicon's `ServerSystems::Send` (change collection, message writing)
        // in this set, and nothing else on a server (lightyear_replication 0.31.0, send.rs).
        .add_systems(
            PostUpdate,
            (
                mark(|clock| &mut clock.replication_start).before(ReplicationSystems::Send),
                mark(|clock| &mut clock.replication_end).after(ReplicationSystems::Send),
            ),
        );
}

/// The system of a phase mark: reads the clock into the [`TickClock`] field `field` picks.
fn mark(field: fn(&mut TickClock) -> &mut Option<Instant>) -> impl FnMut(ResMut<'_, TickClock>) {
    move |mut clock: ResMut<'_, TickClock>| *field(&mut clock) = Some(Instant::now())
}

/// [`TickStart`] first and [`TickEnd`] last, the phase marks right before the schedules that
/// start their phase. A schedule missing from the order (never in a Bevy 0.20 app) leaves its
/// phase unmeasured instead of panicking (`MainScheduleOrder::insert_before` panics).
pub(crate) fn insert_marks(order: &mut MainScheduleOrder) {
    order.labels.insert(0, TickStart.intern());
    let marks: [(InternedScheduleLabel, InternedScheduleLabel); 3] = [
        (RunFixedMainLoop.intern(), SimulationStart.intern()),
        (Update.intern(), UpdateStart.intern()),
        (PostUpdate.intern(), SendStart.intern()),
    ];
    for (before, mark) in marks {
        match order.labels.iter().position(|label| *label == before) {
            Some(index) => order.labels.insert(index, mark),
            None => warn!(
                ?before,
                "schedule missing from Main: its tick phase is not measured"
            ),
        }
    }
    order.labels.push(TickEnd.intern());
}

fn start_tick(mut clock: ResMut<'_, TickClock>) {
    let previous_start = clock.start;
    *clock = TickClock {
        start: Some(Instant::now()),
        previous_start,
        ..TickClock::default()
    };
}

/// The biomes where the host's player is ([`ServerMetrics::host_biomes`]), and the block they
/// were read at.
#[derive(Resource, Default)]
pub(super) struct HostBiomes {
    at: Option<BlockPos>,
    pub(super) found: BlockBiomes,
}

/// Reads the biomes where the host's player is, if this server has a host (single player) and a
/// generator that knows biomes: one lookup of the host's link, and one column sampled when the
/// player changes block.
pub(super) fn track_host_biomes(
    hosts: Query<'_, '_, Entity, With<crate::HostLink>>,
    players: Query<'_, '_, (&game_sim::SimPos, &lightyear::prelude::ControlledBy)>,
    generator: Option<Res<'_, crate::world::ChunkGenerator>>,
    mut biomes: ResMut<'_, HostBiomes>,
) {
    let feet = hosts.iter().next().and_then(|host| {
        let (pos, _) = players.iter().find(|(_, owner)| owner.owner == host)?;
        Some(pos.0.block())
    });
    if biomes.at == feet {
        return;
    }
    // Nothing is remembered before the generator is there.
    let Some(generator) = generator else {
        return;
    };
    let found = feet
        .map(|feet| generator.biomes_at(feet))
        .unwrap_or_default();
    *biomes = HostBiomes { at: feet, found };
}

/// What the world counts. Each is optional so that the measurement works in any app (tests); in the
/// server they always exist.
#[derive(SystemParam)]
pub(super) struct WorldCounts<'w> {
    tick: Option<Res<'w, Tick>>,
    clock: Option<Res<'w, WorldClock>>,
    voxels: Option<Res<'w, VoxelWorld>>,
    generation: Option<Res<'w, ChunkGeneration>>,
    updates: Option<Res<'w, BlockUpdates>>,
    collapses: Option<Res<'w, CollapseRules>>,
    lying: Option<Res<'w, Lying>>,
    creatures: Option<Res<'w, Creatures>>,
    surface: Option<Res<'w, ServerSurface>>,
    database: Option<Res<'w, WorldDatabase>>,
}

impl WorldCounts<'_> {
    fn add_to(&self, counters: &mut Counters) {
        counters.tick = self.tick.as_ref().map_or(0, |tick| tick.0);
        counters.world_clock = self.clock.as_ref().map_or(0, |clock| clock.ticks());
        counters.chunks_loaded = self.voxels.as_ref().map_or(0, |voxels| voxels.len());
        if let Some(generation) = &self.generation {
            counters.chunks_generating = generation.in_progress_len();
            counters.chunks_generated = generation.generated;
            counters.chunks_read = generation.loaded;
            counters.chunk_loads_failed = generation.load_retries;
            counters.chunks_quarantined = generation.quarantined;
            counters.lookup_waits = generation.lookup_waits;
            counters.acquire_updates = generation.acquire_updates;
        }
        if let Some(updates) = &self.updates {
            counters.blocks = BlockCounters::of(updates);
        }
        if let Some(collapses) = &self.collapses {
            counters.collapses_made = collapses.made;
            counters.collapses_cells = collapses.cells;
        }
        if let Some(lying) = &self.lying {
            (counters.lying, counters.lying_moving) = lying.counts();
        }
        if let Some(creatures) = &self.creatures {
            (counters.creatures, counters.creatures_moving) = creatures.counts();
        }
        if let Some(surface) = &self.surface {
            counters.far_tiles_built = surface.built;
            counters.far_tiles_cached = surface.cached_len();
            counters.far_builds = surface.builds_len();
        }
        if let Some(database) = &self.database {
            counters.db_pending = database.0.pending();
            counters.db_full_sends = database.0.full_sends();
        }
    }
}

/// What the links and their players count: one of each component per connected link, at most
/// `max_players`.
#[derive(SystemParam)]
pub(super) struct LinkCounts<'w, 's> {
    streams: Query<'w, 's, &'static ChunkStream>,
    tiles: Query<'w, 's, &'static TileStream>,
    limiters: Query<'w, 's, &'static EditLimiter>,
    rejected_inputs: Query<'w, 's, &'static RejectedInputs>,
    /// Optional as in [`WorldCounts`].
    sessions: Option<Res<'w, Sessions>>,
    interest: Option<Res<'w, PlayerInterest>>,
}

impl LinkCounts<'_, '_> {
    fn add_to(&self, counters: &mut Counters) {
        for stream in &self.streams {
            counters.clients += 1;
            counters.chunks_in_flight += stream.chunks().in_flight_len();
            counters.chunks_sent = counters.chunks_sent.saturating_add(u64::from(stream.sent));
            counters.bytes_sent = counters.bytes_sent.saturating_add(stream.sent_bytes);
            counters.acks_dropped = counters
                .acks_dropped
                .saturating_add(u64::from(stream.dropped_acks));
            counters.throttled_links += usize::from(stream.throttled());
        }
        for tiles in &self.tiles {
            counters.far_tiles_sent = counters
                .far_tiles_sent
                .saturating_add(u64::from(tiles.sent));
            counters.far_tile_bytes = counters.far_tile_bytes.saturating_add(tiles.sent_bytes);
        }
        for limiter in &self.limiters {
            counters.edits_accepted = counters
                .edits_accepted
                .saturating_add(u64::from(limiter.accepted));
            counters.edits_rejected = counters
                .edits_rejected
                .saturating_add(u64::from(limiter.rejected));
            counters.edit_requests_dropped = counters
                .edit_requests_dropped
                .saturating_add(u64::from(limiter.dropped));
        }
        for rejected in &self.rejected_inputs {
            counters.inputs_rejected = counters
                .inputs_rejected
                .saturating_add(u64::from(rejected.0));
        }
        if let Some(sessions) = &self.sessions {
            counters.players_online = sessions.online();
            counters.players_joining = sessions.joining();
            counters.joins_refused = sessions.refused();
        }
        if let Some(interest) = &self.interest {
            counters.visible_pairs = interest.visible_pairs();
            counters.interest_received = interest.received();
            counters.interest_shown = interest.shown;
            counters.interest_hidden = interest.hidden;
            counters.interest_queued = interest.queued();
        }
    }
}

impl TickClock {
    /// Tells the profiler of the tick that ends at `now`.
    fn tell(&self, now: Instant) {
        let ended = game_profiler::now();
        let on_its_clock = |at: Instant| {
            let ago = now.saturating_duration_since(at).as_nanos();
            ended.saturating_sub(u64::try_from(ago).unwrap_or(u64::MAX))
        };
        for (measure, from, to) in [
            (&TICK, self.start, Some(now)),
            (&RECEIVE, self.start, self.simulation),
            (&SIMULATION, self.simulation, self.update),
            (&UPDATE, self.update, self.send),
            (&SEND, self.send, Some(now)),
            (&REPLICATION, self.replication_start, self.replication_end),
        ] {
            if let (Some(from), Some(to)) = (from, to) {
                measure.record(on_its_clock(from), on_its_clock(to));
            }
        }
    }
}

/// Measures the tick that ends, reads the counters, updates [`ServerMetrics`] and logs the
/// tick if it is slow.
pub(super) fn end_tick(
    clock: Res<'_, TickClock>,
    mut metrics: ResMut<'_, ServerMetrics>,
    histograms: Option<ResMut<'_, TickHistograms>>,
    settings: Res<'_, SlowTickSettings>,
    mut log: ResMut<'_, SlowTickLog>,
    host_biomes: Res<'_, HostBiomes>,
    world: WorldCounts<'_>,
    links: LinkCounts<'_, '_>,
) {
    let now = Instant::now();
    let Some(start) = clock.start else {
        return;
    };
    let span = |from: Option<Instant>, to: Option<Instant>| match (from, to) {
        (Some(from), Some(to)) => to.saturating_duration_since(from),
        _ => std::time::Duration::ZERO,
    };
    clock.tell(now);
    let period = span(clock.previous_start, Some(start));
    let times = TickTimes {
        total: now.saturating_duration_since(start),
        period,
        lateness: lateness(period),
        receive: span(Some(start), clock.simulation),
        simulation: span(clock.simulation, clock.update),
        update: span(clock.update, clock.send),
        send: span(clock.send, Some(now)),
        replication: span(clock.replication_start, clock.replication_end),
    };
    if let Some(mut histograms) = histograms {
        histograms.record(&times);
    }
    let mut counters = Counters {
        system_failures: crate::failures::total(),
        ..Counters::default()
    };
    world.add_to(&mut counters);
    links.add_to(&mut counters);
    count(
        "server: chunks being made",
        counters.chunks_generating as f64,
    );
    count(
        "server: chunks not acknowledged",
        counters.chunks_in_flight as f64,
    );
    count("server: far tiles being built", counters.far_builds as f64);
    count("server: database requests", counters.db_pending as f64);
    let slow = times.total > settings.threshold;
    *metrics = metrics.next(times, counters, slow);
    metrics.host_biomes = host_biomes.found;
    log_if_slow(&metrics, &settings, &mut log, now);
}
