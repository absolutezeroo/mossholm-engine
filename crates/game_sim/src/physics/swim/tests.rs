//! Swimming: the authored speeds are what a body reaches, a ledge can be climbed, a current
//! carries, an unknown fluid freezes. The fluids are the shipped pack's.

use std::sync::LazyLock;

use game_protocol::MoveInput;
use game_voxel::{ChunkPos, ChunkStorage};
use proptest::prelude::*;

use super::*;
use crate::physics::player::{MoveAbilities, player_aabb, step_player};

const U: i32 = SUB_BLOCK_UNITS;

static REGISTRY: LazyLock<BlockRegistry> =
    LazyLock::new(game_content::test_support::shipped_registry);

fn id(name: &str) -> BlockId {
    let name = format!("mossholm_survival:{name}");
    REGISTRY
        .resolve_name(&name)
        .and_then(|full| REGISTRY.id_of(&full))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// `name`'s state of `level`.
fn flowing(name: &str, level: u8) -> BlockId {
    let source = id(name);
    (0..16)
        .map(|offset| BlockId(source.0 + offset))
        .find(|&id| {
            REGISTRY
                .fluid(id)
                .is_some_and(|state| state.level == level && !state.falling)
        })
        .unwrap_or_else(|| panic!("no level {level}"))
}

/// Chunks `-1..=0` on each axis, a floor whose top is y = `floor`, and cells of the source of
/// `fluid` from it up to y = -1: a surface 1/8 block under y = 0.
fn pool(fluid: &str, floor: i32) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    let (stone, source) = (id("stone"), id(fluid));
    for chunk in (-1..=0)
        .flat_map(|y| (-1..=0).flat_map(move |z| (-1..=0).map(move |x| ChunkPos::new(x, y, z))))
    {
        world.insert_chunk(chunk, ChunkStorage::default());
    }
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, floor - 1, z), stone);
            for y in floor..0 {
                world.set_fluid(BlockPos::new(x, y, z), source);
            }
        }
    }
    world
}

fn at(x: i32, y: i32, z: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(x, y, z),
        ..PlayerState::default()
    }
}

fn step(world: &VoxelWorld, state: &mut PlayerState, buttons: u8) {
    let input = MoveInput {
        buttons,
        ..MoveInput::default()
    };
    step_player(state, &BodyMotion::DEFAULT, input, world, &REGISTRY);
}

fn run(world: &VoxelWorld, mut state: PlayerState, buttons: u8, ticks: usize) -> PlayerState {
    for _ in 0..ticks {
        step(world, &mut state, buttons);
    }
    state
}

/// The authored terminal speeds are reached exactly, in units per tick: no rounding eats them.
#[test]
fn a_swimmer_reaches_the_authored_speeds() {
    let world = pool("water", -30);
    let start = at(U / 2, -15 * U, U / 2);
    let speeds = |buttons| run(&world, start, buttons, 60).vel;
    let (forward, sprint) = (MoveInput::FORWARD, MoveInput::SPRINT);
    let swim = speeds(forward);
    assert_eq!(
        (swim.x, swim.z, swim.y),
        (0, -per_tick(2000), -per_tick(500))
    );
    let fast = speeds(forward | sprint);
    assert_eq!(
        (fast.z, fast.y),
        (-per_tick(4000), 0),
        "sprinting keeps its depth"
    );
    assert_eq!(
        speeds(MoveInput::SNEAK).y,
        -(per_tick(3500) + 2 * per_tick(500))
    );
    assert_eq!(speeds(MoveInput::JUMP | MoveInput::SNEAK).y, -per_tick(500));
    // Rising takes less than the pool's depth to reach its speed.
    let up = run(&world, at(U / 2, -29 * U, U / 2), MoveInput::JUMP, 40);
    assert_eq!(up.vel.y, per_tick(3500));
    // Without input a swimmer stops: no drift is left by the rounding.
    let still = run(&world, run(&world, start, forward, 30), 0, 60);
    assert_eq!((still.vel.x, still.vel.z), (0, 0));
    // The second fluid is as thick as its file says.
    let thick = run(&pool("lava", -30), start, forward, 60).vel;
    assert_eq!((thick.z, thick.y), (-per_tick(800), -per_tick(800)));
}

