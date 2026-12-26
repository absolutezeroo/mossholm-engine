//! Blocks that slow, carry or blow a walker. The registry is content's, so the motions are the
//! ones a client derives from the snapshot.

use std::sync::LazyLock;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::MoveInput;
use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

use super::*;
use crate::physics::player::{COYOTE_TICKS, MoveState, PlayerState, step_player};

const U: i32 = SUB_BLOCK_UNITS;
const BODY: BodyMotion = BodyMotion::DEFAULT;

static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    let mut files: Vec<(String, String)> = [
        ("air", "(solid: false, opaque: false, color: (0, 0, 0))"),
        ("belt", "(color: (1, 1, 1), components: [orientable(family: horizontal), carries(speed: 2)])"),
        ("fan", "(color: (1, 1, 1), components: [orientable(family: facing), lift(speed: 6, direction: front, time_ms: 0, reach: 4)])"),
        ("fading", "(color: (1, 1, 1), components: [lift(speed: 6, time_ms: 0, reach: 3, fades: true)])"),
        ("shy_belt", "(color: (1, 1, 1), components: [carries(speed: 2, walking: false, sneaking: false)])"),
        ("breeze", "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 1, direction: back, time_ms: 400)])"),
        ("extreme_belt", "(color: (1, 1, 1), components: [surface(slip: 990, speed: 2000, jump: 2000, bounce: 100), carries(speed: 20)])"),
        ("extreme_fan", "(color: (1, 1, 1), components: [orientable(family: facing), lift(speed: 20, direction: front, time_ms: 0, reach: 16, floats: true)])"),
        ("extreme_web", "(color: (1, 1, 1), solid: false, opaque: false, components: [drag(speed: 0, fall: 0, rise: 0, jump: 0)])"),
        ("gale", "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 9, direction: back, time_ms: 400)])"),
        ("half_belt", "(color: (1, 1, 1), opaque: false, components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)])), carries(speed: 2)])"),
        ("half_stone", "(color: (1, 1, 1), opaque: false, components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])"),
        ("stone", "(color: (1, 1, 1))"),
        ("stream", "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 5, time_ms: 1000)])"),
        ("wind", "(color: (1, 1, 1), solid: false, opaque: false, components: [lift(speed: 3, direction: right, time_ms: 0, floats: true, sneaking: false)])"),
        ("thin_belt", "(color: (1, 1, 1), opaque: false, components: [orientable(family: horizontal), shape(collision: boxes([(0, 0, 0, 16, 2, 16)])), carries(speed: 2)])"),
        ("web", "(color: (1, 1, 1), solid: false, opaque: false, components: [drag(speed: 200, fall: 1, rise: 1, jump: 0, sprint: false)])"),
        ("web_light", "(color: (1, 1, 1), solid: false, opaque: false, components: [drag(speed: 500, sneaking: false)])"),
    ]
    .iter()
    .map(|(name, text)| (format!("{name}.ron"), (*text).to_owned()))
    .collect();
    files.sort();
    game_content::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
});

fn id(name: &str) -> BlockId {
    let name = format!("mossholm:{name}");
    REGISTRY
        .id_of(&name)
        .or_else(|| {
            let block = REGISTRY.type_of(&name)?;
            REGISTRY.default_state(block)
        })
        .unwrap_or_else(|| panic!("no {name}"))
}

/// Chunks `-1..=0` loaded on every axis, a floor of `block` whose top is y = 0.
fn floor_of(block: &str) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), id(block));
        }
    }
    world
}

/// Fills the cells `y` of a square around the origin with `block`.
fn fill(world: &mut VoxelWorld, y: std::ops::Range<i32>, block: &str) {
    for y in y {
        for z in -31..31 {
            for x in -31..31 {
                world.set_block(BlockPos::new(x, y, z), id(block));
            }
        }
    }
}

fn at(x: i32, y: i32, z: i32, on_ground: bool) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(x, y, z),
        movement: MoveState {
            on_ground,
            coyote_ticks: if on_ground { COYOTE_TICKS } else { 0 },
            ..MoveState::default()
        },
        ..PlayerState::default()
    }
}

