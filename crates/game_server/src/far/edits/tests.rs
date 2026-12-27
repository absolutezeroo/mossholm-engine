use game_content::test_support::shipped_registry;
use game_voxel::{BlockFlags, ChunkStorage, chunk::ColumnMask, registry::BlockDef};

use super::*;
use crate::world::{ChunkMessages, SkyFacts};

const BLOCK: BlockId = BlockId(2);

/// Air, and every other id a full block.
fn full() -> BlockRegistry {
    BlockRegistry::new(vec![BlockDef {
        name: "mossholm:air".to_owned(),
        flags: BlockFlags::default(),
        color: [0; 3],
    }])
    .unwrap()
}

fn column_top(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    sky: &ServerSky,
    x: i32,
    z: i32,
) -> Option<Top> {
    let layers = column_layers(world, registry, sky, column_index(x, z).0);
    super::column_top(&layers, registry, x, z)
}

fn world_with(blocks: &[(BlockPos, BlockId)]) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for &(pos, block) in blocks {
        let chunk = pos.chunk();
        if world.chunk(chunk).is_none() {
            world.insert_chunk(chunk, ChunkStorage::default());
        }
        world.set_block(pos, block);
    }
    world
}

#[test]
fn the_top_is_the_highest_block_of_the_loaded_chunks() {
    let world = world_with(&[
        (BlockPos::new(3, 5, 3), BLOCK),
        (BlockPos::new(3, 40, 3), BlockId(3)),
        // Another column of the same chunk column.
        (BlockPos::new(4, 60, 3), BLOCK),
    ]);
    let sky = ServerSky::default();
    assert_eq!(
        column_top(&world, &full(), &sky, 3, 3),
        Some(Top {
            height: 40,
            block: BlockId(3)
        })
    );
    assert_eq!(
        column_top(&world, &full(), &sky, 4, 3).map(|top| top.height),
        Some(60)
    );
    // An empty column: nothing found, left alone.
    assert_eq!(column_top(&world, &full(), &sky, 5, 3), None);
}

#[test]
fn a_column_under_an_unknown_blocker_has_no_known_top() {
    let world = world_with(&[(BlockPos::new(-3, -10, 7), BLOCK)]);
    let mut sky = ServerSky::default();
    // A chunk two layers above blocks the sky (a mountain the player's cylinder does not
    // hold): the cave floor read below is not the surface.
    sky.integrate(
        ChunkPos::new(-1, 1, 0),
        ColumnMask::FULL,
        SkyFacts::default(),
        &mut ChunkMessages::default(),
    );
    assert_eq!(column_top(&world, &full(), &sky, -3, 7), None);
    // A loaded chunk of air in between changes nothing: what is over it is over what is under it.
    let mut between = world.clone();
    between.insert_chunk(ChunkPos::new(-1, 0, 0), ChunkStorage::default());
    assert_eq!(column_top(&between, &full(), &sky, -3, 7), None);
    // One loaded over the chunk not loaded is seen all the same.
    between.insert_chunk(ChunkPos::new(-1, 2, 0), ChunkStorage::Uniform(BLOCK));
    assert_eq!(
        column_top(&between, &full(), &sky, -3, 7).map(|top| top.height),
        Some(95)
    );
    // Without it, the block is the top.
    assert_eq!(
        column_top(&world, &full(), &ServerSky::default(), -3, 7).map(|top| top.height),
        Some(-10)
    );
}

#[test]
fn changed_columns_keep_their_highest_change() {
    let columns = changed_columns([
        BlockPos::new(1, 5, 2),
        BlockPos::new(1, 9, 2),
        BlockPos::new(1, -3, 2),
        BlockPos::new(-1, 0, 2),
    ]);
    assert_eq!(columns.get(&(1, 2)), Some(&9));
    assert_eq!(columns.get(&(-1, 2)), Some(&0));
    assert_eq!(columns.len(), 2);
}

