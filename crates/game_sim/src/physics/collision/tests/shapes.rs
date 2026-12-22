//! Collision against block shapes (step B3-3, ADR 0034): slabs, stairs, a fence's post rising
//! past its cell, blocks without collision; and a proptest that no move ever ends inside a
//! box.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};
use proptest::prelude::*;

use super::super::{Collide, MoveResult, move_aabb, overlaps_solid};
use crate::{VoxelWorld, player_aabb};
use game_voxel::{Aabb, SubBlockPos};

const U: i32 = SUB_BLOCK_UNITS;
const HALF: i32 = U / 2;

/// Air, stone, a slab, stairs, stairs forming corners, a fence post (1.5 blocks high, 4
/// sixteenths wide) and a plant.
fn registry() -> BlockRegistry {
    game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "corner_stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, corners, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            (
                "fence.ron",
                "(opaque: false, color: (2, 2, 2), \
                 components: [shape(collision: boxes([(6, 0, 6, 10, 24, 10)]), \
                 selection: boxes([(6, 0, 6, 10, 16, 10)]))])",
            ),
            (
                "plant.ron",
                "(solid: false, opaque: false, color: (0, 9, 0))",
            ),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), half, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
            (
                "stone_slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
        ],
    )
    .unwrap()
}

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    registry
        .resolve_name(name)
        .and_then(|key| registry.id_of(&key))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// Chunks `-1..=0` loaded on every axis, a stone floor whose top is y = 0.
fn floor_world(registry: &BlockRegistry) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    let stone = id(registry, "mossholm:stone");
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), stone);
        }
    }
    world
}

fn sweep(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    delta: SubBlockPos,
) -> MoveResult {
    move_aabb(world, registry, aabb, delta, Collide::Blocks)
}

#[test]
fn a_player_lands_on_a_slab_at_half_height_and_walks_on_slabs() {
    let registry = registry();
    let mut world = floor_world(&registry);
    let slab = id(&registry, "mossholm:slab");
    for x in 0..3 {
        world.set_block(BlockPos::new(x, 0, 0), slab);
    }
    let start = SubBlockPos::new(HALF, U, HALF);
    let fall = sweep(
        &world,
        &registry,
        player_aabb(start),
        SubBlockPos::new(0, -U, 0),
    );
    assert!(fall.hit_y);
    assert_eq!(
        fall.moved.y, -HALF,
        "feet on the slab's top, half a block up"
    );
    // On the slabs' tops: walking along them is free.
    let on_top = SubBlockPos::new(HALF, HALF, HALF);
    let walk = sweep(
        &world,
        &registry,
        player_aabb(on_top),
        SubBlockPos::new(U, 0, 0),
    );
    assert!(!walk.hit_x);
    assert_eq!(walk.moved.x, U);
    // From the ground beside it, the slab's side stops the feet (step-up is deferred, ADR 0008).
    let beside = SubBlockPos::new(-HALF, 0, HALF);
    let into = sweep(
        &world,
        &registry,
        player_aabb(beside),
        SubBlockPos::new(U, 0, 0),
    );
    assert!(into.hit_x);
}

#[test]
fn a_small_box_passes_through_a_slabs_empty_half() {
    let registry = registry();
    let mut world = floor_world(&registry);
    world.set_block(BlockPos::new(1, 0, 0), id(&registry, "mossholm:slab"));
    let low = |y: i32| Aabb {
        min: SubBlockPos::new(0, y, U / 4),
        max: SubBlockPos::new(U / 2, y + U / 4, U * 3 / 4),
    };
    let over = sweep(
        &world,
        &registry,
        low(HALF + 100),
        SubBlockPos::new(2 * U, 0, 0),
    );
    assert!(!over.hit_x, "above the half: free");
    let under = sweep(&world, &registry, low(100), SubBlockPos::new(2 * U, 0, 0));
    assert!(under.hit_x, "within the half: stopped");
    assert_eq!(under.moved.x, U / 2, "at the slab's side");
}

#[test]
fn stairs_stop_at_their_upper_step_only_where_it_is() {
    let registry = registry();
    let mut world = floor_world(&registry);
    // Facing north (unturned): the upper step is at the back, high z.
    world.set_block(
        BlockPos::new(0, 0, 0),
        id(&registry, "mossholm:stairs[facing=north,half=bottom]"),
    );
    // Standing on the lower step (y 0.5), 200 units in front of the upper step (z = 0.5),
    // walking back into it.
    let front = SubBlockPos::new(HALF, HALF, HALF - crate::PLAYER_HALF_WIDTH - 200);
    let back = sweep(
        &world,
        &registry,
        player_aabb(front),
        SubBlockPos::new(0, 0, U),
    );
    assert!(back.hit_z);
    assert_eq!(back.moved.z, 200, "stopped at the upper step's front");
    // Falling on the upper step lands a block up.
    let above = SubBlockPos::new(HALF, 2 * U, U * 3 / 4);
    let fall = sweep(
        &world,
        &registry,
        player_aabb(above),
        SubBlockPos::new(0, -2 * U, 0),
    );
    assert_eq!(fall.moved.y, -U, "feet on the upper step, y = 1");
}

