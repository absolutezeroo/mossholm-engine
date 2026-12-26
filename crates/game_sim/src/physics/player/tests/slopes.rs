//! Walking on ramps (ADR 0008, amendment of 2026-12-25): up, down, across, over a ridge and
//! through a valley, against a ceiling, from the air; and the proptest: no tick ends inside one.

use std::sync::LazyLock;

use game_content::bodies::EdgeGuard;
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};
use proptest::prelude::*;

use super::super::*;
use super::input;
use crate::physics::body::WalkMotion;
use crate::physics::collision::overlaps_solid;

const U: i32 = SUB_BLOCK_UNITS;
/// Rises to the north (−Z), the way a yaw of 0 walks; and the other way.
const UP: &str = "mossholm:ramp[facing=south]";
const DOWN: &str = "mossholm:ramp[facing=north]";

static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    let ramp = |from: u8, to: u8| {
        format!(
            "(color: (1, 1, 1), components: [orientable(family: horizontal), \
             shape(collision: ramp(from: {from}, to: {to}))])"
        )
    };
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "drum.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), shape(collision: \
                 ramp(from: 0, to: 16)), surface(bounce: 80)])",
            ),
            (
                "fence.ron",
                "(color: (1, 1, 1), components: [connects(group: \"mossholm:wood\"), \
                 connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 16, 6)])])",
            ),
            ("high.ron", &ramp(8, 16)),
            ("low.ron", &ramp(0, 8)),
            ("ramp.ron", &ramp(0, 16)),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, \
                 8, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap()
});

fn id(name: &str) -> BlockId {
    REGISTRY
        .resolve_name(name)
        .and_then(|key| REGISTRY.id_of(&key))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// Chunks `-1..=0` loaded on every axis, a stone floor whose top is y = 0.
fn floor_world() -> VoxelWorld {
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
            world.set_block(BlockPos::new(x, -1, z), id("mossholm:stone"));
        }
    }
    world
}

/// A row of `block` across the path at `z`, `y`.
fn row(world: &mut VoxelWorld, block: &str, y: i32, z: i32) {
    for x in -4..4 {
        world.set_block(BlockPos::new(x, y, z), id(block));
    }
}

/// `steps` ramps up from `z` = -2 on, on stone, then a floor as high as they lead.
fn hill(steps: i32) -> VoxelWorld {
    let mut world = floor_world();
    for step in 0..steps {
        for y in 0..step {
            row(&mut world, "mossholm:stone", y, -2 - step);
        }
        row(&mut world, UP, step, -2 - step);
    }
    for z in -20..(-1 - steps) {
        for y in 0..steps {
            row(&mut world, "mossholm:stone", y, z);
        }
    }
    world
}

fn standing_at(y: i32, z: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(0, y, z),
        vel: SubBlockPos::default(),
        movement: MoveState {
            on_ground: true,
            coyote_ticks: COYOTE_TICKS,
            ..MoveState::default()
        },
        abilities: MoveAbilities::default(),
        posture: Posture::Standing,
    }
}

fn inside(world: &VoxelWorld, state: &PlayerState) -> bool {
    overlaps_solid(world, &REGISTRY, player_aabb(state.pos))
}

/// `ticks` of `input`, never ending inside anything: the state after each.
fn play(
    state: &mut PlayerState,
    world: &VoxelWorld,
    input: MoveInput,
    ticks: usize,
) -> Vec<PlayerState> {
    let mut states = Vec::new();
    for _ in 0..ticks {
        step_player(state, &BodyMotion::DEFAULT, input, world, &REGISTRY);
        assert!(!inside(world, state), "inside: {state:?}");
        states.push(*state);
    }
    states
}

#[test]
fn a_slope_is_walked_up_without_a_jump() {
    let world = hill(3);
    let mut s = standing_at(0, 0);
    let states = play(&mut s, &world, input(0, MoveInput::FORWARD), 90);
    assert_eq!(s.pos.y, 3 * U, "on what it leads to");
    assert!(states.iter().all(|s| s.movement.on_ground), "always on it");
    for pair in states.windows(2) {
        let (rose, walked) = (pair[1].pos.y - pair[0].pos.y, pair[0].pos.z - pair[1].pos.z);
        assert!((0..=walked + 1).contains(&rose), "{rose} for {walked}");
    }
}

