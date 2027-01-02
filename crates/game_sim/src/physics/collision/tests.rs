use game_voxel::{BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

use super::*;
use crate::test_app::{FLOWER, STONE, UNKNOWN, test_registry};
use crate::{PLAYER_HALF_WIDTH, PLAYER_HEIGHT, TERMINAL_FALL_SPEED, player_aabb};

const U: i32 = SUB_BLOCK_UNITS;

/// `move_aabb` with the test registry.
fn move_aabb(world: &VoxelWorld, aabb: Aabb, delta: SubBlockPos) -> MoveResult {
    super::move_aabb(world, test_registry(), aabb, delta, super::Collide::Blocks)
}

/// Air world with chunks `-1..=0` loaded on every axis (64³ blocks around the origin).
fn air_world() -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    world
}

/// `air_world` with a stone floor whose top face is `y = 0` (blocks at y = -1).
fn floor_world() -> VoxelWorld {
    let mut world = air_world();
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), STONE);
        }
    }
    world
}

fn feet(x: i32, y: i32, z: i32) -> SubBlockPos {
    SubBlockPos::new(x, y, z)
}

#[test]
fn falls_exactly_onto_the_floor() {
    let world = floor_world();
    let start = feet(U / 2, U / 3, U / 2);
    let r = move_aabb(&world, player_aabb(start), feet(0, -U, 0));
    assert!(r.hit_y && !r.hit_x && !r.hit_z && !r.frozen);
    assert_eq!(r.moved, feet(0, -U / 3, 0), "feet end exactly on y = 0");

    // Standing on the floor: gravity is clamped to 0 and still reports the contact.
    let r = move_aabb(&world, player_aabb(feet(U / 2, 0, U / 2)), feet(0, -126, 0));
    assert!(r.hit_y);
    assert_eq!(r.moved, feet(0, 0, 0));
}

#[test]
fn standing_exactly_on_a_face_does_not_read_the_row_above() {
    // The top of the box lies exactly on a block boundary: the block right above it must
    // not block a horizontal move ((max - 1) >> 12 rule).
    let mut world = floor_world();
    let height_blocks = (PLAYER_HEIGHT + U - 1) / U;
    world.set_block(BlockPos::new(1, height_blocks, 0), STONE);
    let aabb = Aabb {
        min: feet(0, 0, 0),
        max: feet(U, height_blocks * U, U),
    };
    let r = move_aabb(&world, aabb, feet(U / 2, 0, 0));
    assert!(!r.hit_x);
    assert_eq!(r.moved.x, U / 2);
}

#[test]
fn slides_along_a_wall() {
    let mut world = floor_world();
    // Wall: plane x = 2 (blocks at x = 2), two blocks high, along z.
    for z in -10..10 {
        for y in 0..2 {
            world.set_block(BlockPos::new(2, y, z), STONE);
        }
    }
    let start = feet(2 * U - PLAYER_HALF_WIDTH - 100, 0, 0);
    let r = move_aabb(&world, player_aabb(start), feet(300, -126, 400));
    assert!(r.hit_x && r.hit_y && !r.hit_z);
    assert_eq!(
        r.moved,
        feet(100, 0, 400),
        "x stops on the face, z keeps going"
    );
}

#[test]
fn corner_stops_both_axes() {
    let mut world = floor_world();
    for i in -5..=5 {
        world.set_block(BlockPos::new(2, 0, i), STONE); // wall x = 2
        world.set_block(BlockPos::new(i, 0, 2), STONE); // wall z = 2
    }
    let start = feet(
        2 * U - PLAYER_HALF_WIDTH - 50,
        0,
        2 * U - PLAYER_HALF_WIDTH - 70,
    );
    let r = move_aabb(&world, player_aabb(start), feet(500, 0, 400));
    assert!(r.hit_x && r.hit_z);
    assert_eq!(r.moved, feet(50, 0, 70));
}

