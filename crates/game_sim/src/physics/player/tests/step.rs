//! Step-up (ADR 0008 amendment of 2026-12-19): a walking player stopped by something at most
//! `STEP_HEIGHT` (9/16 block) above its feet steps onto it, exactly on its top; never onto a
//! full block, a fence or a wall, never under a low ceiling, never in the air, while jumping
//! or flying, never through an unloaded cell; and the proptests: no tick ends inside a box, no
//! tick rises more than the step height, and a world of full cubes moves exactly as without
//! step-up.

use std::sync::LazyLock;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};
use proptest::prelude::*;

use super::super::*;
use super::input;
use crate::physics::body::WalkMotion;
use crate::physics::collision::overlaps_solid;

const U: i32 = SUB_BLOCK_UNITS;
const HALF: i32 = U / 2;
/// The engine's body, without its step-up and its ground snap.
const NO_STEPS: BodyMotion = BodyMotion {
    walk: WalkMotion {
        step_height: 0,
        step_down: 0,
        ..BodyMotion::DEFAULT.walk
    },
    ..BodyMotion::DEFAULT
};

/// Air, stone, a slab, stairs, a fence and a wall (both connected, one block tall).
static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "fence.ron",
                "(color: (1, 1, 1), components: [connects(group: \"mossholm:wood\"), \
                 connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6), (7, 12, 0, \
                 9, 15, 6)])])",
            ),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, \
                 16)]))])",
            ),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "wall.ron",
                "(color: (1, 1, 1), components: [connects(group: \"mossholm:stone\"), \
                 connected(post: [(4, 0, 4, 12, 16, 12)], arm: [(5, 0, 0, 11, 14, 8)], \
                 straight_post: false)])",
            ),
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
    let stone = id("mossholm:stone");
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), stone);
        }
    }
    world
}

/// A row of `block` across the path at `z`, `y`.
fn row(world: &mut VoxelWorld, block: &str, y: i32, z: i32) {
    let block = id(block);
    for x in -4..4 {
        world.set_block(BlockPos::new(x, y, z), block);
    }
}

/// Rows of `block` from `z` on, ten deep along the path (so a walker does not walk off them).
fn strip(world: &mut VoxelWorld, block: &str, y: i32, z: i32) {
    for z in (z - 9)..=z {
        row(world, block, y, z);
    }
}

