//! The falls of a frame: a block found with nothing under it, as its blocks settle
//! ([`FrameEdits::settle`]), comes down with the run above it in one set of changes, or not at
//! all ([`FrameEdits::come_down`]); then what clients are told of it
//! ([`FrameEdits::tell_falls`]).

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use bevy::log::{debug, error};
use game_content::blocks::Way;
use game_protocol::{BlockPush, BoundedList, FallenColumn, MAX_FALLEN_COLUMNS, WorldToClient};
use game_sim::obstructs_player;
use game_voxel::{Aabb, BlockId, BlockPos, Cell, ChunkPos};

use crate::edit::outcome::{block_changed, blocks_changed};
use crate::edit::{FlowContext, FrameEdits};
use crate::mechanisms::EditRecord;
use crate::mechanisms::falls::{Again, FallLimits, FallRules, Judged, Stage};
use crate::mechanisms::{BlockUpdates, PushRules};
use crate::mechanisms::{Judges, dependents};

/// The players' boxes, and the cells they stand in, worked out when first asked for.
#[derive(Debug)]
pub(crate) struct Bodies<'a> {
    boxes: &'a [Aabb],
    cells: OnceCell<BTreeSet<BlockPos>>,
}

impl<'a> Bodies<'a> {
    pub(crate) fn new(boxes: &'a [Aabb]) -> Self {
        Self {
            boxes,
            cells: OnceCell::new(),
        }
    }

    /// The players' boxes.
    pub(crate) fn boxes(&self) -> &'a [Aabb] {
        self.boxes
    }

    /// Whether a player is in the cell `pos`.
    fn stand_in(&self, pos: BlockPos) -> bool {
        !self.boxes.is_empty()
            && self
                .cells
                .get_or_init(|| self.boxes.iter().flat_map(|body| body.cells()).collect())
                .contains(&pos)
    }
}

/// What the blocks of one frame settle by: those that come down, and those that push (ADR 0057).
#[derive(Debug)]
pub(crate) struct Settling<'a> {
    pub falls: Arc<FallRules>,
    pub limits: FallLimits,
    pub pushes: Arc<PushRules>,
    /// Ticks before a push a player is in the way of is tried again.
    pub push_retry_ticks: u32,
    pub bodies: Bodies<'a>,
}

/// Why a set of changes was not made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::edit) enum NotMade {
    /// It would take more chunks than the world may modify by itself.
    NoRoom,
    /// One of its chunks has no cached message (logged: never expected).
    NotCached,
}

/// Blocks of the frame that went together.
#[derive(Debug)]
enum Went {
    /// One of a fall, from its lowest on.
    Down(FallenColumn),
    /// A push (ADR 0057), with the chunks its blocks leave or come to.
    Pushed(BTreeSet<ChunkPos>, BlockPush),
}

impl Went {
    /// Whether a client that holds the chunks for which `holds` is true sees some of it.
    fn is_seen(&self, holds: impl Fn(ChunkPos) -> bool) -> bool {
        match self {
            Self::Down(FallenColumn {
                bottom,
                height,
                distance,
            }) => {
                let at = |y: i32| BlockPos::new(bottom.x, y, bottom.z).chunk();
                let lowest = at(bottom.y.saturating_sub(i32::from(*distance)));
                let highest = at(bottom
                    .y
                    .saturating_add(i32::from(*height))
                    .saturating_sub(1));
                (lowest.y..=highest.y).any(|y| holds(ChunkPos::new(lowest.x, y, lowest.z)))
            }
            Self::Pushed(chunks, _) => chunks.iter().any(|&chunk| holds(chunk)),
        }
    }
}

/// What the clients are told of the frame's falls and pushes, kept until it is sent.
#[derive(Default, Debug)]
pub(crate) struct Fallen {
    /// In the order they were made: each leaves from where those before it left the blocks.
    went: Vec<Went>,
    /// The records each fall wrote, and each push.
    records: Vec<Range<usize>>,
    /// The records of the settling they are among, and their messages, each with its chunk.
    settled: Range<usize>,
    messages: Vec<(ChunkPos, WorldToClient)>,
}

impl Fallen {
    /// Tells the clients that hold one of `chunks` of `push`.
    pub(in crate::edit) fn tell_push(&mut self, chunks: BTreeSet<ChunkPos>, push: BlockPush) {
        self.went.push(Went::Pushed(chunks, push));
    }

    /// The records [`Self::messages`] stand for; empty without a fall or a push.
    pub(crate) fn settled(&self) -> Range<usize> {
        self.settled.clone()
    }