#[test]
fn a_fence_post_rises_into_the_cell_above_its_own() {
    let registry = registry();
    let mut world = floor_world(&registry);
    let stone = id(&registry, "mossholm:stone");
    world.set_block(BlockPos::new(1, 0, 0), id(&registry, "mossholm:fence"));
    world.set_block(BlockPos::new(0, 0, 0), stone);
    // On the stone beside it (feet at y = 1): the post's top half block still stops the walk.
    let on_stone = SubBlockPos::new(HALF, U, HALF);
    let walk = sweep(
        &world,
        &registry,
        player_aabb(on_stone),
        SubBlockPos::new(U, 0, 0),
    );
    assert!(walk.hit_x, "the post rises to y = 1.5");
    // Falling on it lands on its top, a block and a half up.
    let above = SubBlockPos::new(U + HALF, 3 * U, HALF);
    let fall = sweep(
        &world,
        &registry,
        player_aabb(above),
        SubBlockPos::new(0, -3 * U, 0),
    );
    assert_eq!(fall.moved.y, -(3 * U - (U + HALF)), "feet at y = 1.5");
    assert!(overlaps_solid(
        &world,
        &registry,
        player_aabb(SubBlockPos::new(U + HALF, U, HALF))
    ));
    // Above its reach, nothing.
    assert!(!overlaps_solid(
        &world,
        &registry,
        player_aabb(SubBlockPos::new(U + HALF, U + HALF, HALF))
    ));
}

#[test]
fn a_block_without_collision_stops_nothing_and_overlaps_nothing() {
    let registry = registry();
    let mut world = floor_world(&registry);
    world.set_block(BlockPos::new(1, 0, 0), id(&registry, "mossholm:plant"));
    let start = SubBlockPos::new(HALF, 0, HALF);
    let walk = sweep(
        &world,
        &registry,
        player_aabb(start),
        SubBlockPos::new(U, 0, 0),
    );
    assert!(!walk.hit_x);
    assert!(!overlaps_solid(
        &world,
        &registry,
        player_aabb(SubBlockPos::new(U + HALF, 0, HALF))
    ));
}

/// The shapes a cell may hold in the proptest.
fn any_block() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "mossholm:air",
        "mossholm:stone",
        "mossholm:slab",
        "mossholm:slab[half_cell=top]",
        "mossholm:stairs[facing=east,half=bottom]",
        "mossholm:stairs[facing=south,half=top]",
        "mossholm:fence",
        "mossholm:plant",
    ])
}

/// Whether `aabb` strictly overlaps one of the collision boxes of the cells around it.
fn inside_a_box(world: &VoxelWorld, registry: &BlockRegistry, aabb: Aabb) -> bool {
    overlaps_solid(world, registry, aabb)
}

proptest! {
    /// Whatever the shapes and the move, a box that starts clear of every box ends clear of
    /// every box, never moves farther than asked, and only in the direction asked.
    #[test]
    fn no_move_ends_inside_a_box(
        cells in prop::collection::vec(((-2_i32..3, 0_i32..3, -2_i32..3), any_block()), 0..24),
        start in (-U..2 * U, 0..2 * U, -U..2 * U),
        delta in (-2 * U..2 * U, -2 * U..2 * U, -2 * U..2 * U),
    ) {
        let registry = registry();
        let mut world = floor_world(&registry);
        for ((x, y, z), name) in cells {
            world.set_block(BlockPos::new(x, y, z), id(&registry, name));
        }
        let aabb = Aabb {
            min: SubBlockPos::new(start.0, start.1, start.2),
            max: SubBlockPos::new(start.0 + U / 2, start.1 + U, start.2 + U / 2),
        };
        prop_assume!(!inside_a_box(&world, &registry, aabb));
        let delta = SubBlockPos::new(delta.0, delta.1, delta.2);
        let result = sweep(&world, &registry, aabb, delta);
        prop_assert!(!result.frozen);
        for (moved, asked) in [
            (result.moved.x, delta.x),
            (result.moved.y, delta.y),
            (result.moved.z, delta.z),
        ] {
            prop_assert!(moved.abs() <= asked.abs() && moved * asked >= 0, "{} of {}", moved, asked);
        }
        prop_assert!(!inside_a_box(&world, &registry, aabb.translated(result.moved)));
    }
}

