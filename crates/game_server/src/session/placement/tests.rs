//! Placement of a returning player on a small hand-built world: free where saved, lifted out
//! of blocks placed since, stuck past the rise allowed, unknown while a chunk is missing, and
//! outside the world.

use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, WORLD_MAX_Y};

use super::*;

const U: i32 = SUB_BLOCK_UNITS;

/// The core blocks; stone is solid.
fn registry() -> (BlockRegistry, BlockId) {
    let registry = game_content::load_core_pack(
        game_content::test_support::CORE_DIR,
        game_content::test_support::CORE_MANIFEST,
        game_content::test_support::CORE_BLOCK_FILES,
    )
    .unwrap();
    let stone = registry.id_of("core:stone").unwrap();
    (registry, stone)
}

/// Chunks (0, 0, 0) and (0, 1, 0), all air, with stone in column (4, 4) from y = 0 up to
/// `stone_top` (exclusive): blocks placed where a player was saved.
fn world(stone: BlockId, stone_top: i32) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in 0..2 {
        world.insert_chunk(ChunkPos::new(0, y, 0), ChunkStorage::default());
    }
    for y in 0..stone_top {
        world.set_block(BlockPos::new(4, y, 4), stone);
    }
    world
}

/// Feet in the middle of block column (4, 4), at block height `y`.
fn feet(y: i32) -> SubBlockPos {
    SubBlockPos::new(4 * U + U / 2, y * U, 4 * U + U / 2)
}

#[test]
fn a_free_saved_position_fits() {
    let (registry, stone) = registry();
    assert_eq!(
        place(&world(stone, 0), &registry, |_| false, feet(10), 16),
        Placement::Fits
    );
}

/// Blocks placed where the player was saved (here blocks 0 to 9 of its column) lift it to
/// the first free place, block 10.
#[test]
fn blocks_placed_since_the_save_lift_the_player_out() {
    let (registry, stone) = registry();
    assert_eq!(
        place(&world(stone, 10), &registry, |_| false, feet(3), 16),
        Placement::Lifted(feet(10))
    );
}

#[test]
fn past_the_rise_allowed_the_player_is_stuck() {
    let (registry, stone) = registry();
    let world = world(stone, 10);
    assert_eq!(
        place(&world, &registry, |_| false, feet(3), 6),
        Placement::Stuck
    );
    assert_eq!(
        place(&world, &registry, |_| false, feet(3), 0),
        Placement::Stuck
    );
    assert_eq!(
        place(&world, &registry, |_| false, feet(3), 7),
        Placement::Lifted(feet(10))
    );
}

/// A cell in a chunk not loaded yet: decided later, never read as air.
#[test]
fn a_missing_chunk_leaves_the_placement_unknown() {
    let (registry, stone) = registry();
    let mut world = world(stone, 0);
    assert_eq!(
        place(&world, &registry, |_| false, feet(31), 16),
        Placement::Fits
    );
    world.remove_chunk(ChunkPos::new(0, 1, 0));
    // The box (≈1.8 blocks) from y = 31 reaches into chunk (0, 1, 0).
    assert_eq!(
        place(&world, &registry, |_| false, feet(31), 16),
        Placement::Unknown
    );
    // Lifting into the missing chunk is unknown too.
    let blocked = {
        let mut w = world.clone();
        for y in 0..32 {
            w.set_block(BlockPos::new(4, y, 4), stone);
        }
        w
    };
    assert_eq!(
        place(&blocked, &registry, |_| false, feet(20), 16),
        Placement::Unknown
    );
}

#[test]
fn a_position_outside_the_world_is_out_of_it() {
    let (registry, stone) = registry();
    let world = world(stone, 0);
    let above = SubBlockPos::new(feet(0).x, WORLD_MAX_Y * U, feet(0).z);
    assert_eq!(
        place(&world, &registry, |_| false, above, 16),
        Placement::OutOfWorld
    );
    assert!(!in_world(above));
    // The ends of `i32`: refused, never an overflow.
    for extreme in [i32::MIN, i32::MAX] {
        let far = SubBlockPos::new(extreme, extreme, extreme);
        assert!(!in_world(far));
        assert_eq!(
            place(&world, &registry, |_| false, far, 16),
            Placement::OutOfWorld
        );
    }
    assert!(in_world(feet(10)));
}

/// A chunk the server will never have (quarantined, failed generation) is solid: the player
/// is lifted past it if it can, else stuck (and sent to the spawn point), never left waiting.
#[test]
fn a_chunk_that_will_never_load_counts_as_solid() {
    let (registry, stone) = registry();
    let mut world = world(stone, 0);
    world.remove_chunk(ChunkPos::new(0, 1, 0));
    let missing = |chunk: ChunkPos| chunk == ChunkPos::new(0, 1, 0);
    // The box from y = 31 reaches into the missing chunk: solid, and so is everything above
    // up to the rise allowed (the whole chunk): stuck.
    assert_eq!(
        place(&world, &registry, missing, feet(31), 16),
        Placement::Stuck
    );
    // Without it known as missing, it waits.
    assert_eq!(
        place(&world, &registry, |_| false, feet(31), 16),
        Placement::Unknown
    );
}

/// The rise stops at the world's top, and a huge rise from code is bounded.
#[test]
fn lifting_stops_at_the_top_of_the_world_and_is_bounded() {
    let (registry, stone) = registry();
    let world = world(stone, 0);
    let near_top = SubBlockPos::new(feet(0).x, (WORLD_MAX_Y - 2) * U, feet(0).z);
    // Unloaded up there (chunks (0, 0..2, 0) only): unknown, decided later.
    assert_eq!(
        place(&world, &registry, |_| false, near_top, u32::MAX),
        Placement::Unknown
    );
    // Missing up there: solid up to the top, then stuck, after at most 65 candidates.
    assert_eq!(
        place(&world, &registry, |_| true, near_top, u32::MAX),
        Placement::Stuck
    );
}