/// A player standing still at the origin (feet at `y`), on the ground.
fn standing_at(y: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(0, y, 0),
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

/// Walks forward (−Z) for `ticks`, checking no tick rises more than the step height.
fn walk_forward(state: &mut PlayerState, world: &VoxelWorld, ticks: usize) {
    for _ in 0..ticks {
        let before = state.pos.y;
        step_player(
            state,
            &BodyMotion::DEFAULT,
            input(0, MoveInput::FORWARD),
            world,
            &REGISTRY,
        );
        assert!(
            state.pos.y - before <= STEP_HEIGHT,
            "rose {}",
            state.pos.y - before
        );
    }
}

#[test]
fn the_step_height_is_nine_sixteenths() {
    assert_eq!(STEP_HEIGHT, 9 * U / 16);
}

/// Walking into a slab puts the feet exactly on its top, without a jump, on the ground.
#[test]
fn walking_into_a_slab_steps_onto_it() {
    let mut world = floor_world();
    strip(&mut world, "mossholm:slab", 0, -2);
    let mut s = standing_at(0);
    walk_forward(&mut s, &world, 40);
    assert_eq!(s.pos.y, HALF, "on the slab's top");
    assert!(
        s.pos.z < -U + PLAYER_HALF_WIDTH,
        "over the slab: {}",
        s.pos.z
    );
    assert!(s.movement.on_ground);
}

/// Stairs facing the walker are climbed one step at a time, then the block behind them.
#[test]
fn stairs_are_climbed_step_by_step() {
    let mut world = floor_world();
    // Facing south: the upper step on the north side, away from the walker coming from +Z.
    row(
        &mut world,
        "mossholm:stairs[facing=south,half=bottom]",
        0,
        -2,
    );
    strip(&mut world, "mossholm:stone", 0, -3);
    let mut s = standing_at(0);
    walk_forward(&mut s, &world, 60);
    assert_eq!(s.pos.y, U, "on the block behind the stairs");
    assert!(s.pos.z < -2 * U - PLAYER_HALF_WIDTH, "{}", s.pos.z);
}

/// A full block is never a step: the walker stays on the floor, stopped.
#[test]
fn a_full_block_is_not_a_step() {
    let mut world = floor_world();
    row(&mut world, "mossholm:stone", 0, -2);
    let mut s = standing_at(0);
    walk_forward(&mut s, &world, 40);
    assert_eq!(s.pos.y, 0);
    assert_eq!(s.pos.z, -U + PLAYER_HALF_WIDTH, "against the block");
}

/// Fences and walls are never a step (the owner's choice): not from the floor (one block tall)
/// and not from a slab beside them, though half a block is within the step height.
#[test]
fn fences_and_walls_are_never_a_step() {
    for block in ["mossholm:fence", "mossholm:wall"] {
        let mut world = floor_world();
        row(&mut world, block, 0, -2);
        let mut s = standing_at(0);
        walk_forward(&mut s, &world, 40);
        assert_eq!(s.pos.y, 0, "{block} from the floor");

        let mut world = floor_world();
        row(&mut world, "mossholm:slab", 0, -2);
        row(&mut world, block, 0, -3);
        let mut s = standing_at(0);
        walk_forward(&mut s, &world, 60);
        assert_eq!(s.pos.y, HALF, "{block} from a slab: still on the slab");
        assert!(s.pos.z > -3 * U, "{block}: not past it ({})", s.pos.z);
    }
}

/// A ceiling too low over the step refuses it (a full block two rows up leaves less than the
/// player's height above the slab); a top slab there leaves enough, and the step is taken.
#[test]
fn a_low_ceiling_refuses_the_step() {
    let mut world = floor_world();
    strip(&mut world, "mossholm:slab", 0, -2);
    strip(&mut world, "mossholm:stone", 2, -2);
    let mut s = standing_at(0);
    walk_forward(&mut s, &world, 40);
    assert_eq!(s.pos.y, 0, "the head would enter the ceiling");

    let mut world = floor_world();
    strip(&mut world, "mossholm:slab", 0, -2);
    strip(&mut world, "mossholm:slab[half_cell=top]", 2, -2);
    let mut s = standing_at(0);
    walk_forward(&mut s, &world, 40);
    assert_eq!(s.pos.y, HALF, "room enough under a top slab");
}

/// No step in the air (falling beside a slab), on the tick a jump fires, or flying.
#[test]
fn no_step_while_airborne_jumping_or_flying() {
    let mut world = floor_world();
    row(&mut world, "mossholm:slab", 0, -2);
    let against = -U + PLAYER_HALF_WIDTH;

    // Falling, a quarter block up, pressed against the slab's side.
    let mut falling = standing_at(HALF / 2);
    falling.pos.z = against;
    falling.movement.on_ground = false;
    falling.movement.coyote_ticks = 0;
    falling.vel.z = -100;
    let mut coyote = falling;
    step_player(
        &mut falling,
        &BodyMotion::DEFAULT,
        input(0, MoveInput::FORWARD),
        &world,
        &REGISTRY,
    );
    assert!(falling.pos.y < HALF / 2, "kept falling: {}", falling.pos.y);
    // Coyote time lets a jump fire, never a step (review of S1).
    coyote.movement.coyote_ticks = COYOTE_TICKS;
    step_player(
        &mut coyote,
        &BodyMotion::DEFAULT,
        input(0, MoveInput::FORWARD),
        &world,
        &REGISTRY,
    );
    assert!(coyote.pos.y < HALF / 2, "kept falling: {}", coyote.pos.y);

    // The jump's own rise, not the step's.
    let mut jumping = standing_at(0);
    jumping.pos.z = against;
    jumping.vel.z = -100;
    step_player(
        &mut jumping,
        &BodyMotion::DEFAULT,
        input(0, MoveInput::FORWARD | MoveInput::JUMP),
        &world,
        &REGISTRY,
    );
    assert_eq!(jumping.pos.y, JUMP_VELOCITY);

    // Flying at floor level into the slab: stopped.
    let mut flying = standing_at(0);
    flying.abilities.fly = true;
    for _ in 0..40 {
        step_player(
            &mut flying,
            &BodyMotion::DEFAULT,
            input(0, MoveInput::FORWARD | MoveInput::FLY),
            &world,
            &REGISTRY,
        );
    }
    assert_eq!(flying.pos.y, 0);
    assert_eq!(flying.pos.z, against);
}

/// A cell the step would read in an unloaded chunk refuses the step without freezing the
/// walker (unknown is never air; the plain move stands); once loaded, the step is taken.
#[test]
fn an_unloaded_cell_above_refuses_the_step_without_freezing() {
    // Chunks of y 0..32 only; a floor whose top is y = 30, a slab on it. The step's band
    // reaches row 32 (feet 30 + 1.8 + 9/16), the plain move does not.
    let mut world = VoxelWorld::default();
    for z in -1..=0 {
        for x in -1..=0 {
            world.insert_chunk(ChunkPos::new(x, 0, z), ChunkStorage::default());
        }
    }
    let stone = id("mossholm:stone");
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, 29, z), stone);
        }
    }
    strip(&mut world, "mossholm:slab", 30, -2);
    let mut s = standing_at(30 * U);
    walk_forward(&mut s, &world, 40);
    assert_eq!(s.pos.y, 30 * U, "no step into the unknown");
    assert_eq!(
        s.pos.z,
        -U + PLAYER_HALF_WIDTH,
        "walked up to the slab: not frozen"
    );
    for z in -1..=0 {
        for x in -1..=0 {
            world.insert_chunk(ChunkPos::new(x, 1, z), ChunkStorage::default());
        }
    }
    walk_forward(&mut s, &world, 40);
    assert_eq!(s.pos.y, 30 * U + HALF);
}

