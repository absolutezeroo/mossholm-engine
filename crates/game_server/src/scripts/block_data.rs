//! What a handler writes on blocks (`docs/specs/mod-data.md`). A call that writes data is made
//! together or not at all: what it asks of items, what it writes on blocks, and the blocks it set
//! on the cells it writes on before writing. A write is judged against the block the cell will
//! hold, then made once that block is there.

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_script::{Asked, Command};
use game_sim::VoxelWorld;
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, LocalPos};

use super::items::{Written, is_about_items};
use crate::edit::FrameEdits;
use crate::inventory::StackData;
use crate::mechanisms::BlocksKeeping;
use crate::world::{BlockData, BlockDataLimits, ChunkSaves};

#[derive(SystemParam)]
pub(super) struct BlockWrites<'w> {
    data: Option<ResMut<'w, BlockData>>,
    keeping: Option<Res<'w, BlocksKeeping>>,
    limits: Option<Res<'w, BlockDataLimits>>,
}

/// The writes of one call, not made yet: the last of each cell.
#[derive(Default)]
pub(super) struct Planned {
    cells: BTreeMap<(ChunkPos, LocalPos), Write>,
    /// The blocks the call sets before writing.
    placed: BTreeMap<(ChunkPos, LocalPos), Placed>,
}

struct Placed {
    block: BlockId,
    /// A block of another type was set there on the way: what the cell kept is gone.
    emptied: bool,
}

struct Write {
    pos: BlockPos,
    kind: BlockType,
    data: Option<StackData>,
}

/// What `batch`, a call that writes data or opens a transaction, asks that is made together,
/// then the rest, each in the order asked. In a `transaction` every block it sets is of the
/// first part.
pub(super) fn part(batch: Vec<Asked>, transaction: bool) -> (Vec<Asked>, Vec<Asked>) {
    // The cells written on further down the call: a block set there is set first.
    let mut written_later = Vec::new();
    let mut together: Vec<bool> = (batch.iter().rev())
        .map(|asked| {
            let written = match &asked.command {
                Command::BlocksSetData(set) => Some(set.at),
                Command::BlocksSetLabel(set) => Some(set.at),
                _ => None,
            };
            if let Some(at) = written {
                written_later.push((at.x, at.y, at.z));
                return true;
            }
            match &asked.command {
                Command::BlocksSet(set) => {
                    transaction || written_later.contains(&(set.at.x, set.at.y, set.at.z))
                }
                command => is_about_items(command),
            }
        })
        .collect();
    together.reverse();
    let (first, rest): (Vec<_>, Vec<_>) =
        (batch.into_iter().zip(together)).partition(|&(_, together)| together);
    let bare = |part: Vec<(Asked, bool)>| -> Vec<Asked> {
        part.into_iter().map(|(asked, _)| asked).collect()
    };
    (bare(first), bare(rest))
}

impl Planned {
    /// The call sets `to` on `pos` before what it writes next.
    pub(super) fn places(
        &mut self,
        (world, registry): (&VoxelWorld, &BlockRegistry),
        pos: BlockPos,
        to: BlockId,
    ) {
        let at = pos.split();
        let before = (self.placed.get(&at).map(|placed| placed.block))
            .or_else(|| world.cell(pos).map(|cell| cell.first));
        let other = before.and_then(|block| registry.block_type(block)) != registry.block_type(to);
        if other {
            self.cells.remove(&at);
        }
        let placed = self.placed.entry(at).or_insert(Placed {
            block: to,
            emptied: false,
        });
        placed.block = to;
        placed.emptied |= other;
    }

