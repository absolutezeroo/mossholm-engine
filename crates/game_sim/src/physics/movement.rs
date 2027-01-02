//! ECS wiring of the player controller: components and the `SimSet::Movement` systems.
//!
//! The simulation never touches `Transform`: it writes [`SimPos`]. The client renders by
//! interpolating between [`PrevSimPos`] and [`SimPos`] with the fixed-step overstep fraction.

use bevy::ecs::query::QueryItem;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use game_protocol::MoveInput;
use game_voxel::SubBlockPos;
use serde::{Deserialize, Serialize};

use crate::physics::body::{Bodies, BodyState, Posture};
use crate::physics::collision::overlaps_solid;
use crate::physics::player::{MoveAbilities, MoveState, PlayerState, step_player};
use crate::physics::statuses::{BodyChange, Statuses};
use crate::{Blocks, Tick, VoxelWorld};

/// Simulated feet position (center of the bottom face of the box), in 1/4096 of a block.
/// Replicated and predicted: a mismatch is detected by exact `PartialEq`.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct SimPos(pub SubBlockPos);

/// [`SimPos`] at the start of the current tick, for render interpolation. On a teleport or a
/// respawn, set it equal to `SimPos`, or the model crosses the map in one frame.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct PrevSimPos(pub SubBlockPos);

/// Simulated velocity, in 1/4096 of a block per tick. Replicated and predicted.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct SimVel(pub SubBlockPos);

/// Movement input applied at the next tick. Written before `FixedUpdate` (client: sampled
/// input; server: the input received for this tick); kept as-is when nothing new arrives.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct PlayerInput(pub MoveInput);

/// Components of a simulated player standing at `feet`, at rest, with no ability (no flight:
/// the server grants [`MoveAbilities`] by replacing the component, ADR 0026). Without a
/// [`BodyState`], which the server adds (`Bodies::players`), it moves as the players' body.
pub fn player_bundle(feet: SubBlockPos) -> impl Bundle {
    (
        SimPos(feet),
        PrevSimPos(feet),
        SimVel::default(),
        MoveState::default(),
        MoveAbilities::default(),
        PlayerInput::default(),
    )
}

/// The bodies, and the players' places before they move. What moves them is added with [`add_movement`].
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Bodies>()
        .add_systems(FixedUpdate, save_prev_pos.in_set(crate::SimSet::Movement));
}

/// Moves the players through the app's only world.
pub(crate) fn one_world_plugin(app: &mut App) {
    add_movement(app, move_players);
}

/// Adds `system`, which moves the players ([`move_player`]), at its place in `SimSet::Movement`.
pub fn add_movement<M>(app: &mut App, system: impl IntoScheduleConfigs<ScheduleSystem, M>) {
    app.add_systems(
        FixedUpdate,
        system.in_set(crate::SimSet::Movement).after(save_prev_pos),
    );
}

fn save_prev_pos(mut players: Query<'_, '_, (&SimPos, &mut PrevSimPos)>) {
    for (pos, mut prev) in &mut players {
        prev.0 = pos.0;
    }
}

/// The simulated components of one player, as [`move_player`] reads them. A missing
/// [`MoveAbilities`] means none, a missing [`BodyState`] the players' body, standing, missing
/// [`Statuses`] none.
pub type MovingPlayer = (
    &'static PlayerInput,
    Option<&'static Statuses>,
    Option<&'static MoveAbilities>,
    Option<&'static mut BodyState>,
    &'static mut SimPos,
    &'static mut SimVel,
    &'static mut MoveState,
);

/// Players do not interact with each other yet, so the (unspecified) query order does not
/// matter. Sort by a stable id here once they do (pushing, placing blocks on each other).
fn move_players(
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    bodies: Res<'_, Bodies>,
    tick: Res<'_, Tick>,
    mut players: Query<'_, '_, MovingPlayer>,
) {
    for player in &mut players {
        move_player(player, (&world, &blocks, &bodies), *tick);
    }
}