fn run(world: &VoxelWorld, mut state: PlayerState, buttons: u8, ticks: usize) -> PlayerState {
    let input = MoveInput {
        buttons,
        ..MoveInput::default()
    };
    for _ in 0..ticks {
        step_player(&mut state, &BODY, input, world, &REGISTRY);
    }
    state
}

fn close(value: i32, expected: i32, tolerance: i32) {
    assert!(
        (value - expected).abs() <= tolerance,
        "{value}, not {expected} ± {tolerance}"
    );
}

/// A drag leaves its share of the walking speed, forbids sprint and jump, and bounds a fall
/// from its first tick.
#[test]
fn a_drag_slows_every_motion() {
    let mut world = floor_of("stone");
    fill(&mut world, 0..8, "web");
    let start = at(U / 2, 0, 20 * U, true);
    let walk = run(&world, start, MoveInput::FORWARD, 60);
    close(-walk.vel.z, 588 / 5, 4);
    let sprint = run(&world, start, MoveInput::FORWARD | MoveInput::SPRINT, 60);
    assert_eq!(sprint.vel.z, walk.vel.z);
    assert_eq!(run(&world, start, MoveInput::JUMP, 5).pos.y, 0);
    let mut falling = at(U / 2, 5 * U, 0, false);
    falling.vel = SubBlockPos::new(700, -4000, 0);
    let after = run(&world, falling, 0, 1);
    assert_eq!(after.vel.y, -per_tick(1000));
    assert!(after.vel.x <= 763 / 5 + 1, "{:?}", after.vel);
}

/// The strongest drag wins, wherever in the body it is; one may spare whoever sneaks.
#[test]
fn a_drag_at_head_height_counts_and_may_spare_sneaking() {
    let mut world = floor_of("stone");
    fill(&mut world, 1..2, "web");
    let drag = motion_at(&world, &REGISTRY, &BODY, SubBlockPos::new(0, 0, 0))
        .unwrap()
        .drag;
    assert_eq!(drag.map(|drag| drag.speed), Some(200));
    let mut world = floor_of("stone");
    fill(&mut world, 0..2, "web_light");
    let start = at(U / 2, 0, 20 * U, true);
    let plain = floor_of("stone");
    let sneak = MoveInput::FORWARD | MoveInput::SNEAK;
    assert_eq!(
        run(&world, start, sneak, 40).vel,
        run(&plain, start, sneak, 40).vel
    );
    let walk = run(&world, start, MoveInput::FORWARD, 60);
    close(-walk.vel.z, 588 / 2, 4);
}

/// A belt brings a body standing on it to its speed, adds to its walk, and lets go of it
/// sliding when it ends.
#[test]
fn a_belt_carries_and_adds_to_the_walk() {
    let belt = floor_of("belt"); // Its front: north, −Z.
    let speed = per_tick(2000);
    let still = run(&belt, at(U / 2, 0, 10 * U, true), 0, 60);
    close(-still.vel.z, speed, 3);
    assert!(still.movement.on_ground && still.pos.y == 0);
    let with = run(&belt, at(U / 2, 0, 25 * U, true), MoveInput::FORWARD, 60);
    close(-with.vel.z, speed + 588, 5);
    let against = run(&belt, at(U / 2, 0, -20 * U, true), MoveInput::BACK, 60);
    close(against.vel.z, 588 - speed, 5);
    let left = run(&floor_of("stone"), still, 0, 1);
    assert!(
        -left.vel.z > speed / 2,
        "it keeps some speed: {:?}",
        left.vel
    );
}

/// A belt thinner than its cell carries whoever stands on it, feet inside the cell, and one
/// walks onto it from the floor.
#[test]
fn a_thin_belt_carries_from_inside_its_cell() {
    let mut world = floor_of("stone");
    fill(&mut world, 0..1, "thin_belt");
    let top = U / 8;
    let speed = per_tick(2000);
    let still = run(&world, at(U / 2, top, 10 * U, true), 0, 60);
    close(-still.vel.z, speed, 3);
    assert!(still.movement.on_ground && still.pos.y == top);

    let mut world = floor_of("stone");
    world.set_block(BlockPos::new(0, 0, 0), id("thin_belt"));
    let walked = run(&world, at(U / 2, 0, 2 * U, true), MoveInput::FORWARD, 60);
    assert!(walked.pos.z < 0, "it went over the belt: {:?}", walked.pos);
}

