//! The blocks that keep a fluid (ADR 0098), in a frame: those whose time has come move some, from one to
//! another or out of and into the world, just before the fluids flow ([`FrameEdits::pour`]); then each whose
//! level is another shows it, before the blocks settle, so that the signal it gives is this tick's
//! ([`FrameEdits::show_fluids`]). What the frame changes afterwards is followed at its end
//! ([`FrameEdits::follow_reservoirs`]).
//!
//! A move is whole or not at all: what leaves a block is what enters the other, in the tick's batch, and a
//! source is taken from the world before it is counted, or counted off before it is made.

use std::sync::Arc;

use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{Aabb, BlockId, BlockPos};

use super::flow::flow_messages;
use super::scheduled::Changing;
use crate::edit::{FlowContext, FrameEdits};
use crate::mechanisms::flow::Write;
use crate::mechanisms::reservoirs::{Reservoir, SOURCE, SOURCE_AMOUNT, Way, Went};
use crate::mechanisms::timed::alone;
use crate::mechanisms::trace::Cause;
use crate::mechanisms::{ReservoirLimits, ReservoirRules, ReservoirUpdates};
use crate::protected::Areas;
use crate::world::{BlockFluids, ChunkSaves};

/// Ticks before a source that could not be taken or made, for want of room among the modified chunks, is
/// tried again.
const REFUSED_RETRY: u64 = TICK_HZ as u64;

/// What blocks hold, and who is told of it.
pub(crate) struct Held<'a> {
    pub fluids: &'a mut BlockFluids,
    pub saves: &'a mut ChunkSaves,
}

impl Held<'_> {
    /// What the block of `pos` holds: which fluid, by name, and how much.
    fn at(&self, pos: BlockPos) -> Option<(&str, u32)> {
        let held = self.fluids.get(pos)?;
        Some((held.fluid.as_str(), held.amount.get()))
    }

    /// Whether some of what `giver` holds, up to `most`, went into `taker`.
    fn pass(
        &mut self,
        ctx: &FlowContext<'_>,
        rules: &ReservoirRules,
        (giver, from): (BlockPos, BlockId),
        (taker, to, into): (BlockPos, BlockId, &Reservoir),
        most: u32,
    ) -> bool {
        let Some((fluid, has)) = self.at(giver) else {
            return false;
        };
        // One the content has no more stays where it is.
        if rules.source(fluid).is_none() {
            return false;
        }
        let there = self.at(taker);
        let amount = most.min(has).min(into.room(there, fluid));
        let kinds = ctx
            .registry
            .block_type(from)
            .zip(ctx.registry.block_type(to));
        let Some((from, to)) = kinds.filter(|_| amount > 0) else {
            return false;
        };
        let (fluid, had) = (fluid.to_owned(), there.map_or(0, |(_, had)| had));
        let (left, now) = (has.saturating_sub(amount), had.saturating_add(amount));
        self.fluids.set((giver, from), &fluid, left, self.saves);
        self.fluids.set((taker, to), &fluid, now, self.saves);
        true
    }
}

impl FrameEdits {
    /// Has the blocks whose time has come by `clock` move what they hold, as many as the tick has room for.
    /// Right before [`Self::flow`], which tells the sources they took and made with its own changes.
    pub(crate) fn pour(
        &mut self,
        ctx: &mut FlowContext<'_>,
        reservoirs: &mut ReservoirUpdates,
        held: &mut Held<'_>,
        areas: Option<&Areas>,
        limits: ReservoirLimits,
        clock: u64,
    ) {
        if reservoirs.rules.is_empty() {
            return;
        }
        self.follow_reservoirs(ctx.world, reservoirs);
        self.follow_block_fluids(held.fluids, ctx.registry, held.saves);
        // Nothing moves that could not be journaled: what is due then is done once it can be.
        if self.not_saving {
            return;
        }
        let start = self.records.len();
        reservoirs.plan(clock);
        let rules = Arc::clone(&reservoirs.rules);
        for _ in 0..limits.moves {
            let Some((pos, way)) = reservoirs.due(clock) else {
                break;
            };
            let block = reservoirs.state(pos);
            let went = block.map_or(Went::Nothing, |block| {
                let own = (pos, block, way);
                self.pour_at(ctx, reservoirs, &rules, held, areas, own, clock)
            });
            reservoirs.went((pos, way), went, clock);
        }
        let made = start..self.records.len();
        self.poured = made.len();
        let records = self.records.get(made.clone()).unwrap_or_default();
        self.flowed = flow_messages(records, &vec![true; made.len()]);
        self.flow_records = made;
    }

