//! What the edits know of the blocks that hold stacks (ADR 0088): one is broken only once what its cell
//! holds was read, so that its stacks come out of it (ADR 0092). Whoever keeps the containers says which
//! blocks those are and which cells are known, reads what was asked and used, and says which blocks turn
//! into another state as the work done in them begins and ends.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_voxel::{BlockId, BlockPos};

/// Cells asked about in a frame, past which the rest wait for their next need.
const MAX_WANTED: usize = 256;

#[derive(Resource, Default, Debug)]
pub(crate) struct EditHolds {
    /// The blocks whose cells may hold stacks.
    pub(crate) blocks: BTreeSet<BlockId>,
    /// The cells of such a block whose stacks were read.
    pub(crate) known: BTreeSet<BlockPos>,
    /// Cells whose stacks are to be read: mined, broken or placed.
    pub(crate) wanted: Vec<BlockPos>,
    /// The blocks whose use opens a screen that shows nothing of them (ADR 0092).
    pub(crate) opening: BTreeSet<BlockId>,
    /// The blocks to turn into another state of theirs in the next frame: the cell, the block it holds,
    /// and what it becomes. Whoever asks looks whether it was done, and asks again.
    pub(crate) turned: Vec<(BlockPos, BlockId, BlockId)>,
    /// The players who used a block of either sort, with its cell, in order.
    pub(crate) used: Vec<(Entity, BlockPos)>,
}

impl EditHolds {
    /// Asks for the stacks of `cell` if `block`, which is there, may hold some.
    pub(crate) fn want(&mut self, block: BlockId, cell: BlockPos) {
        if self.blocks.contains(&block) && self.wanted.len() < MAX_WANTED {
            self.wanted.push(cell);
        }
    }

    /// Whether using `block` opens a screen.
    pub(crate) fn opens(&self, block: BlockId) -> bool {
        self.blocks.contains(&block) || self.opening.contains(&block)
    }

    /// Whether `block` may be broken out of `cell`: it holds no stacks, or those it holds are known.
    /// Otherwise they are asked for, so that the next try knows.
    pub(crate) fn may_break(&mut self, block: BlockId, cell: BlockPos) -> bool {
        let free = !self.blocks.contains(&block) || self.known.contains(&cell);
        if !free {
            self.want(block, cell);
        }
        free
    }
}