/// A belt may carry only whoever stands still, and let whoever sneaks stay.
#[test]
fn a_belt_may_spare_walking_and_sneaking() {
    let shy = floor_of("shy_belt");
    let stone = floor_of("stone");
    let start = at(U / 2, 0, 20 * U, true);
    close(-run(&shy, start, 0, 40).vel.z, per_tick(2000), 3);
    for buttons in [
        MoveInput::FORWARD,
        MoveInput::SNEAK,
        MoveInput::FORWARD | MoveInput::SNEAK,
    ] {
        assert_eq!(
            run(&shy, start, buttons, 40).vel,
            run(&stone, start, buttons, 40).vel,
            "{buttons}"
        );
    }
}

/// A stream takes a body up against its weight, in the time it says, and brakes a fall.
#[test]
fn a_stream_lifts_a_body_to_its_speed() {
    let mut world = floor_of("stone");
    fill(&mut world, 0..30, "stream");
    let speed = per_tick(5000);
    let start = at(U / 2, 0, 0, true);
    let half = run(&world, start, 0, 15);
    close(half.vel.y, speed / 2, 20);
    let whole = run(&world, start, 0, 30);
    assert_eq!(whole.vel.y, speed);
    assert_eq!(run(&world, whole, 0, 20).vel.y, speed);
    let mut falling = at(U / 2, 25 * U, 0, false);
    falling.vel.y = -2000;
    assert!(run(&world, falling, 0, 10).vel.y > -2000 + 10 * (speed / 30));
}

/// A sideways wind that floats keeps a body from falling; sneaking escapes it.
#[test]
fn a_wind_pushes_sideways_and_may_hold_the_weight() {
    let mut world = floor_of("stone");
    fill(&mut world, 5..15, "wind");
    let start = at(-10 * U, 8 * U, 0, false);
    let blown = run(&world, start, 0, 20);
    assert_eq!(blown.pos.y, 8 * U);
    assert_eq!(blown.vel.x, per_tick(3000));
    let sneaking = run(&world, start, MoveInput::SNEAK, 20);
    assert!(sneaking.pos.y < 8 * U && sneaking.vel.x == 0);
}

/// A block that blows reaches the cells before it, turned as its state, until something
/// collides; its strength may fade.
#[test]
fn a_fan_reaches_before_it_until_a_wall() {
    let north = REGISTRY.id_of("mossholm:fan[facing=north]").unwrap();
    let up = REGISTRY.id_of("mossholm:fan[facing=up]").unwrap();
    let lift = |world: &VoxelWorld, x: i32, y: i32, z: i32, face: Face| {
        let feet = SubBlockPos::new(x * U + U / 2, y * U, z * U + U / 2);
        motion_at(world, &REGISTRY, &BODY, feet).unwrap().lifts[face as usize]
            .map(|lift| lift.speed)
    };
    let mut world = floor_of("stone");
    world.set_block(BlockPos::new(0, 1, 10), north);
    // At head height, one to four cells before it.
    assert_eq!(lift(&world, 0, 0, 9, Face::NegZ), Some(6000));
    assert_eq!(lift(&world, 0, 0, 6, Face::NegZ), Some(6000));
    assert_eq!(lift(&world, 0, 0, 5, Face::NegZ), None);
    assert_eq!(lift(&world, 0, 0, 11, Face::NegZ), None, "behind it");
    assert_eq!(lift(&world, 1, 0, 8, Face::NegZ), None, "beside it");
    world.set_block(BlockPos::new(0, 1, 8), id("stone"));
    assert_eq!(lift(&world, 0, 0, 7, Face::NegZ), None, "a wall between");

    let mut world = floor_of("stone");
    world.set_block(BlockPos::new(0, 0, 0), up);
    assert_eq!(lift(&world, 0, 1, 0, Face::PosY), Some(6000));
    let risen = run(&world, at(U / 2, U, U / 2, true), 0, 10);
    assert!(risen.pos.y > 2 * U, "{:?}", risen.pos);

    world.set_block(BlockPos::new(5, 0, 0), id("fading"));
    let speeds: Vec<_> = (1..=4).map(|y| lift(&world, 5, y, 0, Face::PosY)).collect();
    assert_eq!(speeds, [Some(4500), Some(3000), Some(1500), None]);
}