/// One step of a player through the blocks of the world it is in.
pub fn move_player(
    (input, statuses, abilities, body, mut pos, mut vel, mut movement): QueryItem<
        '_,
        '_,
        MovingPlayer,
    >,
    (world, blocks, bodies): (&VoxelWorld, &Blocks, &Bodies),
    tick: Tick,
) {
    let named = body.as_deref().copied();
    let mut state = PlayerState {
        pos: pos.0,
        vel: vel.0,
        movement: *movement,
        abilities: abilities.copied().unwrap_or_default(),
        posture: named.map_or_else(Posture::default, |named| named.posture),
    };
    let own = bodies.motion(named.as_ref());
    let mut change = statuses.map_or_else(BodyChange::default, |statuses| statuses.body(tick));
    // No status leaves a body in the blocks it goes through (ADR 0031): there it flies as its own
    // does, until it is out of them.
    if change.changes_flight()
        && state.movement.noclipping()
        && overlaps_solid(world, blocks, own.held(state.posture).aabb(state.pos))
    {
        change = change.without_flight();
    }
    // Worked out only for one that something changes.
    let changed = (change != BodyChange::default()).then(|| change.on(own));
    step_player(
        &mut state,
        changed.as_ref().unwrap_or(own),
        input.0,
        world,
        blocks,
    );
    // `set_if_neq`: a frozen or resting player does not trigger change detection.
    pos.set_if_neq(SimPos(state.pos));
    vel.set_if_neq(SimVel(state.vel));
    movement.set_if_neq(state.movement);
    if let (Some(mut body), Some(named)) = (body, named) {
        body.set_if_neq(BodyState {
            posture: state.posture,
            ..named
        });
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::SUB_BLOCK_UNITS;

    use super::*;
    use crate::physics::body::BodyMotion;
    use crate::physics::player::tests::{floor_world, input, input_at, scripted_input};
    use crate::test_app::{sim_app, sim_app_shuffled, test_registry};

    const U: i32 = SUB_BLOCK_UNITS;

    /// Spawns one player at `feet`, runs `ticks` ticks feeding `script`, and returns the
    /// `(SimPos, SimVel, MoveState)` after every tick.
    fn run_ecs(
        mut app: App,
        feet: SubBlockPos,
        ticks: u32,
        script: impl Fn(u32) -> MoveInput,
    ) -> Vec<PlayerState> {
        app.insert_resource(floor_world());
        let player = app.world_mut().spawn(player_bundle(feet)).id();
        let mut states = Vec::new();
        for tick in 0..ticks {
            app.world_mut()
                .entity_mut(player)
                .insert(PlayerInput(script(tick)));
            let before = *app.world().get::<SimPos>(player).unwrap();
            app.update();
            let world = app.world();
            assert_eq!(world.get::<PrevSimPos>(player).unwrap().0, before.0);
            states.push(PlayerState {
                pos: world.get::<SimPos>(player).unwrap().0,
                vel: world.get::<SimVel>(player).unwrap().0,
                movement: *world.get::<MoveState>(player).unwrap(),
                abilities: *world.get::<MoveAbilities>(player).unwrap(),
                posture: Posture::Standing,
            });
        }
        states
    }

    /// The same script through the pure function.
    fn run_pure(
        feet: SubBlockPos,
        ticks: u32,
        script: impl Fn(u32) -> MoveInput,
    ) -> Vec<PlayerState> {
        let world = floor_world();
        let mut state = PlayerState {
            pos: feet,
            ..PlayerState::default()
        };
        (0..ticks)
            .map(|tick| {
                step_player(
                    &mut state,
                    &BodyMotion::DEFAULT,
                    script(tick),
                    &world,
                    test_registry(),
                );
                state
            })
            .collect()
    }

    #[test]
    fn ecs_matches_step_player() {
        let feet = SubBlockPos::new(U / 2, 2 * U, U / 2); // starts in the air, falls first
        let ecs = run_ecs(sim_app(), feet, 300, scripted_input);
        assert_eq!(ecs, run_pure(feet, 300, scripted_input));
        assert!(ecs.iter().any(|s| s.movement.on_ground));
    }

    #[test]
    fn ecs_is_stable_under_schedule_shuffle() {
        let feet = SubBlockPos::new(0, 0, 0);
        let expected = run_ecs(sim_app(), feet, 120, scripted_input);
        for seed in [1, 7, 42, 1234, 99_999] {
            assert_eq!(
                run_ecs(sim_app_shuffled(seed), feet, 120, scripted_input),
                expected,
                "seed {seed}"
            );
        }
    }

    #[test]
    fn ecs_runs_are_deterministic() {
        let feet = SubBlockPos::new(-U, 0, 3 * U);
        let script = |tick: u32| scripted_input(tick.wrapping_mul(7));
        assert_eq!(
            run_ecs(sim_app(), feet, 300, script),
            run_ecs(sim_app(), feet, 300, script)
        );
    }

    /// `move_players` reads the [`MoveAbilities`] component: the same FLY + JUMP input flies
    /// with it and only jumps without it (the bundle's default).
    #[test]
    fn move_players_reads_the_fly_ability() {
        let fly_up = input(0, MoveInput::FLY | MoveInput::JUMP);
        let run = |fly: bool| {
            let mut app = sim_app();
            app.insert_resource(floor_world());
            let player = app
                .world_mut()
                .spawn(player_bundle(SubBlockPos::new(0, 0, 0)))
                .insert((
                    PlayerInput(fly_up),
                    MoveAbilities {
                        fly,
                        ..MoveAbilities::default()
                    },
                ))
                .id();
            for _ in 0..60 {
                app.update();
            }
            let world = app.world();
            (
                world.get::<SimPos>(player).unwrap().0,
                *world.get::<MoveState>(player).unwrap(),
            )
        };
        let (walk_pos, walk_state) = run(false);
        assert_eq!(walk_pos.y, 0, "jumped once and landed");
        assert!(!walk_state.flying());
        let (fly_pos, fly_state) = run(true);
        assert!(fly_pos.y > 5 * U, "flew up: {fly_pos:?}");
        assert!(fly_state.flying());
        // The ECS run is the pure function's.
        let mut state = PlayerState {
            abilities: MoveAbilities {
                fly: true,
                ..MoveAbilities::default()
            },
            ..PlayerState::default()
        };
        let world = floor_world();
        for _ in 0..60 {
            step_player(
                &mut state,
                &BodyMotion::DEFAULT,
                fly_up,
                &world,
                test_registry(),
            );
        }
        assert_eq!((state.pos, state.movement), (fly_pos, fly_state));
    }

    /// `move_players` moves each player by the body its [`BodyState`] names: another one goes
    /// another way, the pure function's.
    #[test]
    fn move_players_reads_the_players_body() {
        let mut body = BodyMotion::DEFAULT;
        body.walk.accel *= 2;
        body.jump.velocity /= 2;
        let feet = SubBlockPos::new(0, 0, 0);
        let mut app = sim_app();
        app.insert_resource(Bodies::with_players(body));
        let ecs = run_ecs(app, feet, 60, scripted_input);
        assert_ne!(ecs, run_pure(feet, 60, scripted_input));
        let world = floor_world();
        let mut state = PlayerState::default();
        for (tick, expected) in (0..).zip(ecs) {
            step_player(
                &mut state,
                &body,
                scripted_input(tick),
                &world,
                test_registry(),
            );
            assert_eq!(state, expected, "tick {tick}");
        }
    }

    /// Two players of different bodies in one world: each moves by its own.
    #[test]
    fn each_player_moves_by_its_own_body() {
        let mut fast = BodyMotion::DEFAULT;
        fast.walk.accel *= 2;
        let mut app = sim_app();
        app.insert_resource(floor_world())
            .insert_resource(Bodies::with_players(fast));
        let walk = PlayerInput(input(0, MoveInput::FORWARD));
        let feet = SubBlockPos::new(0, 0, 0);
        let states = [BodyState::default(), Bodies::with_players(fast).players()];
        let players = states.map(|state| {
            let mut player = app.world_mut().spawn(player_bundle(feet));
            player.insert((walk, state)).id()
        });
        for _ in 0..30 {
            app.update();
        }
        let speed = players.map(|player| -app.world().get::<SimVel>(player).unwrap().0.z);
        assert_eq!(speed[0], 588);
        assert!(speed[1] > 1100, "{speed:?}");
    }

    /// `move_players` reads the granted maximum fly speed from [`MoveAbilities`]: the same
    /// input requesting the fastest level flies faster with a higher grant.
    #[test]
    fn move_players_reads_the_granted_fly_speed() {
        let fly_up = input_at(0, MoveInput::FLY | MoveInput::JUMP, crate::FLY_SPEED_MAX);
        let run = |max_fly_speed: i8| {
            let mut app = sim_app();
            app.insert_resource(floor_world());
            let player = app
                .world_mut()
                .spawn(player_bundle(SubBlockPos::new(0, 0, 0)))
                .insert((
                    PlayerInput(fly_up),
                    MoveAbilities {
                        fly: true,
                        max_fly_speed,
                        noclip: false,
                        inert: false,
                        aloft: false,
                    },
                ))
                .id();
            for _ in 0..5 {
                app.update();
            }
            app.world().get::<SimVel>(player).unwrap().0.y
        };
        let (base, granted) = (run(0), run(2));
        assert!(base > 0 && granted > base, "{base} then {granted}");
        // The ECS run is the pure function's.
        let mut state = PlayerState {
            abilities: MoveAbilities {
                fly: true,
                max_fly_speed: 2,
                noclip: false,
                inert: false,
                aloft: false,
            },
            ..PlayerState::default()
        };
        let world = floor_world();
        for _ in 0..5 {
            step_player(
                &mut state,
                &BodyMotion::DEFAULT,
                fly_up,
                &world,
                test_registry(),
            );
        }
        assert_eq!(state.vel.y, granted);
    }

    #[test]
    fn walking_forward_moves_along_minus_z() {
        let states = run_ecs(sim_app(), SubBlockPos::new(0, 0, 0), 30, |_| {
            input(0, MoveInput::FORWARD)
        });
        let last = states.last().unwrap();
        assert_eq!(last.pos.x, 0);
        assert_eq!(last.pos.y, 0);
        assert!(
            last.pos.z < -3 * U,
            "≈ 4.3 blocks in one second: {}",
            last.pos.z
        );
    }
}
