//! The pushes of a frame: a block that is not where it wants to be, found as the frame's
//! blocks settle ([`FrameEdits::settle`]), makes its next step in one set of changes, or none
//! ([`FrameEdits::push_on`]).

use std::collections::BTreeSet;

use bevy::log::debug;
use game_content::blocks::Way;
use game_protocol::{BlockPush, MAX_PUSHED_CELLS};
use game_sim::writes_obstruct;
use game_voxel::{BlockId, BlockPos, Cell, ChunkPos};

use super::falls::{NotMade, Settling};
use crate::edit::{FlowContext, FrameEdits};
use crate::mechanisms::BlockUpdates;
use crate::mechanisms::Judges;
use crate::mechanisms::pushes::{Judged, Plan};
use crate::mechanisms::trace::{Hindrance, Outcome};

// What one push moves, and its mover's head, are told whole.
const _: () = assert!(game_content::blocks::MAX_PUSH_STRENGTH as usize + 1 == MAX_PUSHED_CELLS);

/// What clients are told of the step `plan` of the mover at `pos` before its changes, and the chunks
/// it leaves or comes to; `None` when nothing goes.
fn told(pos: BlockPos, plan: &Plan) -> Option<(BTreeSet<ChunkPos>, BlockPush)> {
    if plan.left.is_empty() {
        return None;
    }
    // Bounded by the content far under this.
    let ticks = u16::try_from(plan.ticks).unwrap_or(u16::MAX);
    let push = BlockPush::new(pos, plan.toward, ticks, plan.out, plan.left.iter().copied())?;
    let chunks = plan
        .left
        .iter()
        .flat_map(|&at| [at, plan.toward.neighbor(at)])
        .map(BlockPos::chunk)
        .collect();
    Some((chunks, push))
}

impl FrameEdits {
    /// Judges the block at `pos`, one that pushes and is not where it wants to be, and makes its
    /// next step when nothing stops it: one set of changes, or none when the modified chunks have
    /// no room for all of it. `waited`: its delay is over. What it leaves to judge goes to
    /// `judges`. Returns what it cost of the tick's checks: one for each cell it changes, or that
    /// stops it, and for each block looked at that does not come.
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
        let mover = world.block(pos);
        let judged = settling.pushes.judge(
            registry,
            (pos, world.edge()),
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
            Judged::Unknown(chunk, cost) => {
                self.note_push(registry, pos, mover, Outcome::Waits(chunk));
                updates.pushes.park(pos, chunk);
                return cost.max(1);
            }
            Judged::Stopped(cells, by) => {
                self.note_push(registry, pos, mover, Outcome::Stopped(by));
                let cost = cells.len().max(1);
                updates.pushes.stop(pos, cells);
                return cost;
            }
            Judged::Body(cost) => {
                self.note_push(registry, pos, mover, Outcome::PutOff(Hindrance::Body));
                updates.pushes.put_off = updates.pushes.put_off.saturating_add(1);
                updates.pushes.delay(pos, after(settling.push_retry_ticks));
                return cost;
            }
            Judged::Steps(plan) => plan,
        };
        let cost = plan.cost;
        let changes: Vec<(BlockPos, Cell)> = plan
            .writes
            .iter()
            .copied()
            .filter(|&(at, cell)| world.cell(at) != Some(cell))
            .collect();
        let due = after(plan.ticks);
        let first = self.records.len();
        match self.make_together(ctx, &changes) {
            Ok(()) => {}
            Err(NotMade::NoRoom) => {
                updates.pushes.refused = updates.pushes.refused.saturating_add(1);
                // Judged again when a modified chunk unloads (ADR 0038), never on a timer.
                updates.catch_up.hold(pos);
                self.note_push(registry, pos, mover, Outcome::PutOff(Hindrance::Room));
                return cost;
            }
            Err(NotMade::NotCached) => return cost,
        }
        self.notes.say(first..self.records.len());
        let pushed = Outcome::Pushed {
            moved: plan.moved,
            broken: plan.broken.len(),
            without: plan.without,
        };
        self.note_push(registry, pos, mover, pushed);
        self.note_moved(registry, pos, &changes, &plan.broken);
        for &(at, cell) in &plan.broken {
            let cells = [cell, Cell::single(BlockId::AIR)];
            self.went(registry, at, cells, Way::Crushed, None);
        }
        let pushes = &mut updates.pushes;
        pushes.made = pushes.made.saturating_add(1);
        pushes.moved = pushes.moved.saturating_add(plan.moved as u64);
        pushes.broken = pushes.broken.saturating_add(plan.broken.len() as u64);
        pushes.steps(pos, due);
        if let Some((chunks, push)) = told(pos, &plan) {
            self.fallen.tell_push(chunks, push);
        }
        debug!(
            ?pos,
            moved = plan.moved,
            broken = plan.broken.len(),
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
