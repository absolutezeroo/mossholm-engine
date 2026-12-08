//! The world the server simulates and sends: generated once at startup, then streamed to each
//! client around its player (`crate::streaming`).

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_protocol::{ChunkPayload, EncodedChunk, PayloadTooLarge, WorldToClient};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, CHUNK_SIZE, ChunkPos, ChunkRevision, ChunkStorage, SUB_BLOCK_UNITS,
    SubBlockPos,
};
use game_worldgen::WorldGenerator;

/// Block column players spawn on.
const SPAWN_COLUMN: (i32, i32) = (0, 0);
/// Generated chunk layers under the layer of the lowest column top (see `ServerWorld::generate`).
const BELOW_SURFACE_LAYERS: i32 = 3;

/// Every chunk of the world as its `ChunkData` message (at its latest revision), keyed by its
/// position, built once and cloned for each client (AGENTS.md: serialize each chunk once per
/// revision). A position without an entry is a chunk the server does not have.
#[derive(Resource, Clone, Debug, Default)]
pub struct ChunkMessages(pub BTreeMap<ChunkPos, WorldToClient>);

impl ChunkMessages {
    /// The revision of the cached chunk `pos`, if the server has it.
    pub fn revision(&self, pos: ChunkPos) -> Option<ChunkRevision> {
        match self.0.get(&pos)? {
            WorldToClient::ChunkData { revision, .. } => Some(*revision),
            _ => None,
        }
    }
}

/// Feet position of a newly spawned player.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SpawnPoint(pub SubBlockPos);

/// The generated world and what the server derives from it.
pub struct ServerWorld {
    pub voxels: VoxelWorld,
    pub messages: ChunkMessages,
    pub spawn: SpawnPoint,
}

impl ServerWorld {
    /// Generates the chunks with x and z in `-radius..radius` and y covering the surface
    /// heights of those columns, wrapped in a one-chunk shell of air. The client meshes a
    /// chunk only once its 26 neighbours are loaded: without the shell, the edge of the world
    /// would be walkable but never drawn. Players spawn on [`SPAWN_COLUMN`].
    ///
    // ponytail: synchronous, at startup, the whole world at once. Step S3 moves generation to
    // `AsyncComputeTaskPool`, on demand around the players.
    pub fn generate(generator: &WorldGenerator, radius: i32) -> Result<Self, PayloadTooLarge> {
        let blocks = -radius * CHUNK_SIZE..radius * CHUNK_SIZE;
        let (mut lowest, mut highest) = (i32::MAX, i32::MIN);
        for x in blocks.clone() {
            for z in blocks.clone() {
                let height = generator.column(x, z).height;
                lowest = lowest.min(height);
                highest = highest.max(height);
            }
        }
        let layers =
            BlockPos::new(0, lowest, 0).split().0.y..=BlockPos::new(0, highest, 0).split().0.y;

        let mut voxels = VoxelWorld::default();
        let mut messages = BTreeMap::new();
        // Inside the island every layer is the generated terrain, from BELOW_SURFACE_LAYERS
        // under the lowest column top: air (caves under overhangs, W3) never goes deeper than
        // 2 x 26 = 52 blocks under a column top (game_worldgen density band), so the bottom
        // layer is solid stone and every layer above it has its 26 neighbours. Only the
        // horizontal ring around the island is air filler.
        for x in -radius - 1..=radius {
            for z in -radius - 1..=radius {
                for y in layers.start() - BELOW_SURFACE_LAYERS..=layers.end() + 1 {
                    let pos = ChunkPos::new(x, y, z);
                    let inside = (-radius..radius).contains(&x) && (-radius..radius).contains(&z);
                    let chunk = if inside {
                        generator.generate_chunk(pos)
                    } else {
                        ChunkStorage::Uniform(BlockId::AIR)
                    };
                    messages.insert(pos, chunk_data(pos, &chunk)?);
                    voxels.insert_chunk(pos, chunk);
                }
            }
        }

        let (x, z) = SPAWN_COLUMN;
        let surface = generator.column(x, z).height;
        let corner = SubBlockPos::from_block(BlockPos::new(x, surface + 1, z));
        // Centre of the block, standing on the surface.
        let half = SUB_BLOCK_UNITS / 2;
        let feet = SubBlockPos::new(corner.x + half, corner.y, corner.z + half);
        Ok(Self {
            voxels,
            messages: ChunkMessages(messages),
            spawn: SpawnPoint(feet),
        })
    }

    pub fn insert_into(self, app: &mut App) {
        app.insert_resource(self.voxels)
            .insert_resource(self.messages)
            .insert_resource(self.spawn);
    }
}

/// `chunk` at revision 0 as sent on the wire: a uniform chunk costs its block id, any other
/// its `encode()` bytes. `chunk` must be compacted (`generate_chunk` output is), or a uniform
/// chunk stored as a palette would be sent encoded.
pub fn chunk_data(pos: ChunkPos, chunk: &ChunkStorage) -> Result<WorldToClient, PayloadTooLarge> {
    Ok(WorldToClient::ChunkData {
        pos,
        revision: ChunkRevision(0),
        payload: chunk_payload(chunk)?,
    })
}

