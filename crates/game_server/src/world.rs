//! The world the server simulates and sends: generated once at startup, then pushed whole to
//! every client that connects.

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

/// Every chunk of the world as its `ChunkData` message, built once and cloned for each client
/// (AGENTS.md: serialize each chunk once per revision).
#[derive(Resource, Clone, Debug, Default)]
pub struct ChunkMessages(pub Vec<WorldToClient>);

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
    // `AsyncComputeTaskPool` and S1 sends only the interest cylinder around each player.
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
        let mut messages = Vec::new();
        for x in -radius - 1..=radius {
            for z in -radius - 1..=radius {
                for y in layers.start() - 1..=layers.end() + 1 {
                    let pos = ChunkPos::new(x, y, z);
                    let inside = (-radius..radius).contains(&x)
                        && (-radius..radius).contains(&z)
                        && layers.contains(&y);
                    let chunk = if inside {
                        generator.generate_chunk(pos)
                    } else {
                        ChunkStorage::Uniform(BlockId::AIR)
                    };
                    messages.push(chunk_data(pos, &chunk)?);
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
    let payload = match chunk {
        ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
        other => ChunkPayload::Encoded(EncodedChunk::try_from(other.encode())?),
    };
    Ok(WorldToClient::ChunkData {
        pos,
        revision: ChunkRevision(0),
        payload,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_voxel::LocalPos;

    fn generator() -> WorldGenerator {
        let registry = game_content::load_core_pack(
            include_str!("../../../content/core/pack.ron"),
            include_str!("../../../content/core/blocks.ron"),
        )
        .unwrap();
        WorldGenerator::new(7, &registry).unwrap()
    }

    /// Regression guard (same bug as the client demo world): anything the player can stand
    /// on must be drawable, so every chunk holding blocks has its 26 neighbours loaded.
    #[test]
    fn every_chunk_with_blocks_has_its_neighbours() {
        let world = ServerWorld::generate(&generator(), 2).unwrap();
        let loaded: Vec<_> = world.voxels.chunk_positions().collect();
        for &pos in &loaded {
            let has_blocks = LocalPos::all()
                .any(|local| world.voxels.block(pos.block(local)) != Some(BlockId::AIR));
            if !has_blocks {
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

    #[test]
    fn one_message_per_chunk_and_they_decode_to_the_world() {
        let world = ServerWorld::generate(&generator(), 1).unwrap();
        let positions: Vec<_> = world.voxels.chunk_positions().collect();
        assert_eq!(world.messages.0.len(), positions.len());
        let (mut uniform, mut encoded) = (0, 0);
        for message in &world.messages.0 {
            let WorldToClient::ChunkData {
                pos,
                revision,
                payload,
            } = message
            else {
                panic!("only ChunkData is sent: {message:?}");
            };
            assert_eq!(*revision, ChunkRevision(0));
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
