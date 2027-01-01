//! The loaded chunks, each with all its layers in one entry of a hash table: a cell is read with one
//! lookup, whatever it holds.
//!
//! The table is the crate's one exception to the ban of hash maps (INV-05), so it stays private to this
//! module: its order depends on what was loaded and unloaded before, and nothing here lets it out. Who walks
//! the chunks gets them sorted ([`Chunks::sorted`]).

#![expect(
    clippy::disallowed_types,
    reason = "looked up; walked only once sorted, or to compare, where no order shows"
)]

use std::fmt;
use std::sync::Arc;

use bevy::platform::collections::HashMap;
use game_voxel::{BlockId, Cell, ChunkPos, ChunkStorage, LocalPos};

/// A loaded chunk: its blocks, and the layers only some chunks have.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct LoadedChunk {
    pub blocks: Arc<ChunkStorage>,
    /// The second parts, once the chunk held a mixed cell (air in the other cells).
    pub seconds: Option<Arc<ChunkStorage>>,
    /// The fluids, once the chunk held one (air in the dry cells).
    pub fluids: Option<Arc<ChunkStorage>>,
}

impl LoadedChunk {
    /// A chunk of `blocks` alone: no second part, no fluid.
    pub const fn of_blocks(blocks: Arc<ChunkStorage>) -> Self {
        Self {
            blocks,
            seconds: None,
            fluids: None,
        }
    }

    pub fn cell(&self, local: LocalPos) -> Cell {
        Cell {
            first: self.blocks.get(local),
            second: in_layer(self.seconds.as_ref(), local),
        }
    }

    pub fn fluid(&self, local: LocalPos) -> BlockId {
        in_layer(self.fluids.as_ref(), local)
    }

    /// Writes the first part and returns the previous one. The block already there copies no shared
    /// chunk.
    pub fn set_first(&mut self, local: LocalPos, block: BlockId) -> BlockId {
        let old = self.blocks.get(local);
        if old != block {
            Arc::make_mut(&mut self.blocks).set(local, block);
        }
        old
    }

    /// Writes the second part (air for none).
    pub fn set_second(&mut self, local: LocalPos, second: BlockId) {
        set_in_layer(&mut self.seconds, local, second);
    }

    /// Writes the fluid (air for none) and returns the previous one.
    pub fn set_fluid(&mut self, local: LocalPos, fluid: BlockId) -> BlockId {
        set_in_layer(&mut self.fluids, local, fluid)
    }
}

/// What `layer` holds at `local`: air where the chunk has no such layer.
fn in_layer(layer: Option<&Arc<ChunkStorage>>, local: LocalPos) -> BlockId {
    layer.map_or(BlockId::AIR, |layer| layer.get(local))
}

/// Writes `block` in `layer` and returns the previous one. The layer is created with the first block that
/// is not air; the block already there creates nothing and copies no shared layer.
fn set_in_layer(layer: &mut Option<Arc<ChunkStorage>>, local: LocalPos, block: BlockId) -> BlockId {
    let old = in_layer(layer.as_ref(), local);
    if old != block {
        Arc::make_mut(layer.get_or_insert_default()).set(local, block);
    }
    old
}

/// See the module's doc. Its hasher has a fixed seed: the same loads make the same table on every run.
#[derive(Clone, PartialEq, Eq, Default)]
pub(super) struct Chunks(HashMap<ChunkPos, LoadedChunk>);

impl Chunks {
    pub fn get(&self, pos: ChunkPos) -> Option<&LoadedChunk> {
        self.0.get(&pos)
    }

    pub fn get_mut(&mut self, pos: ChunkPos) -> Option<&mut LoadedChunk> {
        self.0.get_mut(&pos)
    }

    pub fn insert(&mut self, pos: ChunkPos, chunk: LoadedChunk) -> Option<LoadedChunk> {
        self.0.insert(pos, chunk)
    }

    pub fn remove(&mut self, pos: ChunkPos) -> Option<LoadedChunk> {
        self.0.remove(&pos)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every chunk, in `ChunkPos` order: sorted at each call, so never for one chunk nor each frame.
    pub fn sorted(&self) -> impl Iterator<Item = (ChunkPos, &LoadedChunk)> {
        let mut chunks: Vec<_> = self.0.iter().map(|(&pos, chunk)| (pos, chunk)).collect();
        chunks.sort_unstable_by_key(|&(pos, _)| pos);
        chunks.into_iter()
    }
}

impl fmt::Debug for Chunks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.sorted()).finish()
    }
}