/// What is told of the speeds of a body is what it comes to, whatever its shares of them.
#[test]
fn the_speeds_told_of_a_body_are_those_it_swims_at() {
    let world = pool("water", -30);
    let mut slow = BodyMotion::DEFAULT;
    (slow.swim.speed, slow.swim.sprint) = (400, 300);
    (slow.swim.rise, slow.swim.sink) = (500, 0);
    for body in [BodyMotion::DEFAULT, slow] {
        let start = at(U / 2, -15 * U, U / 2);
        let contact = fluid_contact(&world, &REGISTRY, body.aabb(start.pos));
        let told = SwimSpeeds::of(&body, &contact.unwrap().unwrap().motion);
        let vel = |buttons: u8, ticks: usize| {
            let input = MoveInput {
                buttons,
                ..MoveInput::default()
            };
            let mut state = start;
            for _ in 0..ticks {
                step_player(&mut state, &body, input, &world, &REGISTRY);
            }
            state.vel
        };
        let (forward, sprint) = (MoveInput::FORWARD, MoveInput::SPRINT);
        assert_eq!(vel(forward, 60).z, -told.across);
        assert_eq!(vel(forward | sprint, 60).z, -told.sprint);
        assert_eq!(vel(MoveInput::JUMP, 40).y, told.up);
        assert_eq!(vel(MoveInput::SNEAK, 60).y, -told.down);
        assert!((0..Q16_ONE).contains(&told.momentum));
        assert!((0..Q16_ONE).contains(&told.sprint_momentum));
    }
}

#[test]
fn half_lives_give_the_share_kept_each_tick() {
    // Minecraft's 0.8 and 0.9 per tick at 20 Hz, 0.5: `d^(2/3)` in Q16, within the
    // authored half-lives' rounding to a millisecond.
    for (half_life, expected) in [(155, 56_477), (329, 61_091), (50, 41_285)] {
        let kept = retention(half_life);
        assert!((kept - expected).abs() < 60, "{half_life} ms: {kept}");
    }
    assert_eq!(retention(1), 0, "a billionth");
    let all: Vec<i32> = (1..=10_000).map(retention).collect();
    assert!(all.is_sorted() && all.iter().all(|kept| (0..Q16_ONE).contains(kept)));
}

/// Swimming into a full block beside the surface lands on it, whether the body rises or not
/// while it is near the surface; a wall one block higher keeps it in.
#[test]
fn a_swimmer_climbs_out_on_a_ledge() {
    for (height, climbs) in [(1, true), (2, false)] {
        let mut world = pool("water", -6);
        for z in -8..-4 {
            for x in -8..8 {
                for y in -6..height - 1 {
                    let pos = BlockPos::new(x, y, z);
                    world.set_fluid(pos, BlockId::AIR);
                    world.set_block(pos, id("stone"));
                }
            }
        }
        let start = at(U / 2, -2 * U, -2 * U);
        let mut state = start;
        let mut highest = i32::MIN;
        let mut landed = false;
        for _ in 0..150 {
            step(&world, &mut state, MoveInput::FORWARD | MoveInput::JUMP);
            highest = highest.max(state.pos.y);
            landed |= state.movement.on_ground && state.pos.y == (height - 1) * U;
        }
        assert_eq!(landed, climbs, "a ledge of {height}, up to {highest}");
    }
}

/// In a fluid no deeper than [`WADE_DEPTH`] a body on the ground jumps; deeper, JUMP swims.
#[test]
fn a_wader_jumps_and_a_swimmer_rises() {
    let jump_at = |level: u8| {
        let mut world = pool("water", 0);
        for z in -8..8 {
            for x in -8..8 {
                world.set_fluid(BlockPos::new(x, 0, z), flowing("water", level));
            }
        }
        let standing = run(&world, at(0, 0, 0), 0, 5);
        assert!(standing.movement.on_ground);
        run(&world, standing, MoveInput::JUMP, 1).vel.y
    };
    assert_eq!(jump_at(7), jump_velocity(&BodyMotion::DEFAULT, 1000));
    let rising = jump_at(0);
    assert!(0 < rising && rising <= per_tick(3500), "{rising}");
}

/// A current carries a still body where the level falls, at the authored speed; a flier and a
/// body in still fluid stay.
#[test]
fn a_current_carries_down_the_levels() {
    let mut world = pool("water", 0);
    for z in -8..8 {
        for x in 0..8_u8 {
            let pos = BlockPos::new(i32::from(x), 0, z);
            world.set_fluid(pos, flowing("water", x));
        }
    }
    let start = at(U + U / 2, 0, U / 2);
    let contact = fluid_contact(&world, &REGISTRY, player_aabb(start.pos))
        .unwrap()
        .unwrap();
    assert_eq!(contact.flow, (Q16_ONE, 0));
    let carried = run(&world, start, 0, 40);
    assert_eq!((carried.vel.x, carried.vel.z), (per_tick(1400), 0));
    let flier = PlayerState {
        abilities: MoveAbilities {
            fly: true,
            ..MoveAbilities::default()
        },
        ..start
    };
    assert_eq!(run(&world, flier, MoveInput::FLY, 40).pos.x, start.pos.x);
    let still = pool("water", -8);
    let pos = run(&still, at(U / 2, -4 * U, U / 2), 0, 40).pos;
    assert_eq!((pos.x, pos.z), (U / 2, U / 2));
}