/// The blocks of the proptests' little worlds.
const MIXED: [&str; 7] = [
    "mossholm:air",
    "mossholm:stone",
    "mossholm:slab",
    "mossholm:slab[half_cell=top]",
    "mossholm:stairs[facing=south,half=bottom]",
    "mossholm:fence",
    "mossholm:wall",
];

/// A floor, then rows 0 and 1 of `cells` (8 x 8 around the origin, indexes into `blocks`).
fn little_world(blocks: &[&str], cells: &[u8]) -> VoxelWorld {
    let mut world = floor_world();
    for (i, &cell) in cells.iter().enumerate() {
        let i = i32::try_from(i).unwrap();
        let pos = BlockPos::new(i % 8 - 4, i / 64, (i / 8) % 8 - 4);
        let name = blocks[usize::from(cell) % blocks.len()];
        world.set_block(pos, id(name));
    }
    world
}

fn any_input() -> impl Strategy<Value = MoveInput> {
    (any::<u16>(), any::<u8>()).prop_map(|(yaw, buttons)| input(yaw, buttons & !(MoveInput::FLY)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever the blocks and the inputs: a tick that starts outside every box ends outside
    /// every box, and no tick rises more than the step height.
    #[test]
    fn no_tick_ends_inside_a_box_or_rises_past_a_step(
        cells in prop::collection::vec(0..7u8, 128),
        inputs in prop::collection::vec(any_input(), 40),
    ) {
        let world = little_world(&MIXED, &cells);
        // Dropped from above everything (rows 0 and 1 reach y = 2 at most).
        let mut s = standing_at(2 * U);
        s.movement.on_ground = false;
        for input in inputs {
            let before = s;
            step_player(&mut s, &BodyMotion::DEFAULT, input, &world, &REGISTRY);
            let inside = |state: &PlayerState| {
                overlaps_solid(&world, &REGISTRY, player_aabb(state.pos))
            };
            if !inside(&before) {
                prop_assert!(!inside(&s), "{before:?} -> {s:?}");
            }
            prop_assert!(s.pos.y - before.pos.y <= STEP_HEIGHT);
        }
    }

    /// In a world of full cubes no box top lies within the step height of a floor: every tick
    /// is exactly what it was without step-up.
    #[test]
    fn full_cubes_move_exactly_as_without_step_up(
        cells in prop::collection::vec(0..2u8, 128),
        inputs in prop::collection::vec(any_input(), 40),
    ) {
        let world = little_world(&MIXED[..2], &cells);
        let mut stepped = standing_at(2 * U);
        stepped.movement.on_ground = false;
        let mut plain = stepped;
        for input in inputs {
            step_player(&mut stepped, &BodyMotion::DEFAULT, input, &world, &REGISTRY);
            step_player(&mut plain, &NO_STEPS, input, &world, &REGISTRY);
            prop_assert_eq!(stepped, plain);
        }
    }
}

/// Walks forward (−Z) for `ticks` and returns, per tick, whether the walker was on the ground.
fn grounded_while_walking(state: &mut PlayerState, world: &VoxelWorld, ticks: usize) -> Vec<bool> {
    (0..ticks)
        .map(|_| {
            step_player(
                state,
                &BodyMotion::DEFAULT,
                input(0, MoveInput::FORWARD),
                world,
                &REGISTRY,
            );
            state.movement.on_ground
        })
        .collect()
}

/// Ground snap (ADR 0008 amendment of 2026-12-19, step S2): walking off a slab onto the floor,
/// or down stairs, the walker follows the ground: never a tick in the air.
#[test]
fn walking_down_a_slab_or_stairs_follows_the_ground() {
    // Standing on slabs that end at z = -1 (the floor beyond, half a block down).
    let mut world = floor_world();
    for z in -1..=4 {
        row(&mut world, "mossholm:slab", 0, z);
    }
    let mut s = standing_at(HALF);
    s.pos.z = 2 * U;
    let grounded = grounded_while_walking(&mut s, &world, 40);
    assert_eq!(s.pos.y, 0, "down on the floor");
    assert!(s.pos.z < -2 * U, "walked on: {}", s.pos.z);
    assert!(grounded.iter().all(|&on| on), "{grounded:?}");

    // Down stairs (facing north: the upper step toward +Z, where the walker comes from), from
    // a floor one block up.
    let mut world = floor_world();
    strip(&mut world, "mossholm:stone", 0, 9);
    for z in 0..=9 {
        world.set_block(BlockPos::new(0, 0, z), id("mossholm:stone"));
    }
    row(
        &mut world,
        "mossholm:stairs[facing=north,half=bottom]",
        0,
        -1,
    );
    let mut s = standing_at(U);
    s.pos.z = 2 * U;
    let grounded = grounded_while_walking(&mut s, &world, 60);
    assert_eq!(s.pos.y, 0, "down on the floor");
    assert!(grounded.iter().all(|&on| on), "{grounded:?}");
}

/// No snap past the step height (a full block's drop is a fall), on a jump, or flying.
#[test]
fn a_drop_a_jump_or_a_flight_is_never_snapped() {
    // A block's edge: some ticks in the air.
    let mut world = floor_world();
    strip(&mut world, "mossholm:stone", 0, 9);
    let mut s = standing_at(U);
    s.pos.z = 2 * U;
    let grounded = grounded_while_walking(&mut s, &world, 40);
    assert_eq!(s.pos.y, 0);
    assert!(grounded.iter().any(|&on| !on), "fell from a block");

    // Jumping at a slab's edge: the jump rises, not snapped.
    let mut world = floor_world();
    for z in -1..=4 {
        row(&mut world, "mossholm:slab", 0, z);
    }
    let mut s = standing_at(HALF);
    s.pos.z = -U + PLAYER_HALF_WIDTH + 10; // a step from the edge
    s.vel.z = -300;
    step_player(
        &mut s,
        &BodyMotion::DEFAULT,
        input(0, MoveInput::FORWARD | MoveInput::JUMP),
        &world,
        &REGISTRY,
    );
    assert_eq!(s.pos.y, HALF + JUMP_VELOCITY);

    // Flying level off the slab's edge: stays level.
    let mut s = standing_at(HALF);
    s.abilities.fly = true;
    s.pos.z = -U + PLAYER_HALF_WIDTH + 10;
    for _ in 0..20 {
        step_player(
            &mut s,
            &BodyMotion::DEFAULT,
            input(0, MoveInput::FORWARD | MoveInput::FLY),
            &world,
            &REGISTRY,
        );
    }
    assert_eq!(s.pos.y, HALF);
}

/// Review of S1-S2: a falling player is never snapped (only one that stood on the ground), even
/// within a step of a slab; and a fence beside a step that the move never crosses refuses
/// nothing.
#[test]
fn a_fall_is_never_snapped_and_a_fence_off_the_path_refuses_no_step() {
    let mut world = floor_world();
    strip(&mut world, "mossholm:slab", 0, 2);
    let mut falling = standing_at(HALF + HALF / 2);
    falling.movement.on_ground = false;
    falling.movement.coyote_ticks = COYOTE_TICKS;
    falling.vel.y = -300;
    let mut plain = falling;
    step_player(
        &mut falling,
        &BodyMotion::DEFAULT,
        input(0, MoveInput::FORWARD),
        &world,
        &REGISTRY,
    );
    step_player(
        &mut plain,
        &NO_STEPS,
        input(0, MoveInput::FORWARD),
        &world,
        &REGISTRY,
    );
    assert_eq!(falling, plain, "a fall goes on as without the snap");

    // A walker on a slab (feet at half a block) moving mostly north, a little east, against a
    // stone (its top half a block up: a step); a fence east of it, whose post the move east
    // would meet only before the move north. Each leg is clear of the post: a step.
    let mut world = floor_world();
    world.set_block(BlockPos::new(0, 0, 0), id("mossholm:slab"));
    world.set_block(BlockPos::new(1, 0, 0), id("mossholm:fence"));
    row(&mut world, "mossholm:stone", 0, -1);
    let start = player_aabb(SubBlockPos::new(4303, HALF, PLAYER_HALF_WIDTH));
    let delta = SubBlockPos::new(300, 0, -1000);
    let plain = crate::move_aabb(&world, &REGISTRY, start, delta, crate::Collide::Blocks);
    assert!(plain.hit_x && plain.hit_z, "{plain:?}");
    let step = crate::step_up(&world, &REGISTRY, start, delta, &plain, STEP_HEIGHT);
    assert_eq!(
        step.map(|step| step.moved),
        Some(SubBlockPos::new(300, HALF, -1000))
    );
}
