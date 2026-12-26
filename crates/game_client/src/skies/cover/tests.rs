//! What covers a column, whatever is built, broken or not held.

use std::sync::LazyLock;

use super::*;

pub static BLOCKS: LazyLock<BlockRegistry> =
    LazyLock::new(game_content::test_support::shipped_registry);

pub fn id(name: &str) -> BlockId {
    let name = BLOCKS.resolve_name(&format!("mossholm_survival:{name}"));
    name.and_then(|name| BLOCKS.id_of(&name)).unwrap()
}

/// Chunks of nothing over the column of chunks (0, 0), from Y 0 to 95, with a floor at Y 10.
pub fn room() -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for y in 0..3 {
        world.insert_chunk(ChunkPos::new(0, y, 0), ChunkStorage::default());
    }
    for (x, z) in (0..32).flat_map(|x| (0..32).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 10, z), id("stone"));
    }
    world
}

/// How high the column (5, 5) is covered, the eye being just above the floor.
fn cover(covers: &mut Covers, world: &VoxelWorld, above: &SkyAbove) -> Option<f32> {
    covers.follow(BlockPos::new(8, 12, 8), 5, world, above, &BLOCKS);
    covers.at(5, 5)
}

#[test]
fn nothing_falls_through_what_a_body_stops_at_nor_through_a_fluid() {
    let mut world = room();
    let (mut covers, above) = (Covers::default(), SkyAbove::default());
    let at = BlockPos::new(5, 70, 5);
    for (name, expected) in [
        ("air", 11.0),
        ("glass", 71.0),
        ("stone", 71.0),
        ("oak_leaves", 71.0),
        ("seagrass", 11.0),
    ] {
        let block = if name == "air" {
            BlockId::AIR
        } else {
            id(name)
        };
        world.set_block(at, block);
        let found = cover(&mut covers, &world, &above);
        assert_eq!(found, Some(expected), "{name}");
        assert_eq!(covers.at(6, 5), Some(11.0), "beside {name}");
    }
    world.set_block(at, BlockId::AIR);
    let mut all = (0..u16::MAX).map(BlockId);
    let water = all.find(|id| BLOCKS.fluid(*id).is_some()).unwrap();
    world.set_fluid(at, water);
    assert_eq!(cover(&mut covers, &world, &above), Some(70.875));
}

/// A roof placed then broken under the rain is seen in the frame it happens in, and nothing is made
/// again while nothing changes.
#[test]
fn a_change_is_seen_at_once() {
    let mut world = room();
    let (mut covers, above) = (Covers::default(), SkyAbove::default());
    let roof = BlockPos::new(5, 20, 5);
    assert_eq!(cover(&mut covers, &world, &above), Some(11.0));
    let version = covers.version();
    assert_eq!(cover(&mut covers, &world, &above), Some(11.0));
    assert_eq!(covers.version(), version);
    world.set_block(roof, id("stone"));
    assert_eq!(cover(&mut covers, &world, &above), Some(21.0));
    // Without a frame between, in a chunk that is still shared with the map.
    world.set_block(roof, BlockId::AIR);
    world.set_block(roof, id("glass"));
    assert_eq!(cover(&mut covers, &world, &above), Some(21.0));
    world.set_block(roof, BlockId::AIR);
    assert_eq!(cover(&mut covers, &world, &above), Some(11.0));
    assert!(covers.version() > version);
}

/// What is above the last chunk held is what the server says of the light there; a chunk missing in
/// between hides the ones over it, and the map is right again once it comes.
#[test]
fn what_is_not_held_is_as_the_server_says() {
    let mut world = room();
    world.set_block(BlockPos::new(5, 70, 5), id("glass"));
    let (mut covers, mut above) = (Covers::default(), SkyAbove::default());
    let (middle, highest) = (ChunkPos::new(0, 1, 0), ChunkPos::new(0, 2, 0));
    let mut mask = ColumnMask::FULL;
    mask.remove(6, 5);
    above.set(highest, SkyMask::of(mask));
    assert_eq!(cover(&mut covers, &world, &above), Some(71.0));
    assert!(covers.at(6, 5).unwrap() > 1000.0, "a mountain far above");

    let missing = world.remove_chunk(middle).unwrap();
    assert_eq!(cover(&mut covers, &world, &above), Some(11.0));
    above.set(ChunkPos::new(0, 0, 0), SkyMask::Closed);
    assert!(cover(&mut covers, &world, &above).unwrap() > 1000.0);
    above.set(ChunkPos::new(0, 0, 0), SkyMask::Open);
    world.insert_chunk(middle, missing);
    assert_eq!(cover(&mut covers, &world, &above), Some(71.0));

    // The camera's own.
    world.remove_chunk(ChunkPos::new(0, 0, 0));
    assert_eq!(cover(&mut covers, &world, &above), None);
}

/// Over a chasm: open down to the lowest chunk looked at. And what is far is let go.
#[test]
fn a_column_without_a_floor_is_open_and_far_ones_are_forgotten() {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let (mut covers, above) = (Covers::default(), SkyAbove::default());
    assert!(cover(&mut covers, &world, &above).unwrap() < -1000.0);
    covers.follow(BlockPos::new(500, 12, 500), 5, &world, &above, &BLOCKS);
    assert_eq!(covers.at(5, 5), None);
    assert_eq!(
        Arc::strong_count(world.shared_chunk(ChunkPos::new(0, 0, 0)).unwrap()),
        1
    );
}
