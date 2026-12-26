//! What the edits know of the blocks that hold stacks (ADR 0088): one is broken only once its
//! cell is known to hold none. Whoever keeps the containers says which blocks those are and
//! which cells are empty, and reads what was asked and used.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_voxel::{BlockId, BlockPos};

/// Cells asked about in a frame, past which the rest wait for their next need.
const MAX_WANTED: usize = 256;

#[derive(Resource, Default, Debug)]
pub(crate) struct EditHolds {
    /// The blocks whose cells may hold stacks.
    pub(crate) blocks: BTreeSet<BlockId>,
    /// The cells of such a block known to hold none.
    pub(crate) empty: BTreeSet<BlockPos>,
    /// Cells whose stacks are to be read: mined, broken or placed.
    pub(crate) wanted: Vec<BlockPos>,
    /// The players who used such a block, with its cell, in order.
    pub(crate) used: Vec<(Entity, BlockPos)>,
}

impl EditHolds {
    /// Asks for the stacks of `cell` if `block`, which is there, may hold some.
    pub(crate) fn want(&mut self, block: BlockId, cell: BlockPos) {
        if self.blocks.contains(&block) && self.wanted.len() < MAX_WANTED {
            self.wanted.push(cell);
        }
    }

    /// Whether `block` may be broken out of `cell`: it holds nothing, or is known to hold
    /// nothing. Otherwise its stacks are asked for, so that the next try knows.
    pub(crate) fn may_break(&mut self, block: BlockId, cell: BlockPos) -> bool {
        let free = !self.blocks.contains(&block) || self.empty.contains(&cell);
        if !free {
            self.want(block, cell);
        }
        free
    }
}
