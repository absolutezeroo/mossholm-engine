//! Deterministic simulation shared by the server (authority) and the client (prediction).
//!
//! Everything here runs in `FixedUpdate` through `SimPlugin`. Forbidden: wall clock,
//! unseeded RNG, `HashMap` iteration, transcendental float functions
//! (see `crates/game_sim/clippy.toml`).

mod edit;
mod physics;
mod world;

#[cfg(test)]
mod test_app;

pub use edit::{Applied, EDIT_COOLDOWN_TICKS, Edit, EditCooldown, EditError, try_edit};
pub use physics::collision::{MoveResult, move_aabb};
pub use physics::movement::{PlayerInput, PrevSimPos, SimPos, SimVel, player_bundle};
pub use physics::player::{
    AIR_ACCEL, AIR_MOMENTUM, COYOTE_TICKS, GRAVITY, GROUND_MOMENTUM, JUMP_BUFFER_TICKS,
    JUMP_VELOCITY, MoveState, PLAYER_HALF_WIDTH, PLAYER_HEIGHT, PlayerState, SNEAK_ACCEL,
    SPRINT_ACCEL, TERMINAL_FALL_SPEED, VERTICAL_DRAG, WALK_ACCEL, player_aabb, step_player,
};
pub use world::{Blocks, VoxelWorld};

use bevy::prelude::*;

/// Simulation rate in ticks per second (ADR 0002). Gameplay constants are expressed per tick:
/// changing this value means re-deriving all of them.
pub const TICK_HZ: u32 = 30;

/// Number of fixed steps simulated so far. Advanced in `FixedFirst`, so systems in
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

/// Fixed rate, `Tick`, an empty `VoxelWorld` and the gameplay systems.
///
/// The app must insert the [`Blocks`] resource itself (the content is data, not code): the
/// movement systems read it and fail on the first tick if it is missing.
pub struct SimPlugin;

impl Plugin for SimPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Time::<Fixed>::from_hz(f64::from(TICK_HZ)))
            .init_resource::<Tick>()
            .init_resource::<VoxelWorld>()
            .configure_sets(FixedUpdate, (SimSet::Input, SimSet::Movement).chain())
            .add_systems(FixedFirst, advance_tick)
            .add_plugins(physics::movement::plugin);
    }
}

fn advance_tick(mut tick: ResMut<'_, Tick>) {
    tick.0 = tick.0.wrapping_add(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::{sim_app, sim_app_shuffled};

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
