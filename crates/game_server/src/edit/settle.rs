//! What a frame settles after its requests: the blocks that lost their support, broken one by one
//! or coming down as a collapse.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_content::blocks::Way;
use game_protocol::WorldToClient;
use game_sim::{Applied, EditError, Tick, obstructs_player, stands_at};
use game_voxel::{Aabb, BlockId, BlockPos, Cell, ChunkPos, Face, registry::Loss};

use super::frame::FlowContext;
use super::frame::{Bodies, Settling};
use super::outcome::collapse_messages;
use super::{Collapsed, EditContext, Editor, FrameEdits};
use crate::mechanisms::SettleBudget;
use crate::mechanisms::collapse::Plan;
use crate::mechanisms::{BlockUpdates, CollapseRules, Judges, Support, dependents, support_of};
use crate::world::ChunkMessages;

impl FrameEdits {
    /// After the accepted break `applied` by `editor` (ADR 0045): when it broke a member of a
    /// structure ([`CollapseRules`]), every part no longer held falls in this frame, as one
    /// event: all or nothing against the modified chunks' bounds (each chunk it changes either
    /// modified already, or room for all of them, under the server's cap and the editor's
    /// quota), every cell a change of the frame (revision, journal row, sky), sent as one
    /// `StructureCollapsed` then `BlocksChanged` per chunk. Past the cap, or refused, only the
    /// broken cell broke. Bounded by the cap: the flood and the stamps read at most a few
    /// cells per cell of it, all in loaded chunks.
    pub(crate) fn collapse_from(
        &mut self,
        ctx: &mut EditContext<'_>,
        messages: &mut ChunkMessages,
        rules: &mut CollapseRules,
        applied: &Applied,
        editor: Option<Editor>,
        max_cells: usize,
    ) {
        // What a break writes: nothing, or what the block leaves in its place (ADR 0033), which
        // holds the structure or not as any block there does.
        let left = ctx.registry.left_by(applied.old.first, Loss::Broken);
        let broke = [BlockId::AIR, left].map(Cell::single);
        if rules.is_empty() || !broke.contains(&applied.new) || applied.old.second != BlockId::AIR {
            return;
        }
        let world = &*ctx.world;
        let plan = rules.plan(
            ctx.registry,
            applied.pos,
            applied.old.first,
            max_cells,
            |pos| world.cell(pos),
        );
        let cells: Vec<BlockPos> = match plan {
            Plan::Nothing => return,
            Plan::OverCap => {
                rules.over_cap = rules.over_cap.saturating_add(1);
                debug!(cut = ?applied.pos, "a structure past its cap: only the cut broke");
                return;
            }
            Plan::Falls { members, owned } => members.into_iter().chain(owned).collect(),
        };
        let chunks: BTreeSet<ChunkPos> = cells.iter().map(|pos| pos.chunk()).collect();
        let new = chunks
            .iter()
            .filter(|&&chunk| !ctx.residency.is_modified(chunk))
            .count();
        let within_quota = editor.is_none_or(|editor| {
            ctx.residency.modified_by(editor.player).saturating_add(new) <= ctx.caps.per_client
        });
        let admitted = within_quota
            && ctx.residency.modified_len().saturating_add(new) <= ctx.caps.global
            // Checked before anything changes, as for an edit.
            && chunks.iter().all(|&chunk| messages.revision(chunk).is_some());
        if !admitted {
            rules.not_admitted = rules.not_admitted.saturating_add(1);
            debug!(
                cut = ?applied.pos,
                cells = cells.len(),
                chunks = chunks.len(),
                "a collapse past the modified chunks' bounds: only the cut broke"
            );
            return;
        }
        let start = self.records.len();
        for &pos in &cells {
            let before = ctx.world.cell(pos);
            if ctx.world.set_block(pos, BlockId::AIR).is_none() {
                continue;
            }
            if let Some(before) = before {
                let cells = [before, Cell::single(BlockId::AIR)];
                self.went(ctx.registry, pos, cells, Way::Unsupported, None);
            }
            ctx.residency
                .mark_modified_by(pos.chunk(), editor.map(|editor| editor.player));
            // An emptied cell keeps its fluid (ADR 0047).
            let fluid = ctx.world.fluid(pos).unwrap_or(BlockId::AIR);
            let empty = Cell::single(BlockId::AIR);
            let cells = [before.unwrap_or(empty), empty];
            self.record(messages, pos, cells, fluid);
        }
        rules.made = rules.made.saturating_add(1);
        rules.cells = rules.cells.saturating_add(cells.len() as u64);
        self.collapsed(
            start,
            WorldToClient::StructureCollapsed {
                cut: applied.pos,
                toward: toward(applied.pos, editor),
                seed: collapse_seed(applied.pos, ctx.now),
            },
        );
    }

    /// The records from `start` on are one collapse, told by `event`.
    pub(super) fn collapsed(&mut self, start: usize, event: WorldToClient) {
        let records = self.records.get(start..).unwrap_or_default();
        self.collapses.push(Collapsed {
            messages: collapse_messages(event, records),
            records: start..self.records.len(),
        });
    }

