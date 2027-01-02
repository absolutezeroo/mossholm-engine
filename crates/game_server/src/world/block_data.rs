//! What mods keep on the blocks of the loaded chunks (`docs/specs/mod-data.md`): it comes with its
//! chunk and leaves with it, belongs to the block type in its cell, and is gone with any change of
//! type, whatever made it. Every change of a frame is looked at ([`BlockData::follow`]) before data
//! is written and before the frame is journaled, so what is removed goes in the tick's batch with
//! the block's change.
//!
//! The table is shared, not copied, with what reads it while the world is lent to scripts: a clone
//! is the same table. Only systems of the tick write it.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use bevy::prelude::*;
use game_persistence::{MAX_CELL_DATA_LEN, RealmId, StoredCellData};
use game_sim::VoxelWorld;
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos};

use super::ChunkSaves;
use crate::mechanisms::EditRecord;

/// Default of `block_data_bytes` in `server.ron`.
pub const DEFAULT_BLOCK_DATA_BYTES: u32 = 32 * 1024;
/// Range of `block_data_bytes`: never more than a load reads back.
pub const BLOCK_DATA_BYTES_RANGE: RangeInclusive<u32> = 0..=MAX_CELL_DATA_LEN as u32;
/// Default of `chunk_data_bytes` in `server.ron`.
pub const DEFAULT_CHUNK_DATA_BYTES: u32 = 256 * 1024;
/// Range of `chunk_data_bytes`.
pub const CHUNK_DATA_BYTES_RANGE: RangeInclusive<u32> = 0..=4 * 1024 * 1024;

/// How large the data of one block and of one chunk may be (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct BlockDataLimits {
    /// The bytes one block keeps, all mods' together (`block_data_bytes`).
    pub block_bytes: usize,
    /// The bytes the blocks of one chunk keep together (`chunk_data_bytes`).
    pub chunk_bytes: usize,
}

impl Default for BlockDataLimits {
    fn default() -> Self {
        Self {
            block_bytes: DEFAULT_BLOCK_DATA_BYTES as usize,
            chunk_bytes: DEFAULT_CHUNK_DATA_BYTES as usize,
        }
    }
}

#[derive(Clone, Debug)]
struct Kept {
    /// The type of the block it was put on: gone when the cell holds another.
    kind: BlockType,
    data: Arc<[u8]>,
}

/// What a block that is there no more, or is of another type, kept.
#[derive(Clone, Debug)]
pub(crate) struct DataGone {
    pub pos: BlockPos,
    /// The type it was put on.
    pub kind: BlockType,
    pub data: Arc<[u8]>,
}

/// The data of one chunk's blocks, with the bytes they keep together.
#[derive(Debug, Default)]
struct ChunkKept {
    cells: BTreeMap<LocalPos, Kept>,
    bytes: usize,
}

type Chunks = BTreeMap<ChunkPos, ChunkKept>;

/// What the blocks of a chunk read back keep, each with the block its cell held as saved, before
/// time did its work on the chunk.
#[derive(Debug, Default)]
pub struct LoadedData {
    cells: Vec<(LocalPos, BlockId, Vec<u8>)>,
    unreadable: usize,
}

impl LoadedData {
    pub(crate) fn read(stored: StoredCellData, saved: &ChunkStorage) -> Self {
        let cells = (stored.cells.into_iter())
            .map(|(local, bytes)| (local, saved.get(local), bytes))
            .collect();
        Self {
            cells,
            unreadable: stored.unreadable,
        }
    }
}

/// The data of the blocks of the loaded chunks.
#[derive(Component, Clone, Default, Debug)]
pub struct BlockData {
    /// Locked for no longer than one call: never held while something else is.
    chunks: Arc<RwLock<Chunks>>,
}