    /// The move of the block `block` of `pos`, that `way`: with the first of its sides that lets one.
    #[expect(
        clippy::too_many_arguments,
        reason = "the frame's, the tick's and the block's, each of its own"
    )]
    fn pour_at(
        &mut self,
        ctx: &mut FlowContext<'_>,
        reservoirs: &mut ReservoirUpdates,
        rules: &ReservoirRules,
        held: &mut Held<'_>,
        areas: Option<&Areas>,
        (pos, block, way): (BlockPos, BlockId, Way),
        clock: u64,
    ) -> Went {
        let Some((own, does)) = (rules.reservoir(block)).and_then(|own| Some((own, own.way(way)?)))
        else {
            return Went::Nothing;
        };
        let mut refused = false;
        for &side in &does.sides {
            let cell = side.neighbor(pos);
            if !cell.is_in_world() {
                continue;
            }
            let other = alone(ctx.world, cell).and_then(|id| Some((id, rules.reservoir(id)?)));
            let other = other.filter(|(_, other)| {
                other.lets(side.opposite(), way == Way::Drains)
                    && areas.is_none_or(|areas| areas.lets_through(pos, cell))
            });
            if let Some((there, other)) = other {
                let (giver, taker) = match way {
                    Way::Draws => ((cell, there), (pos, block, own)),
                    Way::Drains => ((pos, block), (cell, there, other)),
                };
                if held.pass(ctx, rules, giver, taker, does.amount) {
                    reservoirs.changed(cell);
                    reservoirs.changed(pos);
                    return Went::Moved;
                }
            }
            if !does.sources || areas.is_some_and(|areas| !areas.lets_flow(pos, cell)) {
                continue;
            }
            let moved = match way {
                Way::Draws => self.take_source(ctx, held, (pos, block, own), cell),
                Way::Drains => self.make_source(ctx, rules, held, (pos, block), cell),
            };
            match moved {
                Some(true) => {
                    reservoirs.changed(pos);
                    return Went::Moved;
                }
                Some(false) => refused = true,
                None => {}
            }
        }
        if refused {
            Went::Later(clock.saturating_add(REFUSED_RETRY))
        } else {
            Went::Nothing
        }
    }

    /// Takes the source that lies in `cell` into the block of `pos`: whether it could, `None` when there is
    /// none, or no room for all of it.
    fn take_source(
        &mut self,
        ctx: &mut FlowContext<'_>,
        held: &mut Held<'_>,
        (pos, block, own): (BlockPos, BlockId, &Reservoir),
        cell: BlockPos,
    ) -> Option<bool> {
        let registry = ctx.registry;
        let lies = ctx.world.fluid(cell)?;
        if registry.fluid(lies) != Some(SOURCE) {
            return None;
        }
        let name = registry.type_name(registry.block_type(lies)?)?;
        let there = held.at(pos);
        if own.room(there, name) < SOURCE_AMOUNT {
            return None;
        }
        let kind = registry.block_type(block)?;
        let now = there
            .map_or(0, |(_, had)| had)
            .saturating_add(SOURCE_AMOUNT);
        let taken = self.write_fluid(ctx, cell, BlockId::AIR);
        if taken {
            held.fluids.set((pos, kind), name, now, held.saves);
        }
        Some(taken)
    }

    /// Makes a source in `cell` of what the block of `pos` holds: whether it could, `None` when it holds
    /// less than one, or when the fluid may not be there or is a source already.
    fn make_source(
        &mut self,
        ctx: &mut FlowContext<'_>,
        rules: &ReservoirRules,
        held: &mut Held<'_>,
        (pos, block): (BlockPos, BlockId),
        cell: BlockPos,
    ) -> Option<bool> {
        let registry = ctx.registry;
        let (fluid, has) = held.at(pos)?;
        let left = has.checked_sub(SOURCE_AMOUNT)?;
        let source = rules.source(fluid)?;
        let lies = ctx.world.fluid(cell)?;
        let another = lies != BlockId::AIR
            && (registry.block_type(lies) != registry.block_type(source)
                || registry.fluid(lies) == Some(SOURCE));
        if another || !registry.fits_fluid(ctx.world.cell(cell)?, source) {
            return None;
        }
        let kind = registry.block_type(block)?;
        let fluid = fluid.to_owned();
        let made = self.write_fluid(ctx, cell, source);
        if made {
            held.fluids.set((pos, kind), &fluid, left, held.saves);
        }
        Some(made)
    }

    /// Writes the fluid of `cell` as a flow does; whether it was.
    fn write_fluid(&mut self, ctx: &mut FlowContext<'_>, cell: BlockPos, fluid: BlockId) -> bool {
        // No block changes, so no body is asked of; each of these records is of a fluid alone.
        self.apply(ctx, Write::Fluid(cell, fluid), &[], &mut Vec::new())
    }

    /// Changes the blocks whose level is another than what they hold, as many as the tick has room for. No
    /// block closes on one of `bodies`.
    pub(crate) fn show_fluids(
        &mut self,
        ctx: &mut FlowContext<'_>,
        reservoirs: &mut ReservoirUpdates,
        held: &mut Held<'_>,
        limits: ReservoirLimits,
        clock: u64,
        bodies: &[Aabb],
    ) {
        if self.not_saving || reservoirs.rules.is_empty() {
            return;
        }
        self.follow_reservoirs(ctx.world, reservoirs);
        self.follow_block_fluids(held.fluids, ctx.registry, held.saves);
        let rules = Arc::clone(&reservoirs.rules);
        for _ in 0..limits.moves {
            let Some(pos) = reservoirs.next_unseen(clock) else {
                break;
            };
            let Some((id, own)) = reservoirs
                .state(pos)
                .and_then(|id| Some((id, rules.reservoir(id)?)))
            else {
                continue;
            };
            let amount = held.at(pos).map_or(0, |(_, amount)| amount);
            let Some((level, to)) = own.showing(amount) else {
                continue;
            };
            if level == own.level {
                continue;
            }
            let first = self.records.len();
            let changing = self.change(ctx, bodies, pos, id, to);
            let states = (pos, [id, to]);
            self.note_change(ctx, bodies, states, Cause::Filled, first, &changing);
            if matches!(changing, Changing::Later) {
                reservoirs.put_off(pos, clock.saturating_add(limits.retry_ticks.into()));
            }
        }
    }

    /// What is kept of the blocks that keep a fluid follows what the frame wrote since the last call: those
    /// beside a cell it changed look again, a block or a fluid having come or gone there.
    pub(crate) fn follow_reservoirs(
        &mut self,
        world: &VoxelWorld,
        reservoirs: &mut ReservoirUpdates,
    ) {
        if reservoirs.rules.is_empty() {
            return;
        }
        for record in self.records.iter().skip(self.kept) {
            reservoirs.settled(record.pos, alone(world, record.pos));
        }
        self.kept = self.records.len();
    }
}

#[cfg(test)]
mod tests;
