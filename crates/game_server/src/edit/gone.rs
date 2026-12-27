//! The blocks a frame takes away, each with how it went (ADR 0092). The edits only say it: what a block
//! gives, and what becomes of the stacks it held, is for whoever changes items, which reads it once the frame
//! is journaled. So a block put back, or never taken, gives nothing.

use std::sync::Arc;

use bevy::prelude::Entity;
use game_content::blocks::Way;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ItemTypeId};

use super::FrameEdits;

/// A block that is where it was no more, or one that a rule has give something.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Gone {
    /// Where it was, or where it broke when it came down.
    pub pos: BlockPos,
    /// Its state, as it last stood.
    pub block: BlockId,
    pub way: Way,
    pub by: Option<Breaker>,
    pub gives: Gives,
}

/// The player who broke it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Breaker {
    pub player: Entity,
    /// The tool that did the work, when the block takes time: the player had one as it started.
    pub tool: Option<ItemTypeId>,
    /// Whether its mode has blocks go at once: what is in its hand then did the work, whatever that takes.
    pub at_once: bool,
}

/// What comes out of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Gives {
    /// Nothing: it was turned into another, or is a part of a block whose first part gives for all.
    Nothing,
    /// What its file says.
    Own,
    /// What this table of the packs says.
    Table(Arc<str>),
    /// One of this item, whatever the packs say of the block: what its player had no room for.
    One(ItemTypeId),
}

impl FrameEdits {
    /// The cell `pos` held `old` and holds `new`: each part of the first that is not in the second went
    /// `way`, and gives what its file says.
    pub(crate) fn went(
        &mut self,
        registry: &BlockRegistry,
        pos: BlockPos,
        [old, new]: [Cell; 2],
        way: Way,
        by: Option<Breaker>,
    ) {
        let stays = [new.first, new.second];
        for block in [old.first, old.second] {
            if block == BlockId::AIR || stays.contains(&block) {
                continue;
            }
            // A block of several cells is one block: its first part gives for all of them.
            let first = registry.as_part(block, 0);
            let gives = if first.is_none_or(|first| first == registry.canonical(block)) {
                Gives::Own
            } else {
                Gives::Nothing
            };
            self.gone.push(Gone {
                pos,
                block,
                way,
                by,
                gives,
            });
        }
    }

    /// The block `block` of the cell `pos` was turned into another, or a rule of it says to give something:
    /// it `gives` that.
    pub(crate) fn turned(&mut self, pos: BlockPos, block: BlockId, gives: Gives) {
        if block != BlockId::AIR {
            self.gone.push(Gone {
                pos,
                block,
                way: Way::Changed,
                by: None,
                gives,
            });
        }
    }

    /// The blocks gone since the last taking, in order.
    pub(crate) fn take_gone(&mut self) -> Vec<Gone> {
        std::mem::take(&mut self.gone)
    }
}

#[cfg(test)]
mod tests;