/// The edge of a fall pulls towards it: the same fluid a cell lower beside an open cell.
#[test]
fn a_fluid_flows_over_an_edge() {
    let mut world = pool("water", 0);
    let source = id("water");
    world.set_fluid(BlockPos::new(0, 1, 0), source);
    world.set_fluid(BlockPos::new(1, 0, 0), source);
    let body = player_aabb(SubBlockPos::new(U / 2, U, U / 2));
    let flow = |world: &VoxelWorld| fluid_contact(world, &REGISTRY, body).unwrap().unwrap().flow;
    assert_eq!(flow(&world), (Q16_ONE, 0));
    world.set_block(BlockPos::new(1, 1, 0), id("stone"));
    assert_eq!(flow(&world), (0, 0), "a full block holds it");
}

/// A body whose cells touch an unloaded chunk is frozen, never "dry"; the fluid of a loaded one
/// is read whatever is missing beside it.
#[test]
fn an_unknown_fluid_freezes() {
    let mut world = pool("water", -8);
    let state = at(31 * U + U / 2, -4 * U, U / 2);
    assert!(run(&world, state, 0, 1).pos.y < state.pos.y);
    let across = at(32 * U, -4 * U, U / 2);
    assert_eq!(
        fluid_contact(&world, &REGISTRY, player_aabb(across.pos)),
        None
    );
    let frozen = run(&world, across, MoveInput::BACK, 5);
    assert_eq!(
        (frozen.pos, frozen.vel),
        (across.pos, SubBlockPos::default())
    );
    world.insert_chunk(ChunkPos::new(1, -1, 0), ChunkStorage::default());
    assert!(run(&world, across, 0, 1).pos != across.pos);
}

/// How high a fluid stands depends on the cell above it: in an unloaded chunk, it is unknown.
/// Failed before: the fluid was taken for uncovered, as if that chunk held none.
#[test]
fn a_fluid_under_an_unknown_cell_freezes() {
    let mut world = pool("water", -8);
    let source = id("water");
    // The two highest cells of the loaded chunks, and a body within them.
    for y in 30..32 {
        world.set_fluid(BlockPos::new(0, y, 0), source);
    }
    let state = at(U / 2, 30 * U, U / 2);
    let height = |world: &VoxelWorld| {
        fluid_contact(world, &REGISTRY, player_aabb(state.pos))
            .map(|contact| contact.unwrap().height)
    };
    assert_eq!(height(&world), None);
    let frozen = run(&world, state, MoveInput::SNEAK, 5);
    assert_eq!(
        (frozen.pos, frozen.vel),
        (state.pos, SubBlockPos::default())
    );
    world.insert_chunk(ChunkPos::new(0, 1, 0), ChunkStorage::default());
    assert_eq!(height(&world), Some(U + own_depth(&REGISTRY, source)));
    assert!(run(&world, state, MoveInput::SNEAK, 1).pos.y < state.pos.y);
    world.set_fluid(BlockPos::new(0, 32, 0), source);
    assert_eq!(height(&world), Some(2 * U));
}

/// A fall into a pool is braked, not stopped at once, and never bounces out.
#[test]
fn a_fall_is_braked_by_the_fluid() {
    let world = pool("water", -30);
    let falling = run(&world, at(0, 20 * U, 0), 0, 40);
    assert!(falling.vel.y < -4 * per_tick(3500));
    let mut state = falling;
    let mut last = falling.vel.y;
    for _ in 0..90 {
        step(&world, &mut state, 0);
        if state.pos.y < -2 * U && !state.movement.on_ground {
            assert!(state.vel.y >= last, "slower and slower");
        }
        last = state.vel.y;
    }
    assert!(state.pos.y < -4 * U && last >= -per_tick(500) - 1, "{last}");
}