    /// The frame's consequences (the owner's choice of
    /// 2026-12-17): the cells standing on each **direct** change of the frame (the players'
    /// edits; `mechanisms::dependents`) are judged now, after every edit of the frame,
    /// whatever the budget, so whether a block breaks never depends on the server's load (and a
    /// support removed and put back within one frame holds it); this is bounded by the edits,
    /// themselves rate limited. A break queues the cells standing on it: the longer cascades go
    /// through `updates`, at most `budget.updates` checks a tick, each judged when checked. A
    /// break is a change of the frame (chunk marked modified, revision bumped, journal row,
    /// `BlockChanged`). Nothing while the world cannot be saved: every cell waits in the queue.
    ///
    /// A block that falls (ADR 0045) is judged from the queue only, each block brought
    /// down counting as one check: those whose turn has come first, with half of the
    /// checks, then the queue. So is a block that pushes (ADR 0057), each cell it changes
    /// counting as one: those whose turn has come take half of what the falls left, and the queue
    /// has one check at least. What is done is taken off `budget`. `bodies`: the players' boxes, which no
    /// block comes in.
    pub(crate) fn settle(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        budget: &mut SettleBudget,
        bodies: &[Aabb],
    ) {
        let changed: Vec<BlockPos> = self.records.iter().map(|record| record.pos).collect();
        updates.wake_pushes(ctx.world, &changed, Judges::Queue);
        if self.not_saving {
            for &pos in &changed {
                updates.changed(ctx.world, ctx.registry, pos);
            }
            return;
        }
        // The cells whose needed face touches a direct change, judged on the
        // frame's final world.
        let direct: BTreeSet<BlockPos> = self
            .records
            .iter()
            .flat_map(|record| dependents(ctx.world, ctx.registry, record.pos))
            .collect();
        updates.push_falling(ctx.world, ctx.registry, &changed);
        let start = self.records.len();
        let settling = Settling {
            falls: std::sync::Arc::clone(&updates.falls.rules),
            limits: budget.falls,
            pushes: std::sync::Arc::clone(&updates.pushes.rules),
            push_retry_ticks: budget.push_retry_ticks,
            bodies: Bodies::new(bodies),
        };
        for pos in direct {
            if self.break_if_unsupported(ctx, updates, bodies, pos) {
                updates.changed(ctx.world, ctx.registry, pos);
            }
        }
        let least = budget.updates.min(1);
        let left = &mut budget.updates;
        let mut turns = left.div_ceil(2);
        for pos in updates.falls.turns.due(ctx.now, turns) {
            if turns == 0 {
                // The falls before it took the tick's share: at the next one.
                updates.falls.turns.add(pos, ctx.now);
                continue;
            }
            let cost = self.come_down(ctx, updates, &settling, pos, true, Judges::Queue);
            turns = turns.saturating_sub(cost);
            *left = left.saturating_sub(cost);
        }
        // One at least, however much the falls took.
        let mut turns = left.div_ceil(2).max(least);
        for pos in updates.pushes.turns.due(ctx.now, turns) {
            if turns == 0 {
                updates.pushes.turns.add(pos, ctx.now);
                continue;
            }
            let cost = match updates.pushes.turn(pos, ctx.now) {
                Some(waited) => self.push_on(ctx, updates, &settling, pos, waited, Judges::Queue),
                None => 1,
            };
            turns = turns.saturating_sub(cost);
            *left = left.saturating_sub(cost);
        }
        // Whatever the turns took, the queue goes on.
        *left = (*left).max(least);
        while *left > 0
            && let Some(pos) = updates.next()
        {
            *left = left.saturating_sub(self.judge(ctx, updates, &settling, pos, Judges::Queue));
        }
        // Then the checks owed by chunks that loaded (ADR 0038), with a budget of their own:
        // never ahead of the players' cascades. Their consequences stay in the catch-up.
        let caught_up = self.records.len();
        let left = &mut budget.catch_up;
        while *left > 0
            && let Some(pos) = updates.catch_up.next()
        {
            updates.catch_up.checks = updates.catch_up.checks.saturating_add(1);
            *left = left.saturating_sub(self.judge(ctx, updates, &settling, pos, Judges::CatchUp));
        }
        // Each change may free a block that pushes, or be one: judged from the next tick on.
        let settled = [
            (start..caught_up, Judges::Queue),
            (caught_up..self.records.len(), Judges::CatchUp),
        ];
        for (records, judges) in settled {
            let records = self.records.get(records).unwrap_or_default();
            let changed: Vec<BlockPos> = records.iter().map(|record| record.pos).collect();
            updates.wake_pushes(ctx.world, &changed, judges);
        }
        self.tell_falls(start);
    }

