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
use bevy::prelude::*;
use game_sim::{Tick, VoxelWorld};
use game_voxel::BlockPos;
use lightyear::prelude::ReplicationSystems;

use super::histogram::{TickHistograms, lateness};
use super::slow_tick::{SlowTickLog, SlowTickSettings, log_if_slow};
use super::{Counters, ServerMetrics, TickTimes};
use game_net::RejectedInputs;

use crate::edit::EditLimiter;
use crate::player_interest::PlayerInterest;
use crate::session::Sessions;
use crate::streaming::ChunkStream;
use crate::world::{BlockBiomes, ChunkGeneration, WorldClock, WorldDatabase};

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

/// Measures the tick that ends, reads the counters, updates [`ServerMetrics`] and logs the
/// tick if it is slow. The world resources are optional so that the measurement works in any
/// app (tests); in the server they always exist.
pub(super) fn end_tick(
    clock: Res<'_, TickClock>,
    mut metrics: ResMut<'_, ServerMetrics>,
    histograms: Option<ResMut<'_, TickHistograms>>,
    settings: Res<'_, SlowTickSettings>,
    mut log: ResMut<'_, SlowTickLog>,
    // Grouped: a system function takes at most 16 parameters.
    (tick, world_clock): (Option<Res<'_, Tick>>, Option<Res<'_, WorldClock>>),
    world: Option<Res<'_, VoxelWorld>>,
    generation: Option<Res<'_, ChunkGeneration>>,
    streams: Query<'_, '_, &ChunkStream>,
    limiters: Query<'_, '_, &EditLimiter>,
    rejected_inputs: Query<'_, '_, &RejectedInputs>,
    database: Option<Res<'_, WorldDatabase>>,
    sessions: Option<Res<'_, Sessions>>,
    interest: Option<Res<'_, PlayerInterest>>,
    // Grouped as above.
    (updates, collapses, host_biomes): (
        Option<Res<'_, crate::edit::BlockUpdates>>,
        Option<Res<'_, crate::edit::CollapseRules>>,
        Res<'_, HostBiomes>,
    ),
    far: (
        Option<Res<'_, crate::far::ServerSurface>>,
        Query<'_, '_, &crate::far::TileStream>,
    ),
) {
    let now = Instant::now();
    let Some(start) = clock.start else {
        return;
    };
    let span = |from: Option<Instant>, to: Option<Instant>| match (from, to) {
        (Some(from), Some(to)) => to.saturating_duration_since(from),
        _ => std::time::Duration::ZERO,
    };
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
        tick: tick.map_or(0, |tick| tick.0),
        world_clock: world_clock.map_or(0, |clock| clock.ticks()),
        chunks_loaded: world.map_or(0, |world| world.len()),
        system_failures: crate::failures::total(),
        chunks_generating: generation
            .as_ref()
            .map_or(0, |generation| generation.in_progress_len()),
        ..Counters::default()
    };
    if let Some(generation) = generation {
        counters.chunks_generated = generation.generated;
        counters.chunks_read = generation.loaded;
        counters.chunk_loads_failed = generation.load_retries;
        counters.chunks_quarantined = generation.quarantined;
        counters.lookup_waits = generation.lookup_waits;
        counters.acquire_updates = generation.acquire_updates;
    }
    // One of each per connected link: at most `max_players`.
    for stream in &streams {
        counters.clients += 1;
        counters.chunks_in_flight += stream.chunks().in_flight_len();
        counters.chunks_sent = counters.chunks_sent.saturating_add(u64::from(stream.sent));
        counters.bytes_sent = counters.bytes_sent.saturating_add(stream.sent_bytes);
        counters.acks_dropped = counters
            .acks_dropped
            .saturating_add(u64::from(stream.dropped_acks));
        counters.throttled_links += usize::from(stream.throttled());
    }
    for limiter in &limiters {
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
    for rejected in &rejected_inputs {
        counters.inputs_rejected = counters
            .inputs_rejected
            .saturating_add(u64::from(rejected.0));
    }
    if let Some(database) = database {
        counters.db_pending = database.0.pending();
        counters.db_full_sends = database.0.full_sends();
    }
    if let Some(sessions) = sessions {
        counters.players_online = sessions.online();
        counters.players_joining = sessions.joining();
        counters.joins_refused = sessions.refused();
    }
    if let Some(updates) = updates {
        counters.blocks_broken = updates.broken;
        counters.block_updates_queued = updates.len();
        counters.support_checks = updates.catch_up.checks;
        counters.support_breaks = updates.catch_up.breaks;
        counters.support_candidates = updates.catch_up.candidates();
        counters.support_waiting = updates.catch_up.waiting();
        counters.support_held = updates.catch_up.held();
        counters.fluid_steps = updates.flow.steps;
        counters.fluid_changes = updates.flow.changed;
        counters.fluid_waiting = updates.flow.schedule.len();
        counters.fluid_borders_waiting = updates.flow.schedule.borders();
        counters.fluid_borders_dropped = updates.flow.schedule.borders_dropped;
        counters.scheduled_made = updates.scheduled.made;
        counters.scheduled_put_off = updates.scheduled.put_off;
        counters.scheduled_waiting = updates.scheduled.len();
        counters.falls_made = updates.falls.made;
        counters.falls_cells = updates.falls.cells;
        counters.falls_broken = updates.falls.broken;
        counters.falls_put_off = updates.falls.put_off;
        counters.falls_refused = updates.falls.refused;
        counters.falls_waiting = updates.falls.turns.len();
        counters.pushes_made = updates.pushes.made;
        counters.pushes_moved = updates.pushes.moved;
        counters.pushes_broken = updates.pushes.broken;
        counters.pushes_put_off = updates.pushes.put_off;
        counters.pushes_refused = updates.pushes.refused;
        counters.pushes_forgotten = updates.pushes.forgotten;
        counters.pushes_waiting = updates.pushes.turns.len();
        counters.pushes_stopped = updates.pushes.blocked();
        counters.responses_made = updates.responses.made;
        counters.responses_told = updates.responses.told;
        counters.responses_put_off = updates.responses.put_off;
        counters.responses_dropped = updates.responses.dropped;
        counters.responses_ended = updates.responses.ended;
        counters.responses_waiting = updates.responses.len();
        counters.timed_made = updates.timed.made;
        counters.timed_caught_up = updates.timed.caught_up;
        counters.timed_checks = updates.timed.checks;
        counters.timed_put_off = updates.timed.put_off;
        counters.timed_dormant = updates.timed.dormant;
        counters.timed_waiting = updates.timed.len();
        counters.timed_checking = updates.timed.checking();
        counters.spreads_made = updates.spreads.made;
        counters.spreads_checks = updates.spreads.checks;
        counters.spreads_put_off = updates.spreads.put_off;
        counters.spreads_dropped = updates.spreads.dropped;
        counters.spreads_waiting = updates.spreads.len();
        counters.spreads_checking = updates.spreads.checking();
    }
    if let Some(collapses) = collapses {
        counters.collapses_made = collapses.made;
        counters.collapses_cells = collapses.cells;
    }
    let (surface, tile_streams) = far;
    if let Some(surface) = surface {
        counters.far_tiles_built = surface.built;
        counters.far_tiles_cached = surface.cached_len();
        counters.far_builds = surface.builds_len();
    }
    // One per connected link: at most `max_players`.
    for tiles in &tile_streams {
        counters.far_tiles_sent = counters
            .far_tiles_sent
            .saturating_add(u64::from(tiles.sent));
        counters.far_tile_bytes = counters.far_tile_bytes.saturating_add(tiles.sent_bytes);
    }
    if let Some(interest) = interest {
        counters.visible_pairs = interest.visible_pairs();
        counters.interest_received = interest.received();
        counters.interest_shown = interest.shown;
        counters.interest_hidden = interest.hidden;
        counters.interest_queued = interest.queued();
    }
    let slow = times.total > settings.threshold;
    *metrics = metrics.next(times, counters, slow);
    metrics.host_biomes = host_biomes.found;
    log_if_slow(&metrics, &settings, &mut log, now);
}