    /// Works into the plan the write of `value`, what the pack `pack` keeps on the block of
    /// `pos`; why it cannot be made, in words.
    fn work_out(
        &mut self,
        (data, keeping, limits): (&BlockData, &BlocksKeeping, &BlockDataLimits),
        (world, registry): (&VoxelWorld, &BlockRegistry),
        pos: BlockPos,
        (pack, value): (&str, Option<&[u8]>),
        (written, most): &mut (Written, usize),
    ) -> Result<(), String> {
        if !pos.is_in_world() {
            return Err("the cell is past the world's edge".to_owned());
        }
        let cell = world.cell(pos).ok_or("the cell is not loaded")?;
        let at = pos.split();
        let placed = self.placed.get(&at);
        let kind = keeping.kind_of(registry, placed.map_or(cell.first, |placed| placed.block))?;
        let old = match self.cells.get(&at) {
            Some(write) => write.data.clone(),
            None if placed.is_some_and(|placed| placed.emptied) => None,
            None => data.get(world, registry, pos).map(StackData::new),
        };
        let new = StackData::with(old.as_ref(), pack, value);
        if new == old && !self.cells.contains_key(&at) {
            return Ok(());
        }
        let bytes = |data: &Option<StackData>| data.as_ref().map_or(0, |data| data.bytes().len());
        let size = bytes(&new);
        // What is past a limit already may still shrink.
        if size > bytes(&old) {
            if size > limits.block_bytes {
                return Err("more data than a block may keep".to_owned());
            }
            let (chunk, local) = at;
            let planned_beside = (self.cells.iter())
                .filter(|((of, other), _)| *of == chunk && *other != local)
                .map(|(_, write)| bytes(&write.data));
            // What the cells of this call keep now is not what they will.
            let emptied = (self.placed.iter())
                .filter(|(_, placed)| placed.emptied)
                .map(|(at, _)| at);
            let replaced: BTreeSet<LocalPos> = (self.cells.keys().chain(emptied))
                .filter(|(of, _)| *of == chunk)
                .map(|&(_, other)| other)
                .chain([local])
                .collect();
            let kept_beside = (replaced.iter()).fold(data.chunk_bytes(chunk), |total, &other| {
                total.saturating_sub(data.cell_bytes(chunk, other))
            });
            let beside = planned_beside.fold(kept_beside, usize::saturating_add);
            if beside.saturating_add(size) > limits.chunk_bytes {
                return Err("more data than the blocks of one chunk may keep".to_owned());
            }
        }
        // A label is its pack's writes too.
        let writer = pack.trim_start_matches('~');
        written.add(writer, value.map_or(0, <[u8]>::len), *most)?;
        self.cells.insert(
            at,
            Write {
                pos,
                kind,
                data: new,
            },
        );
        Ok(())
    }

    /// Makes the writes, the cells holding the blocks they were worked out for.
    fn write(self, data: &mut BlockData, saves: &mut ChunkSaves) {
        for write in self.cells.into_values() {
            let bytes = write.data.map(|data| data.bytes().into());
            data.set(write.pos, write.kind, bytes, saves);
        }
    }
}

impl BlockWrites<'_> {
    /// The table, shared with what reads it for the scripts.
    pub(super) fn shared(&self) -> BlockData {
        self.data.as_deref().cloned().unwrap_or_default()
    }

    /// Takes away what the blocks changed this frame kept, before anything reads it.
    pub(super) fn follow(
        &mut self,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        if let Some(data) = self.data.as_deref_mut() {
            frame.follow_block_data(data, registry, saves);
        }
    }

    /// [`Planned::work_out`], where blocks keep data.
    pub(super) fn work_out(
        &self,
        planned: &mut Planned,
        cells: (&VoxelWorld, &BlockRegistry),
        pos: BlockPos,
        value: (&str, Option<&[u8]>),
        saving: bool,
        written: &mut (Written, usize),
    ) -> Result<(), String> {
        let (Some(data), Some(keeping), Some(limits)) = (&self.data, &self.keeping, &self.limits)
        else {
            return Err("blocks keep no data here".to_owned());
        };
        if !saving {
            return Err("the world cannot be saved now".to_owned());
        }
        planned.work_out((data, keeping, limits), cells, pos, value, written)
    }

    /// Makes what was worked out, the blocks set before being there.
    pub(super) fn commit(
        &mut self,
        planned: Planned,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        self.follow(frame, registry, saves);
        if let Some(data) = self.data.as_deref_mut() {
            planned.write(data, saves);
        }
    }
}

#[cfg(test)]
mod tests;