/// Where no block of the content moves bodies nothing is read, not even an unloaded cell;
/// elsewhere an unloaded cell under the body freezes it.
#[test]
fn an_unknown_cell_freezes_only_where_blocks_move_bodies() {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let feet = SubBlockPos::new(U / 2, 0, U / 2);
    assert_eq!(motion_at(&world, &REGISTRY, &BODY, feet), None);
    let plain = crate::test_app::test_registry();
    assert_eq!(
        motion_at(&world, plain, &BODY, feet),
        Some(Moving::default())
    );
}

/// The same inputs from the same state give the same trajectory: what a replay relies on.
#[test]
fn a_replay_among_moving_blocks_is_the_same() {
    let mut world = floor_of("belt");
    fill(&mut world, 2..4, "web_light");
    for x in -20..20 {
        world.set_block(BlockPos::new(x, 0, 5), id("stream"));
    }
    let play = |mut state: PlayerState, from: u16| {
        (from..200)
            .map(|tick| {
                let buttons = match tick % 60 {
                    0..20 => MoveInput::FORWARD | MoveInput::JUMP,
                    20..40 => MoveInput::RIGHT | MoveInput::SPRINT,
                    _ => MoveInput::BACK,
                };
                state = run(&world, state, buttons, 1);
                state
            })
            .collect::<Vec<_>>()
    };
    let whole = play(at(U / 2, 0, 8 * U, true), 0);
    assert_eq!(play(whole[79], 80), whole[80..]);
}

/// Review: a dragged body starting from rest reaches the same share as one that enters moving,
/// even where its acceleration is below what stops a slow body.
#[test]
fn a_dragged_body_starts_from_rest() {
    let mut air = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                air.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    let mut dragging = air.clone();
    fill(&mut dragging, -31..31, "web");
    let start = at(U / 2, 30 * U, 25 * U, false);
    let mut entering = start;
    entering.vel.z = -588;
    let from_rest = run(&dragging, start, MoveInput::FORWARD, 90);
    let from_walk = run(&dragging, entering, MoveInput::FORWARD, 90);
    assert!(-from_rest.vel.z > 85, "{:?}", from_rest.vel);
    close(from_rest.vel.z, from_walk.vel.z, 15);
    let mut floor = floor_of("stone");
    fill(&mut floor, 0..3, "web");
    let sneak = MoveInput::FORWARD | MoveInput::SNEAK;
    let sneaking = run(&floor, at(U / 2, 0, 20 * U, true), sneak, 60);
    close(-sneaking.vel.z, 175 / 5, 4);
}

/// Review: two opposite lifts subtract, whichever way they are laid; equal ones cancel.
#[test]
fn opposite_lifts_subtract() {
    let fan = |facing: &str| {
        REGISTRY
            .id_of(&format!("mossholm:fan[facing={facing}]"))
            .unwrap()
    };
    let fading = |toward: Face, speed: u16| {
        let lift = Lift {
            toward,
            speed,
            time_ms: 400,
            reach: 0,
            fades: false,
            floats: false,
            sneaking: true,
        };
        Some(lift)
    };
    let mut world = floor_of("stone");
    world.set_block(BlockPos::new(-3, 0, 0), fan("east"));
    world.set_block(BlockPos::new(3, 0, 0), fan("west"));
    let still = run(&world, at(U / 2, 0, U / 2, true), 0, 10);
    assert_eq!((still.pos.x, still.vel.x), (U / 2, 0));
    let mut along = [0; 2];
    for (value, (west, east)) in along.iter_mut().zip([(6000, 1000), (1000, 6000)]) {
        let mut moving = Moving::default();
        moving.lifts[0] = fading(Face::NegX, west);
        moving.lifts[1] = fading(Face::PosX, east);
        for _ in 0..40 {
            let before = SubBlockPos::new(*value, 0, 0);
            *value = blown(&moving, before, before, Effort::default()).x;
        }
    }
    assert_eq!(
        along,
        [
            -(per_tick(6000) - per_tick(1000)),
            per_tick(6000) - per_tick(1000)
        ]
    );
}