#[test]
fn a_column_index_is_its_place_in_its_chunk_column() {
    assert_eq!(column_index(0, 0), ((0, 0), 0));
    assert_eq!(column_index(33, 64), ((1, 2), 1));
    assert_eq!(column_index(-1, -1), ((-1, -1), 31 + 31 * 32));
}

/// ADR 0047: a fluid over the ground is the column's top, as in a generated tile, so
/// an edit under it leaves the far view as it was; in a cell it shares, the fluid is
/// seen, and a block alone in its cell once more.
#[test]
fn a_fluid_is_a_columns_top() {
    let mut world = VoxelWorld::default();
    let sky = ServerSky::default();
    let (ground, fluid) = (BlockId(1), BlockId(7));
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(BlockPos::new(3, 2, 3), ground);
    for y in 3..=9 {
        world.set_fluid(BlockPos::new(3, y, 3), fluid);
    }
    let top = |world: &VoxelWorld| {
        column_top(world, &full(), &sky, 3, 3).map(|top| (top.height, top.block))
    };
    assert_eq!(top(&world), Some((9, fluid)));
    world.set_block(BlockPos::new(3, 2, 3), BlockId::AIR);
    assert_eq!(top(&world), Some((9, fluid)));
    world.set_block(BlockPos::new(3, 9, 3), ground);
    assert_eq!(top(&world), Some((9, fluid)));
    world.set_fluid(BlockPos::new(3, 9, 3), BlockId::AIR);
    assert_eq!(top(&world), Some((9, ground)));
    // A chunk of fluid alone.
    world.insert_chunk(ChunkPos::new(0, 1, 0), ChunkStorage::default());
    world.insert_fluid_layer(ChunkPos::new(0, 1, 0), ChunkStorage::Uniform(fluid));
    assert_eq!(top(&world), Some((63, fluid)));
}

/// What a body walks through is not the land's top, alone in its chunk or not; under a fluid it
/// is not seen either.
#[test]
fn what_one_walks_through_is_no_top() {
    let registry = shipped_registry();
    let id = |name: &str| {
        let name = format!("mossholm_survival:{name}");
        registry.id_of(&name).unwrap()
    };
    let (ground, sheet) = (id("stone"), id("cobweb"));
    let sky = ServerSky::default();
    let mut world = world_with(&[
        (BlockPos::new(3, 31, 3), ground),
        (BlockPos::new(3, 32, 3), sheet),
        (BlockPos::new(3, 33, 3), sheet),
    ]);
    let top = |world: &VoxelWorld| {
        column_top(world, &registry, &sky, 3, 3).map(|top| (top.height, top.block))
    };
    assert_eq!(top(&world), Some((31, ground)));
    let fluid = registry
        .resolve_name("mossholm_survival:water")
        .and_then(|name| registry.id_of(&name))
        .unwrap();
    world.set_fluid(BlockPos::new(3, 32, 3), fluid);
    assert_eq!(top(&world), Some((32, fluid)));
    // One that stops the sky, its chunk loaded, hides nothing of what is under it.
    let dark = BlockId(1);
    let block = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    let registry = BlockRegistry::new(vec![
        block("mossholm:air", BlockFlags::default()),
        block("t:dark", BlockFlags::OPAQUE),
    ])
    .unwrap();
    assert!(game_voxel::light::is_sky_blocker(&registry, dark));
    let world = world_with(&[
        (BlockPos::new(3, 31, 3), BLOCK),
        (BlockPos::new(3, 32, 3), dark),
    ]);
    let mut closed = ServerSky::default();
    closed.integrate(
        ChunkPos::new(0, 1, 0),
        ColumnMask::FULL,
        SkyFacts::default(),
        &mut ChunkMessages::default(),
    );
    assert_eq!(
        column_top(&world, &registry, &closed, 3, 3).map(|top| (top.height, top.block)),
        Some((31, BLOCK))
    );
    // Nothing else: the column says nothing of the land.
    let alone = world_with(&[(BlockPos::new(3, 32, 3), sheet)]);
    assert_eq!(top(&alone), None);
}