proptest! {
    /// Any input in any level gives a bounded velocity, the same twice (a replay).
    #[test]
    fn a_swimmer_stays_bounded_and_replays(
        level in 0_u8..8,
        script in proptest::collection::vec((any::<u16>(), any::<u8>()), 1..80),
    ) {
        let mut world = pool("water", -4);
        for z in -8..8 {
            for x in -3..3 {
                world.set_fluid(BlockPos::new(x, -1, z), flowing("water", level));
            }
        }
        let play = || {
            let mut state = at(U / 2, -3 * U, U / 2);
            let mut states = Vec::new();
            for &(yaw, buttons) in &script {
                let input = MoveInput { yaw, buttons, ..MoveInput::default() };
                step_player(&mut state, &BodyMotion::DEFAULT, input, &world, &REGISTRY);
                states.push(state);
            }
            states
        };
        let states = play();
        prop_assert_eq!(&states, &play());
        for state in states {
            prop_assert!(state.vel.x.abs() < U / 2 && state.vel.z.abs() < U / 2);
            prop_assert!(state.vel.y.abs() < U);
        }
    }
}

/// The eyes and not the feet say whether a body breathes: at the surface, just under it, lying low,
/// and at the top of a cell whose fluid goes on above.
#[test]
fn a_point_is_in_a_fluid_up_to_its_surface() {
    let world = pool("water", -30);
    let top = -U + own_depth(&REGISTRY, id("water"));
    let at = |y| fluid_at(&world, &REGISTRY, SubBlockPos::new(U / 2, y, U / 2));
    assert_eq!(at(top), Some(None));
    assert_eq!(at(top - 1), Some(Some(id("water"))));
    assert_eq!(at(-5 * U - 1), Some(Some(id("water"))));
    assert_eq!(at(5 * U), Some(None));
    let far = SubBlockPos::new(1000 * U, -U, 0);
    assert_eq!(fluid_at(&world, &REGISTRY, far), None, "unknown, never dry");
    let under_the_world = SubBlockPos::new(0, i32::MIN, 0);
    assert_eq!(fluid_at(&world, &REGISTRY, under_the_world), Some(None));
}

#[test]
fn what_a_body_does_is_read_from_where_it_is_and_what_it_was_asked() {
    use crate::gauges::{Doing, doing};
    use crate::physics::player::MoveState;

    let world = pool("water", -30);
    let water = id("water");
    let body = BodyMotion::DEFAULT;
    let read = |before: (i32, i32), feet: (i32, i32), on_ground, buttons, drowns: bool| {
        let place = |(x, y)| SubBlockPos::new(x, y, U / 2);
        let movement = MoveState {
            on_ground,
            prev_buttons: buttons,
            ..MoveState::default()
        };
        let places = (place(before), place(feet));
        doing(&world, &REGISTRY, &body, places, &movement, |fluid| {
            assert_eq!(fluid, water);
            !drowns
        })
        .map(|(doing, fluid)| {
            assert_eq!(fluid.is_some(), doing.has(Doing::IN_FLUID));
            doing
        })
    };
    let is = |flags: &[Doing]| {
        let all = flags.iter();
        Some(all.fold(Doing::default(), |all, &flag| all.with(flag, true)))
    };
    let (forward, sprint) = (MoveInput::FORWARD, MoveInput::SPRINT);
    let (deep, dry) = (-20 * U, 10 * U);
    let moved = |y, buttons, ground| read((0, y), (9, y), ground, buttons, true);
    assert_eq!(moved(dry, forward, true), is(&[Doing::WALKING]));
    assert_eq!(
        moved(dry, forward | sprint, true),
        is(&[Doing::WALKING, Doing::SPRINTING])
    );
    assert_eq!(moved(dry, 0, true), is(&[]), "carried, it does not walk");
    // Against a wall: asked, and going nowhere.
    let stuck = read((0, dry), (0, dry), true, forward | sprint, true);
    assert_eq!(stuck, is(&[Doing::STILL]));
    assert_eq!(
        moved(dry, MoveInput::FLY | forward, false),
        is(&[Doing::FLYING])
    );
    assert_eq!(moved(dry, MoveInput::SNEAK, true), is(&[Doing::SNEAKING]));
    assert_eq!(
        moved(deep, forward, false),
        is(&[Doing::SWIMMING, Doing::IN_FLUID, Doing::BREATHLESS])
    );
    assert_eq!(
        read((0, deep), (9, deep), false, forward, false),
        is(&[Doing::SWIMMING, Doing::IN_FLUID]),
        "what may be breathed takes no breath"
    );
    // Its feet in it, its eyes out of it.
    assert_eq!(moved(-U, 0, false), is(&[Doing::SWIMMING, Doing::IN_FLUID]));
    let away = read((0, dry), (2000 * U, dry), true, forward, true);
    assert_eq!(away, None);
}
