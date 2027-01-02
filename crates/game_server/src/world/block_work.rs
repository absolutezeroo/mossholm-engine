//! What the blocks that work alone are at, in the loaded chunks (ADR 0092): it comes with its chunk and
//! leaves with it, belongs to the block type in its cell, and is gone with any change of type, as what
//! mods keep on blocks is ([`super::BlockData`]). Kept as when the course of the work last changed, which
//! is all that a row says: how far it is by now is worked out by whoever does the work, against the
//! world's clock, so nothing here moves as time passes, and a chunk that leaves has nothing to write.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_persistence::{RealmId, StoredWork, WorkRecord};
use game_sim::VoxelWorld;
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos};

use super::ChunkSaves;
use crate::mechanisms::EditRecord;

/// What the blocks of a chunk read back were at, each with the block its cell held as saved, before time
/// did its work on the chunk.
#[derive(Debug, Default)]
pub struct LoadedWork {
    cells: Vec<(LocalPos, BlockId, WorkRecord)>,
    unreadable: usize,
}

impl LoadedWork {
    pub(crate) fn read(stored: StoredWork, saved: &ChunkStorage) -> Self {
        let cells = (stored.cells.into_iter())
            .map(|(local, work)| (local, saved.get(local), work))
            .collect();
        Self {
            cells,
            unreadable: stored.unreadable,
        }
    }
}

#[derive(Clone, Debug)]
struct Kept {
    /// The type of the block that works: gone when the cell holds another.
    kind: BlockType,
    work: WorkRecord,
}

/// The work of the blocks of the loaded chunks.
#[derive(Component, Default, Debug)]
pub(crate) struct BlockWork {
    chunks: BTreeMap<ChunkPos, BTreeMap<LocalPos, Kept>>,
    /// The cells whose work came with their chunk since the last [`Self::take_arrived`].
    arrived: Vec<BlockPos>,
    /// The cells whose work left with their chunk since the last [`Self::take_left`].
    left: Vec<BlockPos>,
}

impl BlockWork {
    /// The chunk `pos` entered the world with `stored`. A row whose cell holds another type than it was
    /// saved with is deleted.
    pub(crate) fn arrived(
        &mut self,
        pos: ChunkPos,
        stored: LoadedWork,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        if stored.unreadable > 0 {
            warn!(
                ?pos,
                rows = stored.unreadable,
                "stored work of blocks unreadable: those blocks begin again"
            );
        }
        let mut cells = BTreeMap::new();
        for (local, saved_as, work) in stored.cells {
            let at = pos.block(local);
            let kind = (world.cell(at))
                .filter(|cell| cell.first != BlockId::AIR)
                .and_then(|cell| registry.block_type(cell.first))
                .filter(|&kind| registry.block_type(saved_as) == Some(kind));
            match kind {
                Some(kind) => {
                    cells.insert(local, Kept { kind, work });
                    self.arrived.push(at);
                }
                None => saves.of_mut(RealmId::MAIN).record_work(pos, local, None),
            }
        }
        if !cells.is_empty() {
            self.chunks.insert(pos, cells);
        }
    }

    /// The chunk `pos` left the world.
    pub(crate) fn unloaded(&mut self, pos: ChunkPos) {
        if let Some(cells) = self.chunks.remove(&pos) {
            self.left
                .extend(cells.keys().map(|&local| pos.block(local)));
        }
    }

    /// The cells whose work left with their chunk since the last call: some may be back since.
    pub(crate) fn take_left(&mut self) -> Vec<BlockPos> {
        std::mem::take(&mut self.left)
    }

    /// The cells whose work came with their chunk since the last call: some may have left since.
    pub(crate) fn take_arrived(&mut self) -> Vec<BlockPos> {
        std::mem::take(&mut self.arrived)
    }

    /// What the block of `pos` was at when the course of its work last changed.
    pub(crate) fn get(&self, pos: BlockPos) -> Option<&WorkRecord> {
        let (chunk, local) = pos.split();
        Some(&self.chunks.get(&chunk)?.get(&local)?.work)
    }

    /// The block of `pos`, of the type `kind`, is at `work` from now on: in the tick's batch.
    pub(crate) fn set(
        &mut self,
        pos: BlockPos,
        kind: BlockType,
        work: WorkRecord,
        saves: &mut ChunkSaves,
    ) {
        let (chunk, local) = pos.split();
        saves
            .of_mut(RealmId::MAIN)
            .record_work(chunk, local, Some(work.clone()));
        let cells = self.chunks.entry(chunk).or_default();
        cells.insert(local, Kept { kind, work });
    }

    /// The block of `pos` is at nothing any more, if it was at something.
    pub(crate) fn clear(&mut self, pos: BlockPos, saves: &mut ChunkSaves) {
        let (chunk, local) = pos.split();
        let Some(cells) = self.chunks.get_mut(&chunk) else {
            return;
        };
        if cells.remove(&local).is_some() {
            saves.of_mut(RealmId::MAIN).record_work(chunk, local, None);
        }
        if cells.is_empty() {
            self.chunks.remove(&chunk);
        }
    }

    /// Takes away what a block of another type was at, for each of `records`, changes of the frame in the
    /// order they were made, not looked at yet.
    pub(crate) fn follow(
        &mut self,
        records: &[EditRecord],
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        for record in records {
            let (chunk, local) = record.pos.split();
            let kept = self.chunks.get(&chunk).and_then(|cells| cells.get(&local));
            if kept.is_some_and(|kept| registry.block_type(record.block) != Some(kept.kind)) {
                self.clear(record.pos, saves);
            }
        }
    }
}

#[cfg(test)]
mod tests;
