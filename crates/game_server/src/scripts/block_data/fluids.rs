//! What a handler asks of the fluids that blocks keep (ADR 0098): each command is judged on what the block
//! will hold once what the call asked before is made, all of its amount or none, then made with the rest. A
//! script goes by no side of a block, but a block takes the fluids it accepts and no more than it keeps.

use game_script::{Command, Pos};
use game_sim::VoxelWorld;
use game_voxel::registry::BlockType;
use game_voxel::{BlockPos, BlockRegistry};

use super::Planned;
use crate::mechanisms::reservoirs::Reservoir;
use crate::mechanisms::{ReservoirRules, ReservoirUpdates};
use crate::world::{BlockFluids, RealmSaves};

/// What a block holds after a call, not made yet.
pub(super) struct Poured {
    pos: BlockPos,
    kind: BlockType,
    fluid: String,
    amount: u32,
}

impl Poured {
    /// Makes it so, and has the block and those beside look again.
    pub(super) fn make(
        self,
        fluids: &mut BlockFluids,
        updates: &mut ReservoirUpdates,
        saves: &mut RealmSaves<'_>,
    ) {
        fluids.set((self.pos, self.kind), &self.fluid, self.amount, saves);
        updates.changed(self.pos);
    }
}

/// A block that keeps a fluid, as the call leaves it.
struct Found<'r> {
    pos: BlockPos,
    kind: BlockType,
    own: &'r Reservoir,
    /// Which fluid, by name, and how much.
    held: Option<(String, u32)>,
}

impl Found<'_> {
    /// It with `amount` less of `fluid`; why not, in words.
    fn without(self, fluid: &str, amount: u32) -> Result<Poured, String> {
        let has = (self.held).map_or(0, |(held, has)| if held == fluid { has } else { 0 });
        let left = (has.checked_sub(amount))
            .ok_or_else(|| format!("the block holds {has} of that fluid, not so much"))?;
        Ok(Poured {
            pos: self.pos,
            kind: self.kind,
            fluid: fluid.to_owned(),
            amount: left,
        })
    }

    /// It with `amount` more of `fluid`; why not, in words.
    fn with(self, fluid: &str, amount: u32) -> Result<Poured, String> {
        let held = self.held.as_ref().map(|(held, has)| (held.as_str(), *has));
        let room = self.own.room(held, fluid);
        if room < amount {
            return Err(format!("the block takes {room} of that fluid, not so much"));
        }
        let had = held.map_or(0, |(_, had)| had);
        Ok(Poured {
            pos: self.pos,
            kind: self.kind,
            fluid: fluid.to_owned(),
            amount: had.saturating_add(amount),
        })
    }
}

impl Planned {
    /// Works into the plan what `command` asks; why it cannot be made, in words.
    pub(super) fn pour(
        &mut self,
        kept: (&BlockFluids, &ReservoirRules),
        cells: (&VoxelWorld, &BlockRegistry),
        command: &Command,
    ) -> Result<(), String> {
        let (_, rules) = kept;
        let known = |fluid: &str| match rules.source(fluid) {
            Some(_) => Ok(()),
            None => Err(format!("no fluid {fluid:?}")),
        };
        // One of none would name the fluid of a block without a drop of it.
        let some = |amount: u32| match amount {
            0 => Err("no amount of it".to_owned()),
            amount => Ok(amount),
        };
        match command {
            Command::FluidsPut(put) => {
                known(&put.fluid)?;
                let into = self.found(kept, cells, put.at)?;
                self.leave(into.with(&put.fluid, some(put.amount)?)?);
            }
            // Of any it holds, one the content has no more included.
            Command::FluidsTake(take) => {
                let from = self.found(kept, cells, take.at)?;
                self.leave(from.without(&take.fluid, some(take.amount)?)?);
            }
            Command::FluidsMove(moved) => {
                let amount = some(moved.amount)?;
                let from = self.found(kept, cells, moved.at)?;
                let into = self.found(kept, cells, moved.to)?;
                if from.pos == into.pos {
                    return Err("a block does not pour into itself".to_owned());
                }
                let held = from.held.as_ref().map(|(fluid, _)| fluid.clone());
                let fluid = held.ok_or("the block holds nothing")?;
                known(&fluid)?;
                // Both judged before either is changed.
                let (from, into) = (from.without(&fluid, amount)?, into.with(&fluid, amount)?);
                self.leave(from);
                self.leave(into);
            }
            _ => return Err("not about fluids".to_owned()),
        }
        Ok(())
    }

    fn leave(&mut self, poured: Poured) {
        self.poured.insert(poured.pos.split(), poured);
    }

    /// The block of `at` and what it holds, once what the call asked before is made.
    fn found<'r>(
        &self,
        (fluids, rules): (&BlockFluids, &'r ReservoirRules),
        (world, registry): (&VoxelWorld, &BlockRegistry),
        at: Pos,
    ) -> Result<Found<'r>, String> {
        let pos = BlockPos::new(at.x, at.y, at.z);
        if !pos.is_in_world() {
            return Err("the cell is past the world's edge".to_owned());
        }
        let cell = world.cell(pos).ok_or("the cell is not loaded")?;
        let placed = self.placed.get(&pos.split());
        let block = placed.map_or(cell.first, |placed| placed.block);
        let (own, kind) = (rules.reservoir(block).zip(registry.block_type(block)))
            .ok_or("no block there keeps a fluid")?;
        let held = match self.poured.get(&pos.split()) {
            Some(poured) if poured.amount == 0 => None,
            Some(poured) => Some((poured.fluid.clone(), poured.amount)),
            None if placed.is_some_and(|placed| placed.emptied) => None,
            None => fluids
                .get(pos)
                .map(|held| (held.fluid.clone(), held.amount.get())),
        };
        Ok(Found {
            pos,
            kind,
            own,
            held,
        })
    }
}

#[cfg(test)]
mod tests;
