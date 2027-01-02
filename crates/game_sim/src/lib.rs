//! Deterministic simulation shared by the server (authority) and the client (prediction).
//!
//! Everything here runs in `FixedUpdate` through `SimPlugin`. Forbidden: wall clock,
//! unseeded RNG, `HashMap` iteration, transcendental float functions
//! (see `crates/game_sim/clippy.toml`). Long test modules live in `foo/tests.rs`.

#![warn(clippy::too_many_arguments)]

mod ambiguity;
mod appearance;
mod day;
mod edit;
mod flight;
mod gauges;
mod mining;
mod modes;
mod physics;
mod placement;
mod strike;
mod timed;
mod world;

#[cfg(test)]
mod test_app;

pub use ambiguity::{Ambiguity, ambiguities};
pub use appearance::{appearance_of, look_of, resolve_appearance};
pub use day::{
    DAY_HOURS, DayAnchor, DayMoment, DayPart, DayParts, DayPartsError, HOUR, HOURS_PER_THOUSANDTH,
    MAX_DAY_PARTS, MAX_PART_TICKS, MAX_RATE, NORMAL_RATE,
};
pub use edit::{
    Actor, Applied, CellChange, EDIT_COOLDOWN_TICKS, Edit, EditCooldown, EditError,
    MAX_PLACE_STEPS, Obstruction, PlaceBranch, PlaceObserver, PlaceStep, PlaceTrace, Poured,
    Resolution, all_stand, change_whole, edit_cells, exchanged, goes_on, obstructs_player, part_at,
    placements_in, ray_cell, resolve_break, resolve_interact, resolve_place, resolve_place_traced,
    resolve_poured, selection_in, standing_parts, stands_at, try_edit, try_edit_by,
    try_edit_traced, without_part, worked_by, writes_obstruct,
};
pub use flight::{FlightBody, FlightMet, FlightTurn, flown_into, step_flight};
pub use game_protocol::PlaceAim;
pub use gauges::{
    Doing, Drain, Flow, Gauges, GaugesHeld, Move, Pull, PulledBy, Stopped, Sway, doing, is_under,
};
pub use mining::{MiningOutcome, mining_outcome};
pub use modes::{GameModes, PlayModes, PlayerMode, abilities_in, body_in, breaks_at_once};
pub use physics::body::{
    AirMotion, Bodies, BodyId, BodyMotion, BodyState, ClimbMotion, ClingMotion, FallMotion, Feels,
    FlyMotion, GlideMotion, JumpMotion, Modes, PackBodyError, PackBodyErrors, Posture, PostureBox,
    Postures, SwimMotion, WalkMotion,
};
pub use physics::cling::{CLING_REACH, faced_side};
pub use physics::collision::{
    Collide, MoveResult, RISE, block_collides, collision_in, move_aabb, overlaps_solid,
    rising_cells, shape_meets, step_up,
};
pub use physics::derive::{BodyError, MAX_BODY_SWEEP};
pub use physics::lying::{LYING_HALF, LyingBody, step_lying};
pub use physics::movement::{
    MovingPlayer, PlayerInput, PrevSimPos, SimPos, SimVel, move_player, player_bundle,
};
pub use physics::player::{
    FLY_SPEED_FACTORS, FLY_SPEED_MAX, FLY_SPEED_MIN, MoveAbilities, MoveState, PlayerState,
    fly_speed_factor, fly_speed_level, step_player,
};
#[cfg(test)]
pub(crate) use physics::player::{
    PLAYER_HALF_WIDTH, PLAYER_HEIGHT, TERMINAL_FALL_SPEED, player_aabb,
};
pub use physics::statuses::{
    BodyChange, HandsChange, MAX_STATUS_TICKS, MAX_STATUSES, Status, Statuses, body_with, hands_of,
    status_ticks,
};
pub use physics::surface::{climbs_at, surface_at};
pub use physics::swim::{FluidContact, SwimSpeeds, fluid_at, fluid_contact};
pub use physics::touch::{Fall, landed_on, touched};
pub use physics::trig::{cos_q16, sin_q16};
pub use placement::{STEEP_PITCH, look_quarter, placement_state};
pub use strike::{Blow, Struck, blow_ticks, next_blow, pace_tick, push_away, struck};
pub use timed::{FULL_SPEED, Process, ProcessEnd, ProcessRecord, Reached, process_seed, speed_of};
pub use world::{Blocks, GaugeNames, Items, MOST_FIELDS, Recipes, Skies, VoxelWorld, within_field};

use std::time::Duration;

use bevy::app::PluginGroupBuilder;
use bevy::ecs::message::MessageUpdateSystems;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;

