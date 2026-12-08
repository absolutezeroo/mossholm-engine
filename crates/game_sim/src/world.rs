//! Voxel world as seen by the simulation.

use std::collections::BTreeMap;

use bevy::prelude::{Deref, Resource};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage};

/// The block registry as a simulation resource: every block property the simulation reads
/// (solid, breakable, placeable) comes from here, never from hard-coded ids.
///
/// `SimPlugin` does not insert it: the app provides the registry built from its content
/// packs (server) or received from the server (client) before the first tick.
#[derive(Resource, Deref, Clone, PartialEq, Eq, Debug)]
pub struct Blocks(pub BlockRegistry);

/// Loaded chunks. A missing chunk is *unknown*, never air: the controller freezes entities there.
///
/// `BTreeMap` rather than `HashMap`: deterministic iteration order (INV-05).
#[derive(Resource, Clone, PartialEq, Eq, Debug, Default)]
pub struct VoxelWorld {
    chunks: BTreeMap<ChunkPos, ChunkStorage>,
}

impl VoxelWorld {
    /// Block at `pos`, or `None` if its chunk is not loaded.
    pub fn block(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk).map(|c| c.get(local))
    }

    /// Writes `block` at `pos` and returns the previous block, or `None` (and writes nothing)
    /// if its chunk is not loaded.
    pub fn set_block(&mut self, pos: BlockPos, block: BlockId) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get_mut(&chunk).map(|c| c.set(local, block))
    }

    /// Chunk `pos`, or `None` if it is not loaded.
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkStorage> {
        self.chunks.get(&pos)
    }

    /// Loads a chunk, returning the one it replaces.
    pub fn insert_chunk(&mut self, pos: ChunkPos, chunk: ChunkStorage) -> Option<ChunkStorage> {
        self.chunks.insert(pos, chunk)
    }

    /// Unloads a chunk: its blocks become unknown.
    pub fn remove_chunk(&mut self, pos: ChunkPos) -> Option<ChunkStorage> {
        self.chunks.remove(&pos)
    }

    /// Positions of the loaded chunks, in `ChunkPos` order.
    pub fn chunk_positions(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.chunks.keys().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STONE: BlockId = BlockId(1);

    #[test]
    fn missing_chunk_is_unknown_not_air() {
        let mut world = VoxelWorld::default();
        let pos = BlockPos::new(3, 4, 5);
        assert_eq!(world.block(pos), None);
        assert_eq!(world.set_block(pos, STONE), None);
        assert_eq!(
            world.block(pos),
            None,
            "set on a missing chunk must not load it"
        );
    }

    #[test]
    fn get_set_in_loaded_chunk() {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        let pos = BlockPos::new(31, 0, 7);
        assert_eq!(world.block(pos), Some(BlockId::AIR));
        assert_eq!(world.set_block(pos, STONE), Some(BlockId::AIR));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(
            world.block(BlockPos::new(32, 0, 7)),
            None,
            "next chunk not loaded"
        );
    }

    #[test]
    fn negative_coordinates_hit_the_right_chunk() {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(-1, -1, -1), ChunkStorage::default());
        // -1 is the last block of chunk -1, 0 is the first block of chunk 0.
        let pos = BlockPos::new(-1, -32, -17);
        assert_eq!(world.set_block(pos, STONE), Some(BlockId::AIR));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(world.block(BlockPos::new(-2, -32, -17)), Some(BlockId::AIR));
        assert_eq!(world.block(BlockPos::new(0, -32, -17)), None);
        assert_eq!(world.block(BlockPos::new(-1, -33, -17)), None);
    }

    #[test]
    fn removed_chunk_becomes_unknown() {
        let mut world = VoxelWorld::default();
        let chunk = ChunkPos::new(2, -3, 4);
        assert_eq!(
            world.insert_chunk(chunk, ChunkStorage::Uniform(STONE)),
            None
        );
        let pos = BlockPos::new(64, -96, 128);
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(
            world.remove_chunk(chunk),
            Some(ChunkStorage::Uniform(STONE))
        );
        assert_eq!(world.block(pos), None);
    }
}