impl BlockData {
    /// The chunk `pos` entered the world with `stored`, what its blocks keep. A row whose cell is
    /// empty, or holds another type than it was saved with (time did its work while the chunk was
    /// away), is deleted: data goes with its block, whatever changes it. A block that no longer
    /// says `keeps_data` keeps what it had: a content update loses nothing.
    pub(crate) fn arrived(
        &mut self,
        pos: ChunkPos,
        stored: LoadedData,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        if stored.unreadable > 0 {
            warn!(
                ?pos,
                rows = stored.unreadable,
                "stored block data unreadable: those blocks have none until a mod writes some"
            );
        }
        let mut cells = BTreeMap::new();
        let mut total = 0_usize;
        for (local, saved_as, bytes) in stored.cells {
            let kind = (world.cell(pos.block(local)))
                .filter(|cell| cell.first != BlockId::AIR)
                .and_then(|cell| registry.block_type(cell.first))
                .filter(|&kind| registry.block_type(saved_as) == Some(kind));
            match kind {
                Some(kind) => {
                    total = total.saturating_add(bytes.len());
                    let data = bytes.into();
                    cells.insert(local, Kept { kind, data });
                }
                None => saves.of_mut(RealmId::MAIN).record_data(pos, local, None),
            }
        }
        if !cells.is_empty() {
            let kept = ChunkKept {
                cells,
                bytes: total,
            };
            self.write().insert(pos, kept);
        }
    }

    /// The chunk `pos` left the world.
    pub(crate) fn unloaded(&mut self, pos: ChunkPos) {
        self.write().remove(&pos);
    }

    /// What the block of `pos` keeps; nothing once its cell holds another type.
    pub(crate) fn get(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        pos: BlockPos,
    ) -> Option<Arc<[u8]>> {
        let (chunk, local) = pos.split();
        let now = registry.block_type(world.cell(pos)?.first);
        let chunks = self.read();
        let kept = chunks.get(&chunk)?.cells.get(&local)?;
        (now == Some(kept.kind)).then(|| kept.data.clone())
    }

    /// The bytes the blocks of `chunk` keep together.
    pub(crate) fn chunk_bytes(&self, chunk: ChunkPos) -> usize {
        self.read().get(&chunk).map_or(0, |kept| kept.bytes)
    }

    /// The bytes the block of `local` in `chunk` keeps.
    pub(crate) fn cell_bytes(&self, chunk: ChunkPos, local: LocalPos) -> usize {
        let chunks = self.read();
        let cell = chunks.get(&chunk).and_then(|kept| kept.cells.get(&local));
        cell.map_or(0, |cell| cell.data.len())
    }

    /// The block of `pos`, of the type `kind`, keeps `data` from now on: in the tick's batch.
    pub(crate) fn set(
        &mut self,
        pos: BlockPos,
        kind: BlockType,
        data: Option<Arc<[u8]>>,
        saves: &mut ChunkSaves,
    ) {
        let (chunk, local) = pos.split();
        saves.of_mut(RealmId::MAIN).record_data(
            chunk,
            local,
            data.as_ref().map(|data| data.to_vec()),
        );
        self.remove(chunk, local);
        if let Some(data) = data {
            let mut chunks = self.write();
            let kept = chunks.entry(chunk).or_default();
            kept.bytes = kept.bytes.saturating_add(data.len());
            kept.cells.insert(local, Kept { kind, data });
        }
    }

    /// Takes away what a block of another type had, for each of `records`, changes of the frame in
    /// the order they were made, not looked at yet; what was taken, in that order.
    pub(crate) fn follow(
        &mut self,
        records: &[EditRecord],
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) -> Vec<DataGone> {
        let mut gone = Vec::new();
        for record in records {
            let (chunk, local) = record.pos.split();
            let kept = (self.read().get(&chunk)).and_then(|kept| kept.cells.get(&local).cloned());
            if let Some(Kept { kind, data }) = kept
                && registry.block_type(record.block) != Some(kind)
            {
                saves.of_mut(RealmId::MAIN).record_data(chunk, local, None);
                self.remove(chunk, local);
                gone.push(DataGone {
                    pos: record.pos,
                    kind,
                    data,
                });
            }
        }
        gone
    }

    fn remove(&mut self, chunk: ChunkPos, local: LocalPos) {
        let mut chunks = self.write();
        if let Some(kept) = chunks.get_mut(&chunk) {
            if let Some(cell) = kept.cells.remove(&local) {
                kept.bytes = kept.bytes.saturating_sub(cell.data.len());
            }
            if kept.cells.is_empty() {
                chunks.remove(&chunk);
            }
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, Chunks> {
        self.chunks.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Chunks> {
        self.chunks.write().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
