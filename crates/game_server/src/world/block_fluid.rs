//! The fluids that the blocks of the loaded chunks hold (ADR 0098): each comes with its chunk and leaves with
//! it, belongs to the block type in its cell, and is gone with any change of type, as what mods keep on
//! blocks is ([`super::BlockData`]). Every change is in the tick's batch, with the blocks it came with.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use bevy::prelude::*;
use game_persistence::{FluidRecord, RealmId, StoredFluids};
use game_sim::VoxelWorld;
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos};

use super::ChunkSaves;
use crate::mechanisms::EditRecord;

/// What the blocks of a chunk read back hold, each with the block its cell held as saved, before time did
/// its work on the chunk.
#[derive(Debug, Default)]
pub struct LoadedFluids {
    cells: Vec<(LocalPos, BlockId, FluidRecord)>,
    unreadable: usize,
}

impl LoadedFluids {
    pub(crate) fn read(stored: StoredFluids, saved: &ChunkStorage) -> Self {
        let cells = (stored.cells.into_iter())
            .map(|(local, held)| (local, saved.get(local), held))
            .collect();
        Self {
            cells,
            unreadable: stored.unreadable,
        }
    }
}

#[derive(Clone, Debug)]
struct Kept {
    /// The type of the block that holds it: gone when the cell has another.
    kind: BlockType,
    held: FluidRecord,
}

/// The fluids the blocks of the loaded chunks hold. A cell that is not there holds none.
#[derive(Component, Default, Debug)]
pub(crate) struct BlockFluids {
    chunks: BTreeMap<ChunkPos, BTreeMap<LocalPos, Kept>>,
}

impl BlockFluids {
    /// The chunk `pos` entered the world with `stored`. A row whose cell holds another type than it was
    /// saved with is deleted. A fluid the content lost, and one a block takes no more, stay as they are.
    pub(crate) fn arrived(
        &mut self,
        pos: ChunkPos,
        stored: LoadedFluids,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        if stored.unreadable > 0 {
            warn!(
                ?pos,
                rows = stored.unreadable,
                "stored fluids of blocks unreadable: those blocks are empty"
            );
        }
        let mut cells = BTreeMap::new();
        for (local, saved_as, held) in stored.cells {
            let kind = (world.cell(pos.block(local)))
                .filter(|cell| cell.first != BlockId::AIR)
                .and_then(|cell| registry.block_type(cell.first))
                .filter(|&kind| registry.block_type(saved_as) == Some(kind));
            match kind {
                Some(kind) => {
                    cells.insert(local, Kept { kind, held });
                }
                None => saves.of_mut(RealmId::MAIN).record_fluid(pos, local, None),
            }
        }
        if !cells.is_empty() {
            self.chunks.insert(pos, cells);
        }
    }

    /// The chunk `pos` left the world.
    pub(crate) fn unloaded(&mut self, pos: ChunkPos) {
        self.chunks.remove(&pos);
    }

    /// What the block of `pos` holds.
    pub(crate) fn get(&self, pos: BlockPos) -> Option<&FluidRecord> {
        let (chunk, local) = pos.split();
        Some(&self.chunks.get(&chunk)?.get(&local)?.held)
    }

    /// The block of `pos`, of the type `kind`, holds `amount` of `fluid` from now on: in the tick's batch.
    pub(crate) fn set(
        &mut self,
        (pos, kind): (BlockPos, BlockType),
        fluid: &str,
        amount: u32,
        saves: &mut ChunkSaves,
    ) {
        let Some(amount) = NonZeroU32::new(amount) else {
            self.clear(pos, saves);
            return;
        };
        let (chunk, local) = pos.split();
        let held = FluidRecord {
            fluid: fluid.to_owned(),
            amount,
        };
        saves
            .of_mut(RealmId::MAIN)
            .record_fluid(chunk, local, Some(held.clone()));
        let cells = self.chunks.entry(chunk).or_default();
        cells.insert(local, Kept { kind, held });
    }

    /// The block of `pos` holds nothing any more, if it held something.
    fn clear(&mut self, pos: BlockPos, saves: &mut ChunkSaves) {
        let (chunk, local) = pos.split();
        let Some(cells) = self.chunks.get_mut(&chunk) else {
            return;
        };
        if cells.remove(&local).is_some() {
            saves.of_mut(RealmId::MAIN).record_fluid(chunk, local, None);
        }
        if cells.is_empty() {
            self.chunks.remove(&chunk);
        }
    }

    /// Takes away what a block of another type held, for each of `records`, changes of the frame in the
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
