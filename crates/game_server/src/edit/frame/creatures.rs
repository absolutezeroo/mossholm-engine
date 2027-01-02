//! What creatures do to blocks (the steps `breaks` and `opens` of a deed, ADR 0097): asked for as they think, done here at the next frame as
//! changes of it like any other, and answered. Never in an area that mods protect nor around the spawn point where nothing
//! harms, nor to what holds stacks or may not be broken.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_content::blocks::Way;
use game_protocol::CreatureId;
use game_sim::{resolve_break, standing_parts};
use game_voxel::{Aabb, BlockFlags, BlockId, BlockPos, Cell, Face, SubBlockPos};

use super::FlowContext;
use super::scheduled::Changing;
use crate::edit::FrameEdits;

/// How many creatures work in a frame: the others wait for the next.
const MOST_AT_ONCE: usize = 32;

/// What one does to a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WorksOn {
    Breaks,
    /// As a player who uses it.
    Opens,
}

/// What a creature asks for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Work {
    pub by: CreatureId,
    /// Which of what it asked for this is: it may have given up and asked again.
    pub number: u32,
    /// Where its feet are.
    pub from: SubBlockPos,
    /// Each with the block it saw there: what another did since is not undone.
    pub cells: Vec<(BlockPos, BlockId)>,
    pub does: WorksOn,
}

/// What creatures ask of the blocks, and what came of it.
#[derive(Component, Default, Debug)]
pub(crate) struct CreatureWorks {
    pub asked: Vec<Work>,
    /// Whether each did something of what it asked.
    pub done: Vec<(Work, bool)>,
}

impl FrameEdits {
    /// Does what creatures asked for where `may` lets them, `true` being to use what is there; `kept`: the blocks that hold stacks.
    pub(in crate::edit) fn work_for_creatures(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        works: &mut CreatureWorks,
        may: impl Fn(BlockPos, bool) -> bool,
        kept: Option<&BTreeSet<BlockId>>,
    ) {
        let now = works.asked.len().min(MOST_AT_ONCE);
        for work in works.asked.drain(..now) {
            let mut done = false;
            for &(at, seen) in &work.cells {
                let Some(block) = alone_in(ctx, at).filter(|&block| block == seen) else {
                    continue;
                };
                if self.not_saving {
                    continue;
                }
                done |= match work.does {
                    WorksOn::Breaks => {
                        let may = |at| may(at, false);
                        self.broken_by_creature(ctx, bodies, (at, block), may, kept)
                    }
                    WorksOn::Opens => {
                        let may = |at| may(at, true);
                        self.opened_by_creature(ctx, bodies, (at, block, work.from), may)
                    }
                };
            }
            works.done.push((work, done));
        }
    }

    /// The block of `at` goes, with its other parts, and gives what a crushed one does. It leaves what one that a player breaks does;
    /// what stood on it stays, as no collapse follows but a player's break (ADR 0045).
    fn broken_by_creature(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        (at, block): (BlockPos, BlockId),
        may: impl Fn(BlockPos) -> bool,
        kept: Option<&BTreeSet<BlockId>>,
    ) -> bool {
        let holds = kept.is_some_and(|kept| kept.contains(&block));
        if holds || !ctx.registry.is(block, BlockFlags::BREAKABLE) {
            return false;
        }
        let mut parts = vec![(at, block)];
        parts.extend(standing_parts(ctx.world, ctx.registry, block, at));
        if !parts.iter().all(|&(at, _)| may(at)) {
            return false;
        }
        let Ok(changes) = resolve_break(ctx.world, ctx.registry, at, block, bodies) else {
            return false;
        };
        if self.make_together(ctx, &changes).is_err() {
            return false;
        }
        // The same cells in the same order: the one struck, then the other parts.
        for ((at, block), (_, left)) in parts.into_iter().zip(changes) {
            let cells = [Cell::single(block), left];
            self.went(ctx.registry, at, cells, Way::Crushed, None);
        }
        true
    }

    /// The block of `at` changes as if a player who stands at `from` used it: a press of a side, or away from there.
    fn opened_by_creature(
        &mut self,
        ctx: &mut FlowContext<'_>,
        bodies: &[Aabb],
        (at, block, from): (BlockPos, BlockId, SubBlockPos),
        may: impl Fn(BlockPos) -> bool,
    ) -> bool {
        let registry = ctx.registry;
        let in_front = (registry.front_face(block)).is_some_and(|front| {
            apart(front.neighbor(at), from) < apart(front.opposite().neighbor(at), from)
        });
        let pressed = || {
            let mut sides = Face::ALL.into_iter();
            sides.find_map(|side| registry.pressed(block, side))
        };
        let to = registry.swung(block, in_front).or_else(pressed);
        let Some(to) = to.filter(|&to| to != block) else {
            return false;
        };
        let parts = standing_parts(ctx.world, registry, block, at);
        if !may(at) || !parts.iter().all(|&(at, _)| may(at)) {
            return false;
        }
        let made = matches!(self.change(ctx, bodies, at, block, to), Changing::Made(_));
        if made {
            self.answered.pressed(at);
        }
        made
    }
}

/// The block that the cell `at` holds alone.
fn alone_in(ctx: &FlowContext<'_>, at: BlockPos) -> Option<BlockId> {
    let cell = ctx.world.cell(at).filter(|cell| !cell.is_mixed())?;
    (cell.first != BlockId::AIR).then_some(cell.first)
}

/// How far the feet `from` are from the middle of `cell`, squared, on the ground.
fn apart(cell: BlockPos, from: SubBlockPos) -> i64 {
    let corner = SubBlockPos::from_block(cell);
    let half = i64::from(game_voxel::SUB_BLOCK_UNITS / 2);
    let along = |corner: i32, from: i32| {
        let far = i64::from(corner) + half - i64::from(from);
        far.saturating_mul(far)
    };
    along(corner.x, from.x).saturating_add(along(corner.z, from.z))
}

#[cfg(test)]
mod tests;
