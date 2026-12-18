//! Block updates (step B1-10b, ADR 0033, ADR 0029): a block that needs a support breaks when
//! the neighbour across its needed face stops offering a support covering its needed area
//! (`BlockRegistry::stands_on`, step B3-5a: the same rule as placing). Event-driven: every
//! applied change queues the neighbours whose needed face touches it (`dependents`: the cell
//! above for a flower, the cell in front for a wall mount), and the server checks at most
//! `block_updates_per_tick` queued cells a tick (`edit::FrameEdits::settle`). Nothing sweeps
//! the loaded world (INV-30): the cost follows the changes players make.
//!
//! A break is a change like an edit: the chunk marked modified, its cached message bumped, a
//! journal row in the tick's commit, a `BlockChanged` to the clients holding the chunk; and it
//! queues the cells standing on it in turn, so a column of supported blocks falls one cell per
//! check.
//! A chunk is re-encoded once per tick however many of its blocks broke (`settle`).
//!
//! A cell is checked once: it is not checked again until the cell it stands on changes. So a
//! block stays unsupported when its check is lost: a cell whose chunk, or the cell it stands
//! on, is not loaded when it is checked (never break on a guess), a full queue, a break that
//! would modify a new chunk past `max_modified_chunks`, or the queue itself at a stop or a
//! crash (it lives in memory). Catching those up when a chunk loads, the spawn area at
//! start-up included, is a later step (ADR 0029).

use std::collections::{BTreeSet, VecDeque};

use bevy::prelude::*;
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, BlockRegistry, Face};

/// Default of `block_updates_per_tick`.
pub const DEFAULT_BLOCK_UPDATES_PER_TICK: usize = 256;
/// Code ceiling of `block_updates_per_tick`.
pub const MAX_BLOCK_UPDATES_PER_TICK: usize = 4096;
/// Most cells waiting for their check; past it a new one is dropped and counted. A safety
/// bound only: the queue grows by at most six cells per change (`dependents`), and changes are
/// rate limited per player.
pub const MAX_QUEUED_BLOCK_UPDATES: usize = 65_536;

/// The cells to check, in the order their changes happened, each once.
#[derive(Resource, Default, Debug)]
pub struct BlockUpdates {
    queue: VecDeque<BlockPos>,
    queued: BTreeSet<BlockPos>,
    /// Blocks broken for want of a support, since the start.
    pub broken: u64,
    /// Cells dropped because the queue was full, since the start.
    pub dropped: u64,
    /// Breaks not made because they would have modified a new chunk past
    /// `max_modified_chunks` (the cell waits for a later change below it), since the start.
    pub capped: u64,
    warned_full: bool,
}

impl BlockUpdates {
    /// The block at `pos` changed: queue the cells its change may leave without a support.
    pub(crate) fn changed(&mut self, world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) {
        for cell in dependents(world, registry, pos) {
            self.push(cell);
        }
    }

    /// Queues `pos` itself (once until it is checked).
    pub(crate) fn push(&mut self, pos: BlockPos) {
        if self.queued.contains(&pos) {
            return;
        }
        if self.queue.len() >= MAX_QUEUED_BLOCK_UPDATES {
            self.dropped = self.dropped.saturating_add(1);
            if !self.warned_full {
                self.warned_full = true;
                warn!(
                    max = MAX_QUEUED_BLOCK_UPDATES,
                    "operator alert: the block update queue is full; changes past it are not \
                     checked for blocks losing their support"
                );
            }
            return;
        }
        self.queued.insert(pos);
        self.queue.push_back(pos);
    }

    /// The next cell to check.
    pub(crate) fn next(&mut self) -> Option<BlockPos> {
        let pos = self.queue.pop_front()?;
        self.queued.remove(&pos);
        Some(pos)
    }

    /// Cells waiting for their check.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// The cells next to `pos` whose block needs a support across the face touching `pos`: those
/// a change at `pos` may leave unsupported (at most six lookups; usually none or the cell
/// above).
pub fn dependents<'a>(
    world: &'a VoxelWorld,
    registry: &'a BlockRegistry,
    pos: BlockPos,
) -> impl Iterator<Item = BlockPos> + 'a {
    Face::ALL.into_iter().filter_map(move |face| {
        let cell = face.neighbor(pos);
        let block = world.block(cell)?;
        let need = registry.required_support(block)?;
        (need.face == face.opposite()).then_some(cell)
    })
}

/// Whether the block at `pos` lost its support: it needs one, and the neighbour across its
/// needed face is known and does not offer a support covering the needed area (a mixed cell
/// with its two parts together, step M6a). An unknown cell (not loaded, outside the world) is
/// never a reason to break.
pub fn unsupported(world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> bool {
    let Some(block) = world.block(pos) else {
        return false;
    };
    let Some(need) = registry.required_support(block) else {
        return false;
    };
    let across = need.face.neighbor(pos);
    across.is_in_world()
        && world
            .cell(across)
            .is_some_and(|neighbour| !registry.stands_on_cell(block, neighbour))
}

#[cfg(test)]
mod tests;
