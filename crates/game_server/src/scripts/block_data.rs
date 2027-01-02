//! What a handler writes on blocks (`docs/specs/mod-data.md`). A call that writes data is made
//! together or not at all: what it asks of items, what it writes on blocks, and the blocks it set
//! on the cells it writes on before writing. A write is judged against the block the cell will
//! hold, then made once that block is there. So is what it asks of the fluids blocks keep
//! ([`fluids`]).

use crate::realm::Realms;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;
use game_script::{Asked, Command, Pos};
use game_sim::VoxelWorld;
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, LocalPos};

use self::fluids::Poured;
use super::commands::{About, Effect};
use super::items::Written;
use crate::edit::FrameEdits;
use crate::inventory::StackData;
use crate::mechanisms::networks::Networks;
use crate::mechanisms::{BlockUpdates, BlocksKeeping, MatchRules, ReservoirRules};
use crate::world::{BlockData, BlockDataLimits, BlockFluids, RealmSaves};

mod fluids;

#[derive(SystemParam)]
pub(super) struct BlockWrites<'w, 's> {
    lands: Realms<'w, 's, KeepingLand>,
    keeping: Option<Res<'w, BlocksKeeping>>,
    limits: Option<Res<'w, BlockDataLimits>>,
}

/// What the blocks of a realm keep.
#[derive(QueryData)]
#[query_data(mutable)]
pub(super) struct KeepingLand {
    data: Option<&'static mut BlockData>,
    fluids: Option<&'static mut BlockFluids>,
    updates: Option<&'static mut BlockUpdates>,
}