/// Simulation rate in ticks per second (ADR 0002). Gameplay constants are expressed per tick:
/// changing this value means re-deriving all of them.
pub const TICK_HZ: u32 = 30;

/// Length of one tick, derived from [`TICK_HZ`] (33 333 333 ns at 30 Hz). This is the
/// `Time<Fixed>` timestep set by [`SimPlugin`]; the network layer must use the same value
/// for its own tick duration.
pub const TICK_DURATION: Duration = Duration::from_nanos(1_000_000_000 / TICK_HZ as u64);

/// Number of fixed steps simulated so far. Advanced in `FixedFirst` (by [`LocalTickPlugin`],
/// or copied from the network timeline when that plugin is disabled), so systems in
/// `FixedUpdate` see the number of the step being simulated (the first step is `Tick(1)`).
///
/// Wraps after about 4.5 years at 30 Hz: compare ticks with `wrapping_sub`, not `<`.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Tick(pub u32);

/// Ordered stages of one simulation step, all in `FixedUpdate`, chained in declaration order.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SimSet {
    /// Turn the tick's inputs into simulation state.
    Input,
    /// Move entities through the voxel world.
    Movement,
}

/// Fixed rate, `Tick`, an empty `VoxelWorld`, the gameplay systems, and the local clock that
/// advances `Tick` ([`LocalTickPlugin`]).
///
/// It is a plugin group: when the network layer owns the tick (lightyear's timeline, which
/// also steps during rollbacks and can jump on resync), it adds
/// `SimPlugin.build().disable::<LocalTickPlugin>()` and writes `Tick` itself in `FixedFirst`.
/// A server, which holds several worlds (ADR 0109), disables [`OneWorldPlugin`] too and moves the
/// players through them itself.
///
/// The app must insert the [`Blocks`] resource itself (the content is data, not code): the
/// movement systems read it, and do not run while it is missing (a client before its
/// pre-game handshake).
pub struct SimPlugin;

impl PluginGroup for SimPlugin {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(SimCorePlugin)
            .add(OneWorldPlugin)
            .add(LocalTickPlugin)
    }
}

/// Everything in [`SimPlugin`] except advancing the tick and the world.
struct SimCorePlugin;

impl Plugin for SimCorePlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Time::<Fixed>::from_duration(TICK_DURATION))
            .init_resource::<Tick>()
            .configure_sets(FixedUpdate, (SimSet::Input, SimSet::Movement).chain())
            // A client has no registry until its pre-game handshake installs the server's
            // (ADR 0012): nothing moves before. A server always has it.
            .configure_sets(FixedUpdate, SimSet::Movement.run_if(resource_exists::<Blocks>))
            .add_plugins(physics::movement::plugin);
    }
}

/// The app's only world, the resource [`VoxelWorld`], and the players' moves through it.
pub struct OneWorldPlugin;

impl Plugin for OneWorldPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VoxelWorld>();
        add_world_systems(app, follow_fields, physics::movement::move_players);
    }
}

/// Adds, each at its place, the two systems that go through the loaded blocks: `follow`, which tells them which
/// have a field when [`fields_are_due`], and `moves`, which steps each player ([`move_player`]).
pub fn add_world_systems<F, M>(
    app: &mut App,
    follow: impl IntoScheduleConfigs<ScheduleSystem, F>,
    moves: impl IntoScheduleConfigs<ScheduleSystem, M>,
) {
    // Before anything of the frame asks what draws a body, and after Bevy's message swap: it
    // touches no message, but an exclusive system without an order would leave which runs
    // first to the executor.
    app.add_systems(
        First,
        follow
            .run_if(resource_exists::<Blocks>)
            .after(MessageUpdateSystems),
    );
    physics::movement::add_movement(app, moves);
}

/// Whether `world` has to be told which of its `blocks` have a field (ADR 0093, [`VoxelWorld::follow_fields`]):
/// once, and again when its blocks are others or it is another world (a client that left one).
pub fn fields_are_due(world: &VoxelWorld, blocks: &Res<'_, Blocks>) -> bool {
    blocks.is_changed() || !world.follows_fields()
}

fn follow_fields(blocks: Res<'_, Blocks>, mut world: ResMut<'_, VoxelWorld>) {
    if fields_are_due(&world, &blocks) {
        world.follow_fields(&blocks);
    }
}

/// Advances [`Tick`] by one at each fixed step. Part of [`SimPlugin`]; disable it when the
/// network layer drives the tick.
pub struct LocalTickPlugin;

impl Plugin for LocalTickPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(FixedFirst, advance_tick);
    }
}