/// As fast up it as on the flat, counted along the floor.
#[test]
fn a_slope_does_not_slow_the_walk() {
    let forward = input(0, MoveInput::FORWARD);
    let (mut flat, mut up) = (standing_at(0, 0), standing_at(0, 0));
    play(&mut flat, &floor_world(), forward, 40);
    play(&mut up, &hill(8), forward, 40);
    assert!(up.pos.y > U, "it climbed: {}", up.pos.y);
    assert!((flat.pos.z - up.pos.z).abs() <= 2, "{flat:?} {up:?}");
}

#[test]
fn a_slope_is_walked_down_on_the_ground() {
    let world = hill(3);
    let mut s = standing_at(3 * U, -8 * U);
    let south = input(1 << 15, MoveInput::FORWARD);
    let states = play(&mut s, &world, south, 90);
    assert_eq!(s.pos.y, 0);
    assert!(states.iter().all(|s| s.movement.on_ground), "never falls");
}

/// Standing still on one: no sliding.
#[test]
fn a_body_at_rest_on_a_slope_stays_there() {
    let world = hill(3);
    let mut s = standing_at(0, 0);
    play(&mut s, &world, input(0, MoveInput::FORWARD), 18);
    play(&mut s, &world, input(0, 0), 30);
    let rest = s;
    assert!(rest.pos.y > 0, "on the slope: {rest:?}");
    play(&mut s, &world, input(0, 0), 60);
    assert_eq!(s.pos, rest.pos);
    assert!(s.movement.on_ground);
}

/// Two gentle ramps make one block.
#[test]
fn a_gentle_slope_leads_from_one_to_the_next() {
    let mut world = floor_world();
    row(&mut world, "mossholm:low[facing=south]", 0, -2);
    row(&mut world, "mossholm:high[facing=south]", 0, -3);
    for z in -16..-3 {
        row(&mut world, "mossholm:stone", 0, z);
    }
    let mut s = standing_at(0, 0);
    let states = play(&mut s, &world, input(0, MoveInput::FORWARD), 60);
    assert_eq!(s.pos.y, U);
    assert!(states.iter().all(|s| s.movement.on_ground));
}

/// Over a ridge (up, then down at once) and through a valley (down, then up at once).
#[test]
fn a_ridge_and_a_valley_are_walked_over() {
    let mut ridge = floor_world();
    row(&mut ridge, UP, 0, -2);
    row(&mut ridge, DOWN, 0, -3);
    let mut s = standing_at(0, 0);
    let states = play(&mut s, &ridge, input(0, MoveInput::FORWARD), 60);
    assert!(states.iter().any(|s| s.pos.y > U / 2), "over it");
    assert_eq!(s.pos.y, 0);
    assert!(s.pos.z < -4 * U, "{}", s.pos.z);

    let mut valley = floor_world();
    for z in (-16..=8).filter(|z| ![-2, -3].contains(z)) {
        row(&mut valley, "mossholm:stone", 0, z);
    }
    row(&mut valley, DOWN, 0, -2);
    row(&mut valley, UP, 0, -3);
    let mut s = standing_at(U, 0);
    let states = play(&mut s, &valley, input(0, MoveInput::FORWARD), 60);
    assert!(states.iter().any(|s| s.pos.y < U), "through it");
    assert_eq!(s.pos.y, U);
    assert!(s.pos.z < -4 * U, "{}", s.pos.z);
}

/// The high side of a ramp is a wall, and so is its flank where it is higher than a step.
#[test]
fn a_slope_is_a_wall_from_behind() {
    let mut world = floor_world();
    row(&mut world, DOWN, 0, -2);
    let mut s = standing_at(0, 0);
    play(&mut s, &world, input(0, MoveInput::FORWARD), 40);
    assert_eq!((s.pos.y, s.pos.z), (0, -U + PLAYER_HALF_WIDTH));
}

/// A ceiling over a slope stops the body where its head meets it, and nothing pushes it through.
#[test]
fn a_ceiling_over_a_slope_stops_the_climb() {
    let mut world = hill(3);
    for z in -8..=-3 {
        row(&mut world, "mossholm:stone", 3, z);
    }
    let mut s = standing_at(0, 0);
    let states = play(&mut s, &world, input(0, MoveInput::FORWARD), 60);
    assert!(s.pos.y > 0, "it went as far as it could");
    assert!(s.pos.y + PLAYER_HEIGHT <= 3 * U, "under the ceiling");
    assert_eq!(states[40].pos, s.pos, "and stays there");
}