/// The writes of one call, not made yet: the last of each cell.
#[derive(Default)]
pub(super) struct Planned {
    cells: BTreeMap<(ChunkPos, LocalPos), Write>,
    /// The blocks the call sets before writing.
    placed: BTreeMap<(ChunkPos, LocalPos), Placed>,
    /// What the blocks it pours into and out of hold after it.
    poured: BTreeMap<(ChunkPos, LocalPos), Poured>,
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
    let cell = |at: &Pos| (at.realm.unwrap_or_default(), at.x, at.y, at.z);
    // The cells written on further down the call: a block set there is set first.
    let mut written_later = Vec::new();
    let mut together: Vec<bool> = (batch.iter().rev())
        .map(|asked| {
            let written = match &asked.command {
                Command::BlocksSetData(set) => vec![set.at],
                Command::BlocksSetLabel(set) => vec![set.at],
                Command::FluidsPut(put) => vec![put.at],
                Command::FluidsTake(take) => vec![take.at],
                Command::FluidsMove(moved) => vec![moved.at, moved.to],
                _ => Vec::new(),
            };
            if !written.is_empty() {
                written_later.extend(written.iter().map(cell));
                return true;
            }
            match &asked.command {
                Command::BlocksSet(set) => transaction || written_later.contains(&cell(&set.at)),
                command => About::of(command).effect == Effect::Stacks,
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
            self.poured.remove(&at);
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
    fn write(self, data: &mut BlockData, saves: &mut RealmSaves<'_>) {
        for write in self.cells.into_values() {
            let bytes = write.data.map(|data| data.bytes().into());
            data.set(write.pos, write.kind, bytes, saves);
        }
    }
}

impl BlockWrites<'_, '_> {
    /// The table of `realm` and its networks, shared with what reads them for the scripts.
    pub(super) fn shared(&self, realm: RealmId) -> (BlockData, Networks) {
        let land = self.lands.get(realm);
        let (data, updates) = land.map_or((None, None), |land| (land.data, land.updates));
        let networks = updates.map(|updates| updates.networks.clone());
        (
            data.cloned().unwrap_or_default(),
            networks.unwrap_or_default(),
        )
    }

    /// The fluids the blocks of `realm` hold, moved out while the scripts read them: [`Self::give_back`].
    pub(super) fn lend(&mut self, realm: RealmId) -> BlockFluids {
        let fluids = self.lands.get_mut(realm).and_then(|land| land.fluids);
        fluids.map_or_else(BlockFluids::default, |mut fluids| {
            std::mem::take(fluids.bypass_change_detection())
        })
    }

    pub(super) fn give_back(&mut self, realm: RealmId, lent: BlockFluids) {
        if let Some(mut fluids) = self.lands.get_mut(realm).and_then(|land| land.fluids) {
            *fluids.bypass_change_detection() = lent;
        }
    }

    /// Which blocks keep a fluid, and how, and the structures blocks are the cores of: the same in every realm.
    pub(super) fn rules(&self) -> (Arc<ReservoirRules>, Arc<MatchRules>) {
        let updates = self.lands.get(RealmId::MAIN).and_then(|land| land.updates);
        updates.map_or_else(Default::default, |updates| {
            let (reservoirs, matches) = (&updates.reservoirs.rules, &updates.matches.rules);
            (Arc::clone(reservoirs), Arc::clone(matches))
        })
    }

    /// Takes away what the blocks changed in `frame`, of the realm of `saves`, kept, before anything reads it.
    pub(super) fn follow(
        &mut self,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        saves: &mut RealmSaves<'_>,
    ) {
        let Some(mut land) = self.lands.get_mut(saves.realm()) else {
            return;
        };
        if let Some(data) = land.data.as_deref_mut() {
            frame.follow_block_data(data, registry, saves);
        }
        if let Some(fluids) = land.fluids.as_deref_mut() {
            frame.follow_block_fluids(fluids, registry, saves);
        }
    }

    /// [`Planned::work_out`], where blocks keep data, in `realm`.
    pub(super) fn work_out(
        &self,
        planned: &mut Planned,
        realm: RealmId,
        cells: (&VoxelWorld, &BlockRegistry),
        pos: BlockPos,
        value: (&str, Option<&[u8]>),
        saving: bool,
        written: &mut (Written, usize),
    ) -> Result<(), String> {
        let data = self.lands.get(realm).and_then(|land| land.data);
        let (Some(data), Some(keeping), Some(limits)) = (data, &self.keeping, &self.limits) else {
            return Err("blocks keep no data here".to_owned());
        };
        if !saving {
            return Err("the world cannot be saved now".to_owned());
        }
        planned.work_out((data, keeping, limits), cells, pos, value, written)
    }

    /// Works into `planned` what `command` asks of the fluids that blocks keep in `realm`.
    pub(super) fn pour(
        &self,
        planned: &mut Planned,
        realm: RealmId,
        cells: (&VoxelWorld, &BlockRegistry),
        command: &Command,
        saving: bool,
    ) -> Result<(), String> {
        let land = self.lands.get(realm);
        let kept = land.and_then(|land| land.fluids.zip(land.updates));
        let Some((fluids, updates)) = kept else {
            return Err("blocks keep no fluid here".to_owned());
        };
        if !saving {
            return Err("the world cannot be saved now".to_owned());
        }
        planned.pour((fluids, &updates.reservoirs.rules), cells, command)
    }

    /// Makes what was worked out in the realm of `frame` and `saves`, the blocks set before being there.
    pub(super) fn commit(
        &mut self,
        mut planned: Planned,
        frame: &mut FrameEdits,
        registry: &BlockRegistry,
        saves: &mut RealmSaves<'_>,
    ) {
        self.follow(frame, registry, saves);
        let Some(mut land) = self.lands.get_mut(saves.realm()) else {
            return;
        };
        let poured = std::mem::take(&mut planned.poured);
        // Looked at first: a mutable access marks them changed.
        if !poured.is_empty()
            && let (Some(fluids), Some(updates)) = (&mut land.fluids, &mut land.updates)
        {
            for held in poured.into_values() {
                held.make(fluids, &mut updates.reservoirs, saves);
            }
        }
        if let Some(data) = land.data.as_deref_mut() {
            planned.write(data, saves);
        }
    }
}

#[cfg(test)]
mod tests;