fn advance_tick(mut tick: ResMut<'_, Tick>) {
    tick.0 = tick.0.wrapping_add(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::{sim_app, sim_app_from, sim_app_shuffled};

    #[test]
    fn tick_advances_once_per_update() {
        let mut app = sim_app();
        assert_eq!(*app.world().resource::<Tick>(), Tick(0));
        for expected in 1..=10 {
            app.update();
            assert_eq!(*app.world().resource::<Tick>(), Tick(expected));
        }
    }

    #[test]
    fn tick_wraps() {
        let mut app = sim_app();
        app.insert_resource(Tick(u32::MAX));
        app.update();
        assert_eq!(*app.world().resource::<Tick>(), Tick(0));
    }

    #[test]
    fn fixed_rate_is_tick_hz() {
        let app = sim_app();
        let step = app.world().resource::<Time<Fixed>>().timestep();
        assert_eq!(step, Time::<Fixed>::from_hz(30.0).timestep());
    }

    #[test]
    fn tick_duration_is_derived_from_tick_hz() {
        assert_eq!(TICK_DURATION, Duration::from_nanos(33_333_333));
        // Truncated to the nanosecond: TICK_HZ ticks fall short of one second by < TICK_HZ ns.
        let shortfall = Duration::from_secs(1) - TICK_DURATION * TICK_HZ;
        assert!(shortfall < Duration::from_nanos(u64::from(TICK_HZ)));
        let app = sim_app();
        assert_eq!(
            app.world().resource::<Time<Fixed>>().timestep(),
            TICK_DURATION
        );
    }

    #[derive(Resource, Default)]
    struct FixedSteps(u32);

    fn count_fixed_steps(mut steps: ResMut<'_, FixedSteps>) {
        steps.0 += 1;
    }

    #[test]
    fn tick_is_frozen_without_local_tick_plugin() {
        let mut app = sim_app_from(SimPlugin.build().disable::<LocalTickPlugin>());
        app.init_resource::<FixedSteps>()
            .add_systems(FixedUpdate, count_fixed_steps)
            // Written by the network layer in the real app.
            .insert_resource(Tick(41));
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(*app.world().resource::<Tick>(), Tick(41));
        // The rest of the simulation still runs once per update.
        assert_eq!(app.world().resource::<FixedSteps>().0, 5);
    }

    #[test]
    fn tick_advances_with_local_tick_plugin() {
        let mut app = sim_app();
        app.init_resource::<FixedSteps>()
            .add_systems(FixedUpdate, count_fixed_steps)
            .insert_resource(Tick(41));
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(*app.world().resource::<Tick>(), Tick(46));
        assert_eq!(app.world().resource::<FixedSteps>().0, 5);
    }

    /// Records which set ran, to check the chain survives schedule shuffling.
    #[derive(Resource, Default)]
    struct Trace(Vec<(u32, SimSet)>);

    fn trace_input(tick: Res<'_, Tick>, mut trace: ResMut<'_, Trace>) {
        trace.0.push((tick.0, SimSet::Input));
    }

    fn trace_movement(tick: Res<'_, Tick>, mut trace: ResMut<'_, Trace>) {
        trace.0.push((tick.0, SimSet::Movement));
    }

    /// Runs a small scenario and returns the observable state. Systems are added in reverse
    /// order on purpose: only the `SimSet` chain may decide the order.
    fn scenario(mut app: App) -> (Tick, Vec<(u32, SimSet)>, VoxelWorld) {
        app.init_resource::<Trace>()
            .add_systems(FixedUpdate, trace_movement.in_set(SimSet::Movement))
            .add_systems(FixedUpdate, trace_input.in_set(SimSet::Input));
        for _ in 0..5 {
            app.update();
        }
        let world = app.world_mut();
        let trace = world.remove_resource::<Trace>().unwrap().0;
        (
            *world.resource::<Tick>(),
            trace,
            world.resource::<VoxelWorld>().clone(),
        )
    }

    #[test]
    fn same_scenario_gives_same_state() {
        assert_eq!(scenario(sim_app()), scenario(sim_app()));
    }

    #[test]
    fn sim_sets_stay_ordered_under_schedule_shuffle() {
        let expected = scenario(sim_app());
        let ticks: Vec<_> = expected.1.iter().map(|(t, _)| *t).collect();
        assert_eq!(ticks, [1, 1, 2, 2, 3, 3, 4, 4, 5, 5]);
        assert!(expected.1.chunks(2).all(|step| step[0].1 == SimSet::Input));
        for seed in [1, 7, 42, 1234, 99_999] {
            assert_eq!(scenario(sim_app_shuffled(seed)), expected, "seed {seed}");
        }
    }
}