#[test]
fn diagonal_past_a_corner_keeps_the_dominant_axis() {
    // A single block at the diagonal: only resolved by the axis order.
    let mut world = air_world();
    world.set_block(BlockPos::new(1, 0, 1), STONE);
    // Box [0, U) on x and z, just short of block (1, 0, 1) on both axes.
    let aabb = Aabb {
        min: feet(0, 0, 0),
        max: feet(U, U, U),
    };
    // X dominant: X moves freely first (the box does not overlap z = 1 yet), then Z hits.
    let r = move_aabb(&world, aabb, feet(200, 0, 100));
    assert_eq!((r.hit_x, r.hit_z), (false, true));
    assert_eq!(r.moved, feet(200, 0, 0));
    // Z dominant: the reverse.
    let r = move_aabb(&world, aabb, feet(100, 0, 200));
    assert_eq!((r.hit_x, r.hit_z), (true, false));
    assert_eq!(r.moved, feet(0, 0, 200));
}

#[test]
fn ceiling_stops_a_jump() {
    let mut world = floor_world();
    world.set_block(BlockPos::new(0, 2, 0), STONE); // ceiling face at y = 2
    let r = move_aabb(&world, player_aabb(feet(U / 2, 0, U / 2)), feet(0, 1138, 0));
    assert!(r.hit_y);
    assert_eq!(r.moved.y, 2 * U - PLAYER_HEIGHT);
}

#[test]
fn no_tunneling_at_terminal_velocity() {
    let mut world = air_world();
    // A single thin layer of blocks at y = -20, far below.
    for z in -2..2 {
        for x in -2..2 {
            world.set_block(BlockPos::new(x, -20, z), STONE);
        }
    }
    let mut pos = feet(U / 2, 0, U / 2);
    for _ in 0..100 {
        let r = move_aabb(&world, player_aabb(pos), feet(0, -TERMINAL_FALL_SPEED, 0));
        pos.y += r.moved.y;
    }
    assert_eq!(pos.y, -19 * U, "landed on top of the layer");

    // Even a 10-block delta in one call cannot cross it.
    let r = move_aabb(
        &world,
        player_aabb(feet(U / 2, -15 * U, U / 2)),
        feet(0, -10 * U, 0),
    );
    assert_eq!(r.moved.y, -4 * U);
}

#[test]
fn crosses_a_chunk_border_in_negative_coordinates() {
    let mut world = floor_world();
    // Walk west from chunk 0 into chunk -1 (x = -1 is its last block, x = -32 its first,
    // where the wall stands): block lookups must floor, not truncate, negative coordinates.
    for y in 0..2 {
        world.set_block(BlockPos::new(-32, y, 0), STONE);
    }
    let mut pos = feet(U / 2, 0, U / 2);
    let mut last = MoveResult::default();
    for _ in 0..300 {
        last = move_aabb(&world, player_aabb(pos), feet(-600, -126, 0));
        assert!(!last.frozen && last.hit_y);
        pos = SubBlockPos::new(pos.x + last.moved.x, pos.y, pos.z);
    }
    assert!(last.hit_x);
    assert_eq!(
        pos.x,
        -31 * U + PLAYER_HALF_WIDTH,
        "stopped against the wall face"
    );
    assert_eq!(pos.y, 0, "never fell through the floor at the border");
}

/// Outside the world is a wall, not an unknown cell: its chunks never load, so a freeze
/// there would last forever (ADR 0026 amendment).
#[test]
fn the_world_ceiling_is_solid_not_unknown() {
    let top = game_voxel::WORLD_MAX_Y;
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, top / 32 - 1, 0), ChunkStorage::default());
    let head_room = U / 2;
    let r = move_aabb(
        &world,
        player_aabb(feet(U / 2, top * U - PLAYER_HEIGHT - head_room, U / 2)),
        feet(0, 2 * U, 0),
    );
    assert!(!r.frozen && r.hit_y, "{r:?}");
    assert_eq!(r.moved, feet(0, head_room, 0));
}

/// So is what lies past the edge of a land that ends before the world does, though its chunks may be loaded: a wall on both
/// sides of the origin, for a body that flies through blocks too.
#[test]
fn the_edge_of_a_land_is_a_wall() {
    let mut world = air_world();
    world.insert_chunk(ChunkPos::new(1, 0, 0), ChunkStorage::default());
    world.insert_chunk(ChunkPos::new(-2, 0, 0), ChunkStorage::default());
    world.set_edge(game_voxel::LandEdge::at(1).unwrap());
    let from = feet(31 * U, U, U / 2);
    for collide in [Collide::Blocks, Collide::BorderOnly] {
        let aabb = player_aabb(from);
        let r = super::move_aabb(&world, test_registry(), aabb, feet(3 * U, 0, 0), collide);
        assert!(!r.frozen && r.hit_x, "{r:?}");
        assert_eq!(r.moved, feet(U - PLAYER_HALF_WIDTH, 0, 0));
    }
    let r = move_aabb(
        &world,
        player_aabb(feet(-31 * U, U, U / 2)),
        feet(-3 * U, 0, 0),
    );
    assert_eq!(r.moved, feet(PLAYER_HALF_WIDTH - U, 0, 0));
    assert!(overlaps_solid(
        &world,
        test_registry(),
        player_aabb(feet(33 * U, U, U / 2))
    ));
}

