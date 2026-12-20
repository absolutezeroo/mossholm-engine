//! The spawn point and the spawn area: generated, cached, pinned, round and in the world.

use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, ChunkRevision, ChunkStorage};

use super::*;
use crate::test_support::core_generator;

fn decode(message: &WorldToClient) -> ChunkStorage {
    let WorldToClient::ChunkData { payload, .. } = message else {
        panic!("only ChunkData is cached: {message:?}");
    };
    match payload {
        ChunkPayload::Uniform(block) => ChunkStorage::Uniform(*block),
        ChunkPayload::Encoded(bytes) => ChunkStorage::decode_compressed(bytes.as_bytes()).unwrap(),
    }
}

#[test]
fn spawn_stands_on_the_generated_surface() {
    let world = ServerWorld::new(core_generator(), 1).unwrap();
    let feet = world.spawn.0.block();
    assert_eq!((feet.x, feet.z), SPAWN_COLUMN);
    assert_eq!(world.voxels.block(feet), Some(BlockId::AIR));
    let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
    let ground = world.voxels.block(below);
    assert!(
        ground.is_some_and(|b| b != BlockId::AIR),
        "spawn on {ground:?}"
    );
}

#[test]
fn spawn_area_is_generated_cached_and_pinned() {
    let generator = core_generator();
    let reference = generator.generate_chunk(ChunkPos::new(0, 0, 0));
    let world = ServerWorld::new(generator, 2).unwrap();
    let centre = world.spawn.0.block().chunk();
    let area = spawn_area(centre, 2);
    // 13 columns (dx² + dz² <= 4) of 5 layers.
    assert_eq!(area.len(), 13 * 5);
    assert_eq!(world.voxels.chunk_positions().collect::<Vec<_>>(), area);
    assert_eq!(world.messages.0.keys().copied().collect::<Vec<_>>(), area);
    assert_eq!(world.spawn_area.iter().copied().collect::<Vec<_>>(), area);
    let (mut uniform, mut encoded) = (0, 0);
    for (&pos, message) in &world.messages.0 {
        let WorldToClient::ChunkData {
            pos: key,
            revision,
            payload,
            parts: None,
            ..
        } = message
        else {
            panic!("{message:?}");
        };
        assert_eq!((*key, *revision), (pos, ChunkRevision(0)));
        match payload {
            ChunkPayload::Uniform(_) => uniform += 1,
            ChunkPayload::Encoded(_) => encoded += 1,
        }
        assert_eq!(Some(&decode(message)), world.voxels.chunk(pos), "{pos:?}");
    }
    assert!(
        uniform > 0 && encoded > 0,
        "{uniform} uniform, {encoded} encoded"
    );
    if let Some(chunk) = world.voxels.chunk(ChunkPos::new(0, 0, 0)) {
        assert_eq!(chunk, &reference, "the generator's chunk");
    }
}

#[test]
fn spawn_area_shape_and_bounds() {
    assert_eq!(
        spawn_area(ChunkPos::new(5, 0, 5), 0),
        [ChunkPos::new(5, 0, 5)]
    );
    assert!(spawn_area(ChunkPos::new(0, 0, 0), -1).is_empty());
    // Clipped to the world: no layer above 15, no column past 1023.
    let corner = spawn_area(ChunkPos::new(1023, 15, 1023), 2);
    assert!(corner.iter().all(|p| p.is_in_world()));
    assert_eq!(
        corner.len(),
        6 * 3,
        "the 6 columns of the quarter disc, 3 layers"
    );
    // A radius over the ceiling is the ceiling.
    assert_eq!(
        spawn_area(ChunkPos::new(0, 0, 0), 1000),
        spawn_area(ChunkPos::new(0, 0, 0), MAX_SPAWN_PREGEN_RADIUS)
    );
}