/// Review: one walks slower against a weak push, is taken back by a strong one, and jumps
/// under a push downwards.
#[test]
fn effort_adds_to_a_push() {
    let walk = |block: &str| {
        let mut world = floor_of("stone");
        fill(&mut world, 0..3, block);
        // The wind blows south, +Z; the body walks north.
        -run(&world, at(U / 2, 0, 0, true), MoveInput::FORWARD, 60)
            .vel
            .z
    };
    let (weak, strong) = (walk("breeze"), walk("gale"));
    close(weak, 588 - per_tick(1000), 6);
    // Rounded towards zero each tick: 1 % at this speed.
    close(strong, 588 - per_tick(9000), 10);

    let mut world = floor_of("stone");
    let down = REGISTRY.id_of("mossholm:fan[facing=down]").unwrap();
    world.set_block(BlockPos::new(0, 4, 0), down);
    let jumping = run(&world, at(U / 2, 0, U / 2, true), MoveInput::JUMP, 1);
    assert_eq!(
        jumping.vel.y,
        BodyMotion::DEFAULT.jump.velocity - per_tick(6000)
    );
}

/// Review: in a cell of two parts the one stood on carries, not the other.
#[test]
fn the_part_stood_on_carries() {
    let state = |name: &str, half: &str| {
        REGISTRY
            .id_of(&format!("mossholm:{name}[half_cell={half}]"))
            .unwrap()
    };
    let carried = |bottom: &str, top: &str| {
        let mut world = floor_of("stone");
        world.set_cell(
            BlockPos::new(0, 0, 0),
            game_voxel::Cell {
                first: state(bottom, "bottom"),
                second: state(top, "top"),
            },
        );
        motion_at(&world, &REGISTRY, &BODY, SubBlockPos::new(U / 2, U, U / 2))
            .unwrap()
            .carry
            .is_some()
    };
    assert!(carried("half_stone", "half_belt"));
    assert!(!carried("half_belt", "half_stone"));
}

/// A lift is not looked for past an unloaded cell, and does not freeze the body.
#[test]
fn an_unloaded_neighbour_hides_a_lift() {
    let up_to = |chunks: std::ops::RangeInclusive<i32>| {
        let mut world = VoxelWorld::default();
        for x in chunks {
            for y in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, 0), ChunkStorage::default());
            }
        }
        world.set_block(
            BlockPos::new(33, 0, 0),
            REGISTRY.id_of("mossholm:fan[facing=west]").unwrap(),
        );
        motion_at(&world, &REGISTRY, &BODY, SubBlockPos::new(30 * U, 0, U / 2))
            .map(|moving| moving.lifts[0])
    };
    assert_eq!(up_to(0..=0), Some(None));
    assert!(up_to(0..=1).flatten().is_some());
}

proptest::proptest! {
    /// Whatever in-range blocks a pack makes and a client presses, a body keeps a bounded speed
    /// and never ends up inside a solid block.
    #[test]
    fn extreme_blocks_keep_a_body_bounded(
        cells in proptest::collection::vec((-4..4_i32, 0..5_i32, -4..4_i32, 0..9_usize), 0..60),
        inputs in proptest::collection::vec(
            (proptest::num::u16::ANY, proptest::num::u8::ANY),
            1..80,
        ),
    ) {
        let mut world = floor_of("extreme_belt");
        let facings = ["north", "south", "east", "west", "up", "down"];
        for (x, y, z, kind) in cells {
            let block = match kind {
                0 => id("extreme_belt"),
                1 => id("extreme_web"),
                2 => id("wind"),
                other => REGISTRY
                    .id_of(&format!("mossholm:extreme_fan[facing={}]", facings[other - 3]))
                    .unwrap(),
            };
            if (x, z) != (0, 0) {
                world.set_block(BlockPos::new(x, y, z), block);
            }
        }
        let mut state = at(U / 2, 0, U / 2, true);
        for (yaw, buttons) in inputs {
            let input = MoveInput {
                yaw,
                buttons,
                ..MoveInput::default()
            };
            step_player(&mut state, &BODY, input, &world, &REGISTRY);
            for speed in [state.vel.x, state.vel.y, state.vel.z] {
                proptest::prop_assert!(speed.abs() <= 3 * U, "{:?}", state.vel);
            }
            proptest::prop_assert!(!crate::physics::collision::overlaps_solid(
                &world,
                &REGISTRY,
                crate::player_aabb(state.pos),
            ));
        }
    }
}