/// `chunk` as a `ChunkData` payload: its block id if uniform, else its `encode()` bytes.
pub(crate) fn chunk_payload(chunk: &ChunkStorage) -> Result<ChunkPayload, PayloadTooLarge> {
    Ok(match chunk {
        ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
        other => ChunkPayload::Encoded(EncodedChunk::try_from(other.encode())?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_voxel::LocalPos;

    fn generator() -> WorldGenerator {
        let registry = game_content::load_core_pack(
            game_content::test_support::CORE_DIR,
            game_content::test_support::CORE_MANIFEST,
            game_content::test_support::CORE_BLOCK_FILES,
        )
        .unwrap();
        let worldgen = game_content::load_worldgen(
            include_str!("../../../content/core/worldgen.ron"),
            &registry,
        )
        .unwrap();
        WorldGenerator::new(7, &worldgen, &registry).unwrap()
    }

    /// Regression guard (same bug as the client demo world): anything the player can stand
    /// on must be drawable, so every chunk holding blocks has its 26 neighbours loaded. The
    /// one exception is the bottom layer, which must be buried: solid all the way through,
    /// so no face of it can ever be seen.
    #[test]
    fn every_chunk_with_blocks_has_its_neighbours() {
        let world = ServerWorld::generate(&generator(), 2).unwrap();
        let loaded: Vec<_> = world.voxels.chunk_positions().collect();
        let bottom = loaded.iter().map(|pos| pos.y).min().unwrap();
        for &pos in &loaded {
            let blocks: Vec<_> = LocalPos::all()
                .map(|local| world.voxels.block(pos.block(local)))
                .collect();
            if pos.y == bottom {
                let inside = (-2..2).contains(&pos.x) && (-2..2).contains(&pos.z);
                if inside {
                    assert!(
                        blocks
                            .iter()
                            .all(|&b| b.is_some() && b != Some(BlockId::AIR)),
                        "bottom layer {pos:?} is not buried: it has air"
                    );
                }
                continue;
            }
            if blocks.iter().all(|&b| b == Some(BlockId::AIR)) {
                continue;
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let n = ChunkPos::new(pos.x + dx, pos.y + dy, pos.z + dz);
                        assert!(
                            loaded.contains(&n),
                            "{pos:?} holds blocks, neighbour {n:?} missing"
                        );
                    }
                }
            }
        }
    }

    /// Regression: only the layers holding column tops were generated, the rest of the
    /// island's column was filled with air. The stone just below the surface layers, and the
    /// ground under an overhang (lower than any column top, W3), were sent as air: invisible
    /// holes. Inside the island, every loaded chunk must be the generator's chunk.
    #[test]
    fn island_chunks_are_the_generated_terrain_not_air_filler() {
        let generator = generator();
        let radius = 2;
        let world = ServerWorld::generate(&generator, radius).unwrap();
        for pos in world.voxels.chunk_positions() {
            let inside = (-radius..radius).contains(&pos.x) && (-radius..radius).contains(&pos.z);
            if !inside {
                continue;
            }
            let expected = generator.generate_chunk(pos);
            for local in LocalPos::all() {
                assert_eq!(
                    world.voxels.block(pos.block(local)),
                    Some(expected.get(local)),
                    "{pos:?} differs from the generated terrain at {local:?}"
                );
            }
        }
    }

    #[test]
    fn one_message_per_chunk_and_they_decode_to_the_world() {
        let world = ServerWorld::generate(&generator(), 1).unwrap();
        let positions: Vec<_> = world.voxels.chunk_positions().collect();
        assert_eq!(world.messages.0.len(), positions.len());
        let (mut uniform, mut encoded) = (0, 0);
        for (key, message) in &world.messages.0 {
            let WorldToClient::ChunkData {
                pos,
                revision,
                payload,
            } = message
            else {
                panic!("only ChunkData is sent: {message:?}");
            };
            assert_eq!(*revision, ChunkRevision(0));
            assert_eq!(key, pos, "keyed by its position");
            let chunk = match payload {
                ChunkPayload::Uniform(block) => {
                    uniform += 1;
                    ChunkStorage::Uniform(*block)
                }
                ChunkPayload::Encoded(bytes) => {
                    encoded += 1;
                    ChunkStorage::decode(bytes.as_bytes()).unwrap()
                }
            };
            assert!(
                LocalPos::all().all(|l| world.voxels.block(pos.block(l)) == Some(chunk.get(l))),
                "{pos:?} decodes to other blocks"
            );
        }
        assert!(
            uniform > 0 && encoded > 0,
            "{uniform} uniform, {encoded} encoded"
        );
    }

    #[test]
    fn spawn_stands_on_the_surface() {
        let world = ServerWorld::generate(&generator(), 1).unwrap();
        let feet = world.spawn.0.block();
        assert_eq!(world.voxels.block(feet), Some(BlockId::AIR));
        let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
        assert_ne!(world.voxels.block(below), Some(BlockId::AIR));
        assert!(
            world.voxels.block(below).is_some(),
            "spawn above a loaded chunk"
        );
    }
}