    /// What a client holding the chunks for which `holds` is true is told: the falls and the
    /// pushes that touch one of them, in the order they were made, then every change of the
    /// settling in those chunks.
    pub(crate) fn told(&self, holds: impl Fn(ChunkPos) -> bool, out: &mut Vec<WorldToClient>) {
        let seen: Vec<&Went> = self
            .went
            .iter()
            .filter(|went| went.is_seen(&holds))
            .collect();
        // Falls that follow each other go in one message, each push in its own.
        let both_fall = |a: &&Went, b: &&Went| matches!((a, b), (Went::Down(_), Went::Down(_)));
        for run in seen.chunk_by(both_fall) {
            let columns: Vec<FallenColumn> = run
                .iter()
                .filter_map(|went| match went {
                    Went::Down(column) => Some(*column),
                    Went::Pushed(..) => None,
                })
                .collect();
            out.extend(
                columns
                    .chunks(MAX_FALLEN_COLUMNS)
                    .filter_map(|part| BoundedList::new(part.to_vec()))
                    .map(|columns| WorldToClient::ColumnsFell { columns }),
            );
            out.extend(run.iter().filter_map(|went| match went {
                Went::Down(_) => None,
                Went::Pushed(_, push) => Some(WorldToClient::BlocksPushed { push: push.clone() }),
            }));
        }
        let held = self.messages.iter().filter(|(chunk, _)| holds(*chunk));
        out.extend(held.map(|(_, message)| message.clone()));
    }
}

impl FrameEdits {
    /// Judges the block at `pos`, one that falls, and brings it down with those above it when
    /// nothing is under it: one set of changes, or none when the modified chunks have no room for
    /// all of it, or a player is in the way. `hung`: it hung its time already. What it leaves to
    /// judge goes to `judges`. Returns what it cost of the tick's checks: the blocks of its run
    /// when they were to come down, or one, each for its [`FallRules::weight`].
    pub(in crate::edit) fn come_down(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        settling: &Settling<'_>,
        pos: BlockPos,
        hung: bool,
        judges: Judges,
    ) -> usize {
        let world = &*ctx.world;
        let Some(cell) = world.cell(pos).filter(|&cell| settling.falls.falls(cell)) else {
            updates.falls.resume(pos);
            return 1;
        };
        let weight = settling.falls.weight(cell);
        let stage = updates.falls.stage(pos, hung);
        let judged = settling.falls.judge(
            ctx.registry,
            pos,
            settling.limits,
            stage,
            |at| world.cell(at).zip(world.fluid(at)),
            |at| settling.bodies.stand_in(at),
        );
        let retry = ctx.now.saturating_add(settling.limits.retry_ticks.max(1));
        // Drawn when it is found held by nothing: never again once it hung, or on its way.
        let yields = stage != Stage::Stood || settling.falls.yields(cell, pos, ctx.now);
        let plan = match judged {
            Judged::Stays => {
                updates.falls.resume(pos);
                return weight;
            }
            Judged::Hangs(_) | Judged::Body | Judged::Falls(_) if !yields => return weight,
            Judged::Unknown(chunk) => {
                updates.catch_up.park(pos, chunk);
                return weight;
            }
            Judged::Hangs(ticks) => {
                let due = ctx.now.saturating_add(ticks);
                updates.falls.turns.add(pos, due);
                return weight;
            }
            Judged::Body => {
                updates.falls.put_off(pos, retry);
                return weight;
            }
            Judged::Falls(plan) => plan,
        };
        let cost = plan.cells.saturating_mul(weight);
        let changes: Vec<(BlockPos, Cell)> = plan
            .writes
            .iter()
            .map(|(&at, &block)| (at, Cell::single(block)))
            .filter(|&(at, cell)| world.cell(at) != Some(cell))
            .collect();
        if changes.is_empty() {
            // Landed where it was stopped, as it was.
            updates.falls.resume(pos);
            return cost;
        }
        // No block that lands closes a neighbour's shape on a player.
        if changes.iter().any(|&(at, cell)| {
            obstructs_player(world, ctx.registry, at, cell, settling.bodies.boxes)
        }) {
            updates.falls.put_off(pos, retry);
            return cost;
        }
        // What stood under it, which it lands on and takes the place of.
        let crushed: Vec<(BlockPos, [Cell; 2])> = (changes.iter())
            .filter(|(at, _)| at.y < pos.y)
            .filter_map(|&(at, cell)| Some((at, [world.cell(at)?, cell])))
            .collect();
        match self.make_together(ctx, &changes) {
            Ok(()) => {}
            Err(NotMade::NoRoom) => {
                updates.falls.refused = updates.falls.refused.saturating_add(1);
                // Judged again when a modified chunk unloads (ADR 0038), never on a timer.
                updates.catch_up.hold(pos);
                return cost;
            }
            Err(NotMade::NotCached) => return cost,
        }
        let columns = plan.columns.iter().copied().map(Went::Down);
        self.fallen.went.extend(columns);
        for &(at, block) in &plan.broken {
            let cells = [Cell::single(block), Cell::single(BlockId::AIR)];
            self.went(ctx.registry, at, cells, Way::Landed, None);
        }
        for (at, cells) in crushed {
            self.went(ctx.registry, at, cells, Way::Crushed, None);
        }
        let falls_made = &mut updates.falls;
        falls_made.made = falls_made.made.saturating_add(1);
        falls_made.cells = falls_made.cells.saturating_add(plan.cells as u64);
        falls_made.broken = falls_made.broken.saturating_add(plan.broken.len() as u64);
        updates.falls.resume(pos);
        debug!(
            ?pos,
            cells = plan.cells,
            broken = plan.broken.len(),
            "blocks came down"
        );
        for &(at, cell) in &changes {
            for owed in dependents(ctx.world, ctx.registry, at) {
                updates.owe(owed, judges);
            }
            // What it turned into may need a support of its own.
            if ctx.registry.required_support(cell.first).is_some() {
                updates.owe(at, judges);
            }
        }
        // Of those that fall, only the one over the run lost what it stood on: the run's own
        // blocks landed on each other.
        updates.owe_falling(ctx.world, plan.over, judges);
        let left: Vec<BlockPos> = (pos.y..plan.over.y)
            .map(|y| BlockPos::new(pos.x, y, pos.z))
            .collect();
        updates.owe_leaning(ctx.world, ctx.registry, &left, judges);
        if let Some((at, _)) = plan.again {
            updates.falls.stop(at);
        }
        match plan.again {
            None => {}
            Some((at, Again::Distance)) => {
                updates.falls.turns.add(at, ctx.now.saturating_add(1));
            }
            Some((at, Again::Body)) => updates.falls.put_off(at, retry),
            Some((at, Again::Unknown(chunk))) => updates.catch_up.park(at, chunk),
        }
        cost
    }

