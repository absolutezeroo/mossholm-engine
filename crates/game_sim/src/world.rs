//! Voxel world as seen by the simulation.

use std::collections::BTreeMap;
use std::sync::Arc;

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
///
/// Each chunk is behind an `Arc`, so work that needs a snapshot (a client mesh task, later a
/// server save or compression task) shares it for the cost of a reference count instead of
/// copying up to 64 KiB. An edit goes through [`Arc::make_mut`]: the chunk is written in
/// place when nothing else holds it, and copied first otherwise (copy-on-write), so a running
/// task keeps the snapshot it started from. Sharing changes no result: equality compares the
/// blocks, and a `Clone` shares the chunks until either side edits one (which copies it).
#[derive(Resource, Clone, PartialEq, Eq, Debug, Default)]
pub struct VoxelWorld {
    chunks: BTreeMap<ChunkPos, Arc<ChunkStorage>>,
}

impl VoxelWorld {
    /// Block at `pos`, or `None` if its chunk is not loaded.
    pub fn block(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk).map(|c| c.get(local))
    }

    /// Writes `block` at `pos` and returns the previous block, or `None` (and writes nothing)
    /// if its chunk is not loaded. Copies the chunk first only if a snapshot of it is still
    /// shared ([`Self::shared_chunk`]) and the block actually changes.
    pub fn set_block(&mut self, pos: BlockPos, block: BlockId) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        let chunk = self.chunks.get_mut(&chunk)?;
        let old = chunk.get(local);
        if old == block {
            // `ChunkStorage::set` would change nothing: no copy of a shared chunk.
            return Some(old);
        }
        Some(Arc::make_mut(chunk).set(local, block))
    }

    /// Chunk `pos`, or `None` if it is not loaded.
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkStorage> {
        self.chunks.get(&pos).map(Arc::as_ref)
    }

    /// Chunk `pos` as a shared snapshot (clone the `Arc` to keep it), or `None` if it is not
    /// loaded: what an off-thread job takes instead of a copy. A later edit of the chunk copies
    /// it rather than change the snapshot.
    pub fn shared_chunk(&self, pos: ChunkPos) -> Option<&Arc<ChunkStorage>> {
        self.chunks.get(&pos)
    }

    /// Loads a chunk (a `ChunkStorage` or an already shared `Arc`), returning the one it
    /// replaces.
    pub fn insert_chunk(
        &mut self,
        pos: ChunkPos,
        chunk: impl Into<Arc<ChunkStorage>>,
    ) -> Option<Arc<ChunkStorage>> {
        self.chunks.insert(pos, chunk.into())
    }

    /// Unloads a chunk: its blocks become unknown.
    pub fn remove_chunk(&mut self, pos: ChunkPos) -> Option<Arc<ChunkStorage>> {
        self.chunks.remove(&pos)
    }

    /// Positions of the loaded chunks, in `ChunkPos` order.
    pub fn chunk_positions(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.chunks.keys().copied()
    }

    /// Number of loaded chunks, in constant time (the map keeps its length): what a
    /// per-frame diagnostic reads, never `chunk_positions().count()` (a walk of every chunk).
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// No chunk loaded.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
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
        assert!(world.is_empty());
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        assert_eq!((world.len(), world.is_empty()), (1, false));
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
            world.remove_chunk(chunk).as_deref(),
            Some(&ChunkStorage::Uniform(STONE))
        );
        assert_eq!(world.block(pos), None);
    }

    /// A snapshot taken before an edit keeps the old blocks; the world sees the edit.
    #[test]
    fn an_edit_copies_a_shared_chunk_and_leaves_the_snapshot_alone() {
        let mut world = VoxelWorld::default();
        let origin = ChunkPos::new(0, 0, 0);
        world.insert_chunk(origin, ChunkStorage::default());
        let snapshot = Arc::clone(world.shared_chunk(origin).unwrap());
        let pos = BlockPos::new(1, 2, 3);
        assert_eq!(world.set_block(pos, STONE), Some(BlockId::AIR));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(
            *snapshot,
            ChunkStorage::default(),
            "the snapshot is unchanged"
        );
        assert!(!Arc::ptr_eq(&snapshot, world.shared_chunk(origin).unwrap()));
    }

    /// Nothing else holds the chunk: written in place, no copy.
    #[test]
    fn an_edit_of_an_unshared_chunk_writes_in_place() {
        let mut world = VoxelWorld::default();
        let origin = ChunkPos::new(0, 0, 0);
        world.insert_chunk(origin, ChunkStorage::default());
        let before = Arc::as_ptr(world.shared_chunk(origin).unwrap());
        world.set_block(BlockPos::new(1, 2, 3), STONE);
        assert_eq!(Arc::as_ptr(world.shared_chunk(origin).unwrap()), before);
    }

    /// Writing the block already there changes nothing, so a shared chunk is not copied.
    #[test]
    fn a_no_op_edit_does_not_copy_a_shared_chunk() {
        let mut world = VoxelWorld::default();
        let origin = ChunkPos::new(0, 0, 0);
        world.insert_chunk(origin, ChunkStorage::Uniform(STONE));
        let snapshot = Arc::clone(world.shared_chunk(origin).unwrap());
        assert_eq!(world.set_block(BlockPos::new(4, 5, 6), STONE), Some(STONE));
        assert!(Arc::ptr_eq(&snapshot, world.shared_chunk(origin).unwrap()));
        assert_eq!(world.chunk(origin), Some(&ChunkStorage::Uniform(STONE)));
    }

    /// Sharing changes no comparison: worlds with equal blocks are equal, shared or not.
    #[test]
    fn equality_compares_blocks_not_sharing() {
        let origin = ChunkPos::new(0, 0, 0);
        let mut a = VoxelWorld::default();
        a.insert_chunk(origin, ChunkStorage::default());
        let mut b = a.clone();
        assert_eq!(a, b);
        a.set_block(BlockPos::new(0, 0, 0), STONE);
        assert_ne!(a, b);
        b.insert_chunk(origin, a.chunk(origin).unwrap().clone());
        assert_eq!(a, b);
    }
}