#[test]
fn freezes_when_a_swept_cell_is_unknown() {
    let mut world = floor_world();
    world.remove_chunk(ChunkPos::new(0, -1, 0));
    // Standing in chunk (0, 0, 0): the gravity probe reaches the floor row in chunk y = -1.
    let r = move_aabb(
        &world,
        player_aabb(feet(U / 2, 0, U / 2)),
        feet(300, -126, 0),
    );
    assert_eq!(
        r,
        MoveResult {
            frozen: true,
            ..MoveResult::default()
        }
    );

    // High enough in the air, the swept region stays loaded: the box moves.
    let r = move_aabb(
        &world,
        player_aabb(feet(U / 2, U, U / 2)),
        feet(300, -126, 0),
    );
    assert!(!r.frozen);
    assert_eq!(r.moved, feet(300, -126, 0));
}

#[test]
fn leaves_a_block_it_already_overlaps() {
    let mut world = floor_world();
    world.set_block(BlockPos::new(0, 0, 0), STONE);
    let aabb = Aabb::block(BlockPos::new(0, 0, 0));
    let r = move_aabb(&world, aabb, feet(300, 0, 0));
    assert!(!r.hit_x);
    assert_eq!(r.moved.x, 300);
}

#[test]
fn only_solid_blocks_collide_and_unknown_ids_are_solid() {
    let start = feet(U / 2, U / 3, U / 2);
    for (block, solid) in [(STONE, true), (UNKNOWN, true), (FLOWER, false)] {
        let mut world = air_world();
        world.set_block(BlockPos::new(0, -1, 0), block);
        let r = move_aabb(&world, player_aabb(start), feet(0, -U, 0));
        assert_eq!(r.hit_y, solid, "{block:?}");
    }
}

/// `overlaps_solid` (noclip's "stay inside" rule): strict overlap only, so a box resting on
/// a floor or against a wall overlaps nothing; an unloaded or outside cell is occupied.
#[test]
fn overlaps_solid_counts_strict_overlaps_and_unknown_cells() {
    let world = floor_world();
    let overlaps =
        |feet: SubBlockPos| super::overlaps_solid(&world, test_registry(), player_aabb(feet));
    assert!(!overlaps(feet(U / 2, 0, U / 2)), "resting on the floor");
    assert!(overlaps(feet(U / 2, -1, U / 2)), "one unit into the floor");
    let mut walled = floor_world();
    walled.set_block(BlockPos::new(2, 0, 0), STONE);
    let against = feet(2 * U - PLAYER_HALF_WIDTH, 0, U / 2);
    assert!(
        !super::overlaps_solid(&walled, test_registry(), player_aabb(against)),
        "against the wall"
    );
    let into = feet(against.x + 1, 0, U / 2);
    assert!(
        super::overlaps_solid(&walled, test_registry(), player_aabb(into)),
        "into the wall"
    );
    // A non-solid block is no obstacle.
    walled.set_block(BlockPos::new(0, 0, 0), FLOWER);
    assert!(!super::overlaps_solid(
        &walled,
        test_registry(),
        player_aabb(feet(U / 2, 0, U / 2))
    ));
    // Unknown: a chunk not loaded; outside: beyond the world's top.
    let mut holed = floor_world();
    holed.remove_chunk(ChunkPos::new(0, 0, 0));
    assert!(super::overlaps_solid(
        &holed,
        test_registry(),
        player_aabb(feet(U / 2, U, U / 2))
    ));
    let top = game_voxel::WORLD_MAX_Y * U - PLAYER_HEIGHT + 1;
    assert!(super::overlaps_solid(
        &air_world(),
        test_registry(),
        player_aabb(feet(0, top, 0))
    ));
}

mod shapes;