    /// Writes `changes`, each of a loaded cell, as one set clients are told of together: every one
    /// of them, or none when the modified chunks have no room for all of it. No player pays for
    /// what the world does by itself: it takes its room with the flows'.
    pub(in crate::edit) fn make_together(
        &mut self,
        ctx: &mut FlowContext<'_>,
        changes: &[(BlockPos, Cell)],
    ) -> Result<(), NotMade> {
        let chunks: BTreeSet<ChunkPos> = changes.iter().map(|(at, _)| at.chunk()).collect();
        if !ctx.residency.admits_flows(chunks.iter().copied(), ctx.caps) {
            return Err(NotMade::NoRoom);
        }
        // Checked before the world changes, as for an edit.
        if let Some(chunk) = chunks
            .iter()
            .find(|&&chunk| ctx.messages.revision(chunk).is_none())
        {
            error!(
                ?chunk,
                "a loaded chunk has no cached message: blocks left where they are"
            );
            return Err(NotMade::NotCached);
        }
        let start = self.records.len();
        for &(at, cell) in changes {
            // The one rule of a block written where a fluid lies: it pushes it out unless its
            // cell can hold it.
            let Some((was, [_, fluid])) = ctx.world.write_cell(ctx.registry, at, cell) else {
                continue;
            };
            // As an edit: the chunk must not unload before the change is saved.
            ctx.residency.mark_modified_by_flow(at.chunk());
            self.record(ctx.messages, at, [was, cell], fluid);
        }
        self.fallen.records.push(start..self.records.len());
        Ok(())
    }

    /// Once the frame's blocks settled, from record `start`: what clients are told of it when some
    /// came down or were pushed. Per chunk, in revision order, the cells of those together, and on
    /// its own each other change and each cell that holds two parts (the message of a run has room for
    /// one block a cell).
    pub(in crate::edit) fn tell_falls(&mut self, start: usize) {
        if self.fallen.records.is_empty() {
            return;
        }
        let settled = self.records.get(start..).unwrap_or_default();
        let mut fell = vec![false; settled.len()];
        for range in &self.fallen.records {
            let range = range.start.saturating_sub(start)..range.end.saturating_sub(start);
            fell.get_mut(range).unwrap_or_default().fill(true);
        }
        let mut by_chunk: BTreeMap<ChunkPos, Vec<(&EditRecord, bool)>> = BTreeMap::new();
        for (record, &fell) in settled.iter().zip(&fell) {
            let together = fell && record.second == BlockId::AIR;
            by_chunk
                .entry(record.pos.chunk())
                .or_default()
                .push((record, together));
        }
        let mut messages = Vec::new();
        for (chunk, records) in by_chunk {
            for run in records.chunk_by(|a, b| a.1 && b.1) {
                if let [(record, false)] = run {
                    messages.push((chunk, block_changed(record)));
                    continue;
                }
                let records: Vec<&EditRecord> = run.iter().map(|(record, _)| *record).collect();
                messages.extend(blocks_changed(chunk, &records).map(|message| (chunk, message)));
            }
        }
        self.fallen.settled = start..self.records.len();
        self.fallen.messages = messages;
    }
}