/// Review of B3-3: a cell under the swept region within a rising box's reach is read too, and
/// an unknown one is never air: a step sideways freezes, a move straight up does not need it.
#[test]
fn an_unknown_cell_within_a_rising_boxs_reach_freezes_sideways_moves() {
    let registry = registry();
    let mut world = floor_world(&registry);
    world.remove_chunk(ChunkPos::new(0, -1, 0));
    // Feet 1000 units above y = 0: within half a block of the unloaded row below.
    let aabb = player_aabb(SubBlockPos::new(HALF, 1000, HALF));
    assert!(sweep(&world, &registry, aabb, SubBlockPos::new(300, 0, 0)).frozen);
    assert!(sweep(&world, &registry, aabb, SubBlockPos::new(0, -300, 0)).frozen);
    let up = sweep(&world, &registry, aabb, SubBlockPos::new(0, 300, 0));
    assert!(!up.frozen);
    assert_eq!(up.moved.y, 300);
    assert!(
        overlaps_solid(&world, &registry, aabb),
        "unknown is occupied"
    );
    // Higher than the reach: the row below is not read.
    let high = player_aabb(SubBlockPos::new(HALF, U - 100, HALF));
    assert!(!sweep(&world, &registry, high, SubBlockPos::new(300, 0, 0)).frozen);
    assert!(!overlaps_solid(&world, &registry, high));
}

/// Step B3-6b: stairs forming corners collide as the corner their neighbours make. A stair
/// facing north with one facing east behind it is an outer corner on its left: its upper step
/// is only the back left quarter, so a player falling on the back right lands on the lower
/// step; without that neighbour it lands on the upper step.
#[test]
fn stairs_collide_as_the_corner_their_neighbours_make() {
    let registry = registry();
    let north = id(
        &registry,
        "mossholm:corner_stairs[facing=north,half=bottom]",
    );
    let east = id(&registry, "mossholm:corner_stairs[facing=east,half=bottom]");
    // Over the back right quarter, clear of the left half.
    let above = SubBlockPos::new(HALF + crate::PLAYER_HALF_WIDTH + 100, 2 * U, U * 3 / 4);
    let fall = |world: &VoxelWorld| {
        sweep(
            world,
            &registry,
            player_aabb(above),
            SubBlockPos::new(0, -2 * U, 0),
        )
        .moved
        .y
    };
    let mut world = floor_world(&registry);
    world.set_block(BlockPos::new(0, 0, 0), north);
    assert_eq!(fall(&world), -U, "straight: feet on the upper step");
    world.set_block(BlockPos::new(0, 0, 1), east);
    assert_eq!(
        fall(&world),
        -(2 * U - HALF),
        "outer corner: feet on the lower step"
    );
    // The same rule the server places a returning player with.
    let feet = SubBlockPos::new(HALF + crate::PLAYER_HALF_WIDTH + 100, U * 3 / 4, U * 3 / 4);
    assert!(!crate::overlaps_solid(&world, &registry, player_aabb(feet)));
    world.set_block(BlockPos::new(0, 0, 1), id(&registry, "mossholm:stone"));
    assert!(crate::overlaps_solid(&world, &registry, player_aabb(feet)));
}

/// Step M2: a mixed cell (a slab below, a slab of another material above) collides with both
/// parts: a player falling on it lands on its top, a block up, where the lower slab alone
/// leaves it at half height.
#[test]
fn a_mixed_cell_collides_with_both_parts() {
    let registry = registry();
    let lower = id(&registry, "mossholm:slab[half_cell=bottom]");
    let upper = id(&registry, "mossholm:stone_slab[half_cell=top]");
    let cell = registry.normalize_cell(lower, upper).unwrap();
    assert!(cell.is_mixed());
    let above = SubBlockPos::new(HALF, 2 * U, HALF);
    let fall = |world: &VoxelWorld| {
        sweep(
            world,
            &registry,
            player_aabb(above),
            SubBlockPos::new(0, -2 * U, 0),
        )
        .moved
        .y
    };
    let mut world = floor_world(&registry);
    world.set_block(BlockPos::new(0, 0, 0), lower);
    assert_eq!(fall(&world), -(2 * U - HALF), "the lower slab alone");
    world.set_cell(BlockPos::new(0, 0, 0), cell);
    assert_eq!(fall(&world), -U, "both halves");
    // The same rule the server places a returning player with.
    let inside = SubBlockPos::new(HALF, U * 3 / 4, HALF);
    assert!(crate::overlaps_solid(
        &world,
        &registry,
        player_aabb(inside)
    ));
}
