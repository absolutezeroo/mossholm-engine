//! The blocks that move stacks by themselves (ADR 0095), at the end of a frame: what is kept of them follows
//! what it wrote. What they move is the item system's, later in the tick.

use game_sim::VoxelWorld;

use crate::edit::FrameEdits;
use crate::mechanisms::MoverUpdates;
use crate::mechanisms::timed::alone;

impl FrameEdits {
    /// What is kept of the blocks that move stacks follows what the frame wrote since the last call: those
    /// beside a cell it changed look again, a container having come or gone there.
    pub(crate) fn follow_movers(&mut self, world: &VoxelWorld, movers: &mut MoverUpdates) {
        if movers.rules.is_empty() {
            return;
        }
        for record in self.records.iter().skip(self.moved) {
            movers.settled(record.pos, alone(world, record.pos));
        }
        self.moved = self.records.len();
    }
}