/// Jumping up a slope lands on it and goes on.
#[test]
fn a_jump_up_a_slope_lands_on_it() {
    let world = hill(6);
    let mut s = standing_at(0, 0);
    let jump = input(0, MoveInput::FORWARD | MoveInput::JUMP);
    play(&mut s, &world, jump, 70);
    play(&mut s, &world, input(0, MoveInput::FORWARD), 25);
    assert_eq!(s.pos.y, 6 * U);
    assert!(s.movement.on_ground);
}

/// A body that takes no step still walks a slope: it is not one.
#[test]
fn a_body_without_steps_climbs_a_slope() {
    let body = BodyMotion {
        walk: WalkMotion {
            step_height: 0,
            step_down: 0,
            ..BodyMotion::DEFAULT.walk
        },
        ..BodyMotion::DEFAULT
    };
    let world = hill(2);
    let mut s = standing_at(0, 0);
    for _ in 0..60 {
        step_player(
            &mut s,
            &body,
            input(0, MoveInput::FORWARD),
            &world,
            &REGISTRY,
        );
    }
    assert_eq!(s.pos.y, 2 * U);
}

/// A way up one block wide (x = 0), on stone, over a floor that drops away on both its sides.
fn narrow_way(steps: i32) -> VoxelWorld {
    let mut world = floor_world();
    for z in -20..=2 {
        let step = (-1 - z).clamp(0, steps);
        for y in 0..(4 + step) {
            world.set_block(BlockPos::new(0, y, z), id("mossholm:stone"));
        }
        if (1..=steps).contains(&(-1 - z)) {
            world.set_block(BlockPos::new(0, 3 + step, z), id(UP));
        }
    }
    world
}

/// Whose body guards its edges sneaks up a slope and to its side, stays on it, and goes on up along
/// its edge.
#[test]
fn sneaking_never_leaves_a_slope_by_its_side() {
    let body = BodyMotion {
        walk: WalkMotion {
            edge_guard: EdgeGuard::Sneaking,
            ..BodyMotion::DEFAULT.walk
        },
        ..BodyMotion::DEFAULT
    };
    let world = narrow_way(6);
    // A little to the left and to the right of straight up.
    for yaw in [1_u16 << 12, 0_u16.wrapping_sub(1 << 12)] {
        let mut s = standing_at(4 * U, 0);
        s.pos.x = U / 2;
        let sneak = input(yaw, MoveInput::FORWARD | MoveInput::SNEAK);
        for _ in 0..200 {
            step_player(&mut s, &body, sneak, &world, &REGISTRY);
            assert!(!inside(&world, &s), "inside: {s:?}");
            assert!(s.movement.on_ground, "yaw {yaw}: {s:?}");
        }
        assert!(s.pos.y > 6 * U, "it went up along the edge: {s:?}");
    }
}

/// Without sneaking one falls from it, from where its side is: never a step on nothing.
#[test]
fn walking_leaves_a_slope_by_its_side_in_the_air() {
    let world = narrow_way(6);
    let mut s = standing_at(4 * U, 0);
    s.pos.x = U / 2;
    let states = play(&mut s, &world, input(1 << 12, MoveInput::FORWARD), 120);
    assert_eq!(s.pos.y, 0, "down on the floor");
    for state in states.iter().filter(|s| s.movement.on_ground) {
        let SubBlockPos { x, y, z } = state.pos;
        let under = player_aabb(SubBlockPos::new(x, y - 1, z));
        assert!(
            overlaps_solid(&world, &REGISTRY, under),
            "on nothing: {state:?}"
        );
    }
}

/// Meeting a slope on the way up of a jump does not cut the jump.
#[test]
fn a_jump_is_not_cut_by_a_slope() {
    let jump = input(0, MoveInput::FORWARD | MoveInput::JUMP);
    let highest = |world: &VoxelWorld| {
        let mut s = standing_at(0, -U / 2);
        s.vel.z = -U / 5;
        let states = play(&mut s, world, jump, 12);
        states.iter().map(|s| s.pos.y).max().unwrap()
    };
    assert!(highest(&hill(1)) >= highest(&floor_world()));
}