    /// Judges the block at `pos`: it breaks when it lost its support, makes its next step when it
    /// pushes and is not where it wants to be, or comes down when nothing is under it. What stood
    /// on it is then to be judged by `judges`. What it cost of the tick's checks, at least one
    /// ([`Self::push_on`], [`Self::come_down`]).
    fn judge(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        settling: &Settling<'_>,
        pos: BlockPos,
        judges: Judges,
    ) -> usize {
        if self.break_if_unsupported(ctx, updates, settling.bodies.boxes(), pos) {
            if judges == Judges::CatchUp {
                updates.catch_up.breaks = updates.catch_up.breaks.saturating_add(1);
            }
            updates.left(ctx.world, ctx.registry, &[pos], judges);
            return 1;
        }
        let cell = ctx.world.cell(pos);
        if cell.is_some_and(|cell| settling.pushes.owes(cell)) {
            return self.push_on(ctx, updates, settling, pos, false, judges);
        }
        self.come_down(ctx, updates, settling, pos, false, judges)
    }

    /// Breaks the block at `pos` if it lost its support or a part beside it of the block it is a
    /// part of (`mechanisms::support_of`), leaving what its
    /// type names in its place where that stands and holds none of the `bodies`, within the
    /// modified chunks' memory bound; whether it broke (the caller queues the cells standing on
    /// it: the cascade queue, or the catch-up for a caught-up break). A cell whose needed
    /// neighbour is not loaded waits for it (`SupportCatchUp::park`); one the cap refuses is
    /// held until a modified chunk unloads (`SupportCatchUp::hold`).
    fn break_if_unsupported(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        bodies: &[Aabb],
        pos: BlockPos,
    ) -> bool {
        match support_of(ctx.world, ctx.registry, pos) {
            Support::Lost => {}
            Support::Unknown(chunk) => {
                updates.catch_up.park(pos, chunk);
                return false;
            }
            Support::Nothing | Support::Stands => return false,
        }
        let old = ctx.world.block(pos).unwrap_or(BlockId::AIR);
        let mut left = ctx.registry.left_by(old, Loss::Unsupported);
        match stands_at(ctx.world, ctx.registry, left, pos) {
            Ok(true) => {}
            // Known once that chunk is there, as the support of the block itself.
            Err(EditError::NotLoaded(across)) => {
                updates.catch_up.park(pos, across.chunk());
                return false;
            }
            Ok(false) | Err(_) => left = BlockId::AIR,
        }
        if left != BlockId::AIR
            && obstructs_player(ctx.world, ctx.registry, pos, Cell::single(left), bodies)
        {
            left = BlockId::AIR;
        }
        let chunk = pos.chunk();
        // The modified chunks' memory bound holds for breaks too: one that would modify a new
        // chunk past it is not made (counted); the cell is held and judged again when a
        // modified chunk unloads (ADR 0038).
        if !ctx.residency.is_modified(chunk) && ctx.residency.modified_len() >= ctx.caps.global {
            updates.capped = updates.capped.saturating_add(1);
            // Judged again when a modified chunk unloads (ADR 0038), never on a timer.
            updates.catch_up.hold(pos);
            return false;
        }
        // Checked before the world changes, as for an edit.
        if ctx.messages.revision(chunk).is_none() {
            error!(
                ?chunk,
                "a loaded chunk has no cached message: block left unbroken"
            );
            return false;
        }
        // An emptied cell keeps its fluid (ADR 0047).
        let cell = Cell::single(left);
        let Some((before, [_, fluid])) = ctx.world.write_cell(ctx.registry, pos, cell) else {
            return false;
        };
        updates.broken = updates.broken.saturating_add(1);
        debug!(?pos, ?old, ?left, "block broken for want of a support");
        // As an edit: the chunk must not unload before the break is saved.
        ctx.residency.mark_modified_by(chunk, None);
        self.record(ctx.messages, pos, [before, cell], fluid);
        self.went(ctx.registry, pos, [before, cell], Way::Unsupported, None);
        true
    }
}

/// The side a structure cut at `cut` falls to: away from its editor, along the axis it
/// stands farther on (east without an editor).
pub(super) fn toward(cut: BlockPos, editor: Option<Editor>) -> Face {
    let Some(editor) = editor else {
        return Face::PosX;
    };
    let feet = editor.feet.block();
    let (dx, dz) = (
        i64::from(cut.x) - i64::from(feet.x),
        i64::from(cut.z) - i64::from(feet.z),
    );
    match (dx.abs() >= dz.abs(), dx >= 0, dz >= 0) {
        (true, true, _) => Face::PosX,
        (true, false, _) => Face::NegX,
        (false, _, true) => Face::PosZ,
        (false, _, false) => Face::NegZ,
    }
}

/// A collapse's draw for its animation: a hash of where and when it fell.
fn collapse_seed(cut: BlockPos, now: Tick) -> u32 {
    (cut.x as u32).wrapping_mul(0x9E37_79B1)
        ^ (cut.y as u32).wrapping_mul(0x85EB_CA77)
        ^ (cut.z as u32).wrapping_mul(0xC2B2_AE3D)
        ^ now.0
}
