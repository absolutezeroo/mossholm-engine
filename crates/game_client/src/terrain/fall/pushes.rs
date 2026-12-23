//! Blocks pushed or pulled one cell (step K22, ADR 0057): the client's picture of a
//! `WorldToClient::BlocksPushed`, drawn with what draws a fall ([`super::columns`]). The changes sent
//! after it put the blocks where they go at once, for collision, aim and edits alike; until their
//! copies get there, every chunk mesh draws the cells they came to as they were, or open when one of
//! them left it, and the copies slide at one speed. What a mover holds out slides from the mover's
//! own cell the first time, and back into it the last. A mover's next step may come before the
//! copies of the last one got there: its own leave from there, then.

use std::collections::BTreeMap;
use std::time::Duration;

use game_protocol::BlockPush;
use game_sim::{TICK_DURATION, VoxelWorld};
use game_voxel::{BlockId, BlockPos, Cell, Face, Light, MAX_LIGHT_LEVEL, ShownCell};

use super::FallSettings;
use super::columns::{DropContext, Drops, Way, brightest, emptied};

/// The longest a copy takes to slide, whatever the server says.
const MAX_SLIDE: Duration = Duration::from_secs(10);

impl Drops {
    /// The blocks of `push` go: copies them, and has the cells they come to drawn as they are.
    /// Before the changes that follow are applied to `world`.
    pub fn push(&mut self, push: &BlockPush, world: &VoxelWorld, by: &DropContext<'_>) {
        let light = |pos| by.light.light(pos);
        self.open_push(push, world, light, by.time.elapsed(), &by.settings);
    }

    fn open_push(
        &mut self,
        push: &BlockPush,
        world: &VoxelWorld,
        light: impl Fn(BlockPos) -> Option<Light>,
        now: Duration,
        settings: &FallSettings,
    ) {
        // Each cell once, whatever the server says.
        let left: BTreeMap<BlockPos, Cell> = push
            .left()
            .filter_map(|from| {
                let cell = if from == push.mover && push.out != BlockId::AIR {
                    Cell::single(push.out)
                } else {
                    world.cell(from)?
                };
                (cell.first != BlockId::AIR).then_some((from, cell))
            })
            .collect();
        let blocks: Vec<(BlockPos, Cell)> = left.iter().map(|(&at, &cell)| (at, cell)).collect();
        let duration = (TICK_DURATION * u32::from(push.ticks.max(1))).min(MAX_SLIDE);
        let way = Way::Side(push.toward);
        let Some(trip) = self.plan(&blocks, blocks.len(), way, duration, now, settings) else {
            return;
        };

        // The mover stays: its cell is only where its head comes out of.
        let leaves = |at: BlockPos| at != push.mover && left.contains_key(&at);
        // The blocks themselves are dark inside: lit by what is around them.
        let lit = left
            .keys()
            .flat_map(|&from| Face::ALL.map(|face| face.neighbor(from)))
            .filter(|at| !left.contains_key(at))
            .filter_map(|at| {
                let landing = self.landing(at).map(|landing| landing.shown.light);
                landing.or_else(|| light(at))
            })
            .reduce(brightest)
            .unwrap_or([0, 0, 0, MAX_LIGHT_LEVEL]);
        for &from in left.keys() {
            let pos = push.toward.neighbor(from);
            let (Some(cell), Some(fluid)) = (world.cell(pos), world.fluid(pos)) else {
                continue;
            };
            let shown = if leaves(pos) {
                emptied(pos, lit)
            } else {
                ShownCell {
                    pos,
                    cell,
                    fluid,
                    light: light(pos).unwrap_or(lit),
                }
            };
            self.awaits(shown, trip);
        }
        self.copy(blocks, trip, lit);
    }
}

#[cfg(test)]
mod tests;