/// A slope that bounces does it whichever way one falls on it.
#[test]
fn a_bouncing_slope_bounces_who_comes_up_it() {
    let mut world = hill(1);
    row(&mut world, "mossholm:drum[facing=south]", 0, -2);
    for speed in [0, -U / 8] {
        let mut s = standing_at(4 * U, -3 * U / 2);
        s.movement.on_ground = false;
        s.movement.coyote_ticks = 0;
        let mut bounced = false;
        for _ in 0..40 {
            s.vel.z = speed;
            step_player(&mut s, &BodyMotion::DEFAULT, input(0, 0), &world, &REGISTRY);
            if s.pos.z < -2 * U {
                s.pos.z = -3 * U / 2;
            }
            bounced |= s.vel.y > 0;
        }
        assert!(bounced, "at {speed}");
    }
}

/// A connected block is never a step, from a slope no more than from a slab: the one behind the top
/// of a gentle slope, half a block higher, stops who comes up it.
#[test]
fn a_fence_behind_a_slope_is_not_walked_over() {
    let mut world = floor_world();
    row(&mut world, "mossholm:low[facing=south]", 0, -2);
    row(&mut world, "mossholm:fence", 0, -3);
    let mut s = standing_at(0, 0);
    play(&mut s, &world, input(0, MoveInput::FORWARD), 90);
    assert_eq!(s.pos.y, U / 2, "up the slope: {s:?}");
    assert!(s.pos.z > -3 * U, "not over the fence: {s:?}");
}

/// The cells over the top of a slope are not loaded: the body waits before them.
#[test]
fn a_slope_into_the_unknown_is_not_climbed() {
    let mut world = VoxelWorld::default();
    for z in -1..=0 {
        for x in -1..=0 {
            world.insert_chunk(ChunkPos::new(x, 0, z), ChunkStorage::default());
        }
    }
    for z in -32..32 {
        row(&mut world, "mossholm:stone", 29, z);
    }
    row(&mut world, UP, 30, -2);
    let mut s = standing_at(30 * U, 0);
    for _ in 0..40 {
        step_player(
            &mut s,
            &BodyMotion::DEFAULT,
            input(0, MoveInput::FORWARD),
            &world,
            &REGISTRY,
        );
    }
    assert_eq!(s.pos.y, 30 * U);
}

/// The blocks of the proptest's little worlds.
const MIXED: [&str; 10] = [
    "mossholm:fence",
    "mossholm:air",
    "mossholm:stone",
    "mossholm:slab",
    "mossholm:ramp[facing=north]",
    "mossholm:ramp[facing=east]",
    "mossholm:ramp[facing=south]",
    "mossholm:ramp[facing=west]",
    "mossholm:low[facing=south]",
    "mossholm:high[facing=west]",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever the ramps, the blocks and the inputs: a tick that starts outside everything ends
    /// outside everything, and climbs no more than a step or what it could walk.
    #[test]
    fn no_tick_ends_inside_a_slope(
        cells in prop::collection::vec(0..MIXED.len(), 128),
        inputs in prop::collection::vec((any::<u16>(), any::<u8>()), 60),
    ) {
        let mut world = floor_world();
        for (i, &cell) in (0_i32..).zip(&cells) {
            let pos = BlockPos::new(i % 8 - 4, i / 64, (i / 8) % 8 - 4);
            world.set_block(pos, id(MIXED[cell]));
        }
        let mut s = standing_at(2 * U, 0);
        s.movement.on_ground = false;
        for (yaw, buttons) in inputs {
            let before = s;
            let input = input(yaw, buttons & !MoveInput::FLY);
            step_player(&mut s, &BodyMotion::DEFAULT, input, &world, &REGISTRY);
            if !inside(&world, &before) {
                prop_assert!(!inside(&world, &s), "{before:?} -> {s:?}");
            }
            let sideways = s.vel.x.abs().max((s.pos.x - before.pos.x).abs())
                + s.vel.z.abs().max((s.pos.z - before.pos.z).abs());
            let most = STEP_HEIGHT.max(sideways).max(before.vel.y).max(s.vel.y);
            prop_assert!(s.pos.y - before.pos.y <= most + 1, "{before:?} -> {s:?}");
        }
    }
}
