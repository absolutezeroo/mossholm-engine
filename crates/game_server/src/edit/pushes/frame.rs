//! The pushes of a frame (step K22): a block that is not where it wants to be, found as the frame's
//! blocks settle ([`FrameEdits::settle`]), makes its next step in one set of changes, or none
//! ([`FrameEdits::push_on`]).

use bevy::log::debug;
use game_sim::writes_obstruct;
use game_voxel::{BlockPos, Cell};

use super::super::falls::{NotMade, Settling};
use super::super::updates::Judges;
use super::super::{BlockUpdates, FlowContext, FrameEdits};
use super::Judged;

impl FrameEdits {
    /// Judges the block at `pos`, one that pushes and is not where it wants to be, and makes its
    /// next step when nothing stops it: one set of changes, or none when the modified chunks have
    /// no room for all of it. `waited`: its delay is over. What it leaves to judge goes to
    /// `judges`. Returns what it cost of the tick's checks: one for each cell it changes, or that
    /// stops it.
    pub(in crate::edit) fn push_on(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        settling: &Settling<'_>,
        pos: BlockPos,
        waited: bool,
        judges: Judges,
    ) -> usize {
        if updates.pushes.has_turn(pos) {
            return 1;
        }
        let (world, registry) = (&*ctx.world, ctx.registry);
        let judged = settling.pushes.judge(
            registry,
            pos,
            waited,
            |at| world.cell(at),
            |writes| writes_obstruct(world, registry, writes, settling.bodies.boxes()),
        );
        let after = |ticks: u32| ctx.now.saturating_add(ticks.max(1));
        let plan = match judged {
            Judged::Rests => return 1,
            Judged::Waits(ticks) => {
                updates.pushes.delay(pos, after(ticks));
                return 1;
            }
            Judged::Unknown(chunk) => {
                updates.pushes.park(pos, chunk);
                return 1;
            }
            Judged::Stopped(cells) => {
                let cost = cells.len().max(1);
                updates.pushes.stop(pos, cells);
                return cost;
            }
            Judged::Body(cost) => {
                updates.pushes.put_off = updates.pushes.put_off.saturating_add(1);
                updates.pushes.delay(pos, after(settling.push_retry_ticks));
                return cost;
            }
            Judged::Steps(plan) => plan,
        };
        let cost = plan.writes.len();
        let changes: Vec<(BlockPos, Cell)> = plan
            .writes
            .iter()
            .copied()
            .filter(|&(at, cell)| world.cell(at) != Some(cell))
            .collect();
        let due = after(plan.ticks);
        match self.make_together(ctx, &changes) {
            Ok(()) => {}
            Err(NotMade::NoRoom) => {
                updates.pushes.refused = updates.pushes.refused.saturating_add(1);
                // Judged again when a modified chunk unloads (ADR 0038), never on a timer.
                updates.catch_up.hold(pos);
                return cost;
            }
            Err(NotMade::NotCached) => return cost,
        }
        let pushes = &mut updates.pushes;
        pushes.made = pushes.made.saturating_add(1);
        pushes.moved = pushes.moved.saturating_add(plan.moved as u64);
        pushes.broken = pushes.broken.saturating_add(plan.broken as u64);
        pushes.steps(pos, due);
        debug!(
            ?pos,
            moved = plan.moved,
            broken = plan.broken,
            "blocks pushed"
        );
        let changed: Vec<BlockPos> = changes.iter().map(|&(at, _)| at).collect();
        updates.left(ctx.world, registry, &changed, judges);
        for &(at, cell) in &changes {
            // Nothing says that what holds it is where it came.
            if registry.held_faces(cell.first) != 0 {
                updates.owe(at, judges);
            }
        }
        cost
    }
}
