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
    let stone = registry.id_of("mossholm:stone").unwrap();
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

/// Step D5-8c: a player restored noclipping is never lifted (blocks are where it may be),
/// waits for its own box's chunks, and goes to the spawn point (`Stuck`) next to a chunk that
/// will never load or out of the world: never frozen for good.
#[test]
fn a_restored_noclipper_stays_in_blocks_but_never_next_to_a_missing_chunk() {
    let (_, stone) = registry();
    let world = world(stone, 10);
    assert_eq!(
        place_noclipper(&world, |_| false, feet(3)),
        Placement::Fits,
        "in stone"
    );
    // Its box from y = 63 reaches chunk (0, 2, 0), not loaded: wait, or stuck if it never
    // loads.
    assert_eq!(
        place_noclipper(&world, |_| false, feet(63)),
        Placement::Unknown
    );
    let missing = |chunk: ChunkPos| chunk == ChunkPos::new(0, 2, 0);
    assert_eq!(place_noclipper(&world, missing, feet(63)), Placement::Stuck);
    let above = SubBlockPos::new(feet(0).x, WORLD_MAX_Y * U, feet(0).z);
    assert_eq!(
        place_noclipper(&world, |_| false, above),
        Placement::OutOfWorld
    );
}

/// `place_players` on a restored noclipper (step D5-8c): left in the stone (its mark gone),
/// where an ordinary returning player is lifted out.
#[test]
fn place_players_leaves_a_restored_noclipper_in_blocks() {
    use game_persistence::PlayerSession;
    use game_protocol::PlayerId;

    for noclip in [true, false] {
        let (registry, stone) = registry();
        let mut app = App::new();
        app.insert_resource(world(stone, 10))
            .insert_resource(Blocks(registry))
            .insert_resource(ChunkGeneration::default())
            .insert_resource(SpawnPoint(SubBlockPos::new(0, 40 * U, 0)))
            .insert_resource(JoinLimits::default())
            .insert_resource(Tick(5))
            .add_systems(Update, place_players);
        let player = app
            .world_mut()
            .spawn((
                SessionPlayer {
                    player: PlayerId::new(1).unwrap(),
                    session: PlayerSession::FIRST,
                },
                Placing {
                    since: Tick(5),
                    noclip,
                },
                SimPos(feet(3)),
                PrevSimPos(feet(3)),
                SimVel(SubBlockPos::new(0, 0, 0)),
            ))
            .id();
        app.update();
        let at = app.world().get::<SimPos>(player).unwrap().0;
        if noclip {
            assert_eq!(at, feet(3), "never lifted");
        } else {
            assert_eq!(at, feet(10), "lifted on top of the stone");
        }
        assert!(app.world().get::<Placing>(player).is_none());
    }
}

/// Step B3-3: a player saved standing on a slab (feet at its top, half a block up its cell)
/// fits there; one saved inside the slab's half is lifted onto the next free block.
#[test]
fn a_player_saved_on_a_slab_fits_on_it() {
    let (registry, stone) = registry();
    let slab = registry
        .id_of("mossholm:cobblestone_slab[slab=bottom]")
        .unwrap();
    let mut world = world(stone, 0);
    world.set_block(BlockPos::new(4, 3, 4), slab);
    let on_slab = SubBlockPos::new(4 * U + U / 2, 3 * U + U / 2, 4 * U + U / 2);
    assert_eq!(
        place(&world, &registry, |_| false, on_slab, 16),
        Placement::Fits
    );
    assert_eq!(
        place(&world, &registry, |_| false, feet(3), 16),
        Placement::Lifted(feet(4))
    );
}

/// Review of B3-3: the cells under the feet within a rising box's reach count: unloaded, the
/// placement waits; in a chunk the server will never have, the player goes to the spawn point
/// (lifting it would only let it fall back and freeze there).
#[test]
fn a_cell_under_the_feet_within_a_rising_boxs_reach_counts() {
    let (registry, stone) = registry();
    let world = world(stone, 0);
    // Feet a quarter block up row 0: the row below (chunk (0, -1, 0)) is within reach.
    let low = SubBlockPos::new(4 * U + U / 2, U / 4, 4 * U + U / 2);
    assert_eq!(
        place(&world, &registry, |_| false, low, 16),
        Placement::Unknown
    );
    assert_eq!(
        place(&world, &registry, |chunk| chunk.y == -1, low, 16),
        Placement::Stuck
    );
}

/// Review of B3-6b: a returning player on stairs forming corners waits for the neighbours
/// their corner reads (here across a chunk border); a chunk that will never load counts as
/// none, and a loaded one decides.
#[test]
fn stairs_forming_corners_wait_for_their_neighbours() {
    let (registry, _) = registry();
    let stairs = registry
        .id_of("mossholm:cobblestone_stairs[facing=north,half=bottom]")
        .unwrap();
    assert!(registry.forms_corners(stairs));
    let mut world = world(BlockId::AIR, 0);
    let cell = BlockPos::new(31, 10, 4);
    world.set_block(cell, stairs);
    let on_it = SubBlockPos::new(31 * U + U / 2, 10 * U, 4 * U + U / 2);
    assert_eq!(
        place(&world, &registry, |_| false, on_it, 16),
        Placement::Unknown
    );
    let beyond = ChunkPos::new(1, 0, 0);
    assert_ne!(
        place(&world, &registry, |chunk| chunk == beyond, on_it, 16),
        Placement::Unknown
    );
    world.insert_chunk(beyond, ChunkStorage::default());
    assert_ne!(
        place(&world, &registry, |_| false, on_it, 16),
        Placement::Unknown
    );
}
