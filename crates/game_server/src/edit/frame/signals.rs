//! The signals of a frame: what its changes make wrong of the carriers beside them is worked out and
//! written once every other change is made ([`FrameEdits::signal`]), and the blocks that read a signal
//! have it to judge at the next tick, as those that answer an event (`responses`). So a source, the
//! whole of its network and what clients are told of it are one tick; what it opens is the next.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::ops::Range;
use std::sync::Arc;

use bevy::log::error;
use game_protocol::WorldToClient;
use game_voxel::{BlockPos, ChunkPos, Face, registry::ways_along};

use crate::edit::outcome::blocks_changed;
use crate::edit::{FlowContext, FrameEdits};
use crate::mechanisms::BlockUpdates;
use crate::mechanisms::EditRecord;
use crate::mechanisms::responses::{Event, ResponseUpdates, whole};
use crate::mechanisms::signals::network::{Known, Network};
use crate::mechanisms::signals::{
    Met, SignalLimits, SignalRules, SignalUpdates, WAYS, Waits, Way, cell_in,
};

/// How many carriers looked at one written weighs more: it is a row to save, a cell to send and to draw.
const LOOKS_A_WRITE: usize = 16;
/// How many times in a tick the chunks to serve are listed: what is written may make some more.
const PASSES: usize = 4;

/// The strengths a frame wrote: its run of records, and its messages, each with its chunk.
#[derive(Default, Debug)]
pub(crate) struct Signalled {
    pub(in crate::edit) records: Range<usize>,
    pub(in crate::edit) messages: Vec<(ChunkPos, WorldToClient)>,
}

/// What follows the change of a cell.
struct Follows<'a> {
    rules: &'a SignalRules,
    signals: &'a mut SignalUpdates,
    responses: &'a mut ResponseUpdates,
    max_chain: u16,
    now: u32,
    /// Whether each chunk may hold a carrier or a reader: most changes are far from any, and only have
    /// the blocks beside them asked whether they conduct.
    taking: BTreeMap<ChunkPos, bool>,
    /// The chunks with a carrier beside something that changed.
    near: BTreeSet<ChunkPos>,
    /// The answers that take their time, each once whatever changed around it: judged when every
    /// strength of the tick is written, or one that is going would be taken for one that came.
    timed: BTreeMap<(BlockPos, Way), Waits>,
}

/// What a change is to the wires around it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    /// Only how strong a signal it carries: no wire goes elsewhere, and no carrier hears it through a
    /// block.
    Strength,
    /// Wires go where they did.
    LinkedAlike,
    Any,
}

/// The ways to the cells over the edges of one, by which carriers that climb meet: two sides each. On the
/// ground alone, those over and under what is beside it.
fn edges(rules: &SignalRules) -> impl Iterator<Item = (Face, Face)> + use<> {
    let leans = rules.leans;
    let axis = |face: Face| face as usize / 2;
    let (up, down) = (Face::PosY, Face::NegY);
    let pairs = Face::ALL.into_iter().flat_map(|one| {
        let others = Face::ALL.into_iter();
        others.map(move |other| (one, other))
    });
    pairs.filter(move |&(one, other)| {
        axis(one) < axis(other)
            && (leans || [one, other].iter().any(|&way| way == up || way == down))
    })
}

impl Follows<'_> {
    /// The cell `changed` changed, which comes from `generation` rules: the carriers around it are to
    /// be looked at, but for those `settled` says are right, and the readers that hear it judged.
    fn follow(
        &mut self,
        ctx: &FlowContext<'_>,
        changed: BlockPos,
        generation: u16,
        change: Change,
        settled: impl Fn(BlockPos) -> bool,
    ) {
        self.look(ctx, changed, None, generation, &settled);
        for side in Face::ALL {
            let beside = side.neighbor(changed);
            self.look(ctx, beside, Some(side.opposite()), generation, &settled);
        }
        if self.rules.climbs {
            for (one, other) in edges(self.rules) {
                let over = other.neighbor(one.neighbor(changed));
                self.climb(ctx, over, generation, &settled);
            }
        }
        if !self.rules.goes_through() {
            return;
        }
        let all = change != Change::Strength;
        self.through(ctx, changed, generation, all, &settled);
        if self.rules.points && change == Change::Any {
            self.redrawn(ctx, changed, generation, &settled);
        }
    }

    /// Something changed at `at` that the blocks beside it may conduct: what hears it through them is
    /// to be looked at, but for the carriers when not `all`. One in a chunk not loaded may: what hears
    /// it then waits for that chunk.
    fn through(
        &mut self,
        ctx: &FlowContext<'_>,
        at: BlockPos,
        generation: u16,
        all: bool,
        settled: &impl Fn(BlockPos) -> bool,
    ) {
        for side in Face::ALL {
            let block = side.neighbor(at);
            if cell_in(ctx.world, block).is_ok_and(|cell| !self.rules.conducts(cell)) {
                continue;
            }
            for out in Face::ALL.into_iter().filter(|&out| out != side.opposite()) {
                let beyond = out.neighbor(block);
                if self.may_take(ctx, beyond) && (all || !self.carries(ctx, beyond)) {
                    self.look(ctx, beyond, Some(out.opposite()), generation, settled);
                }
            }
        }
    }

    fn carries(&self, ctx: &FlowContext<'_>, at: BlockPos) -> bool {
        let carrier = |cell| self.rules.carrier(cell).is_some();
        ctx.world.cell(at).is_some_and(carrier)
    }

    /// The wires that `changed` may have drawn otherwise give where they did not, or no longer: what
    /// hears them there is to be judged.
    fn redrawn(
        &mut self,
        ctx: &FlowContext<'_>,
        changed: BlockPos,
        generation: u16,
        settled: &impl Fn(BlockPos) -> bool,
    ) {
        let rules = self.rules;
        // What a wire is drawn from is beside it, over it, or over an edge.
        let beside = Face::ALL.map(|side| side.neighbor(changed));
        let over = edges(rules).map(|(one, other)| other.neighbor(one.neighbor(changed)));
        for wire in beside.into_iter().chain(over) {
            // One without a signal gives none wherever it goes; there may be one in a chunk not loaded,
            // which will come back as it was, strength and all, and tell no one.
            let ways = match cell_in(ctx.world, wire) {
                Err(_) => &Face::ALL[..],
                Ok(cell) => {
                    let carrier = cell.and_then(|cell| rules.carrier(cell));
                    let gives = carrier.filter(|one| one.points && one.has_signal());
                    let Some(wire) = gives else {
                        continue;
                    };
                    &ways_along(wire.lies)
                }
            };
            for &side in ways {
                let beside = side.neighbor(wire);
                if !self.carries(ctx, beside) {
                    self.look(ctx, beside, Some(side.opposite()), generation, settled);
                }
            }
            self.through(ctx, wire, generation, false, settled);
        }
    }

    fn may_take(&mut self, ctx: &FlowContext<'_>, at: BlockPos) -> bool {
        let rules = self.rules;
        *self.taking.entry(at.chunk()).or_insert_with_key(|&chunk| {
            let palette = ctx.world.chunk(chunk).map(|blocks| blocks.palette());
            // One without a palette is taken for one that may.
            palette.is_some_and(|palette| {
                palette.is_none_or(|palette| palette.iter().any(|&id| rules.takes(id)))
            })
        })
    }

    /// The block at `at` has something changed across `side`, or itself changed.
    fn look(
        &mut self,
        ctx: &FlowContext<'_>,
        at: BlockPos,
        side: Option<Face>,
        generation: u16,
        settled: &impl Fn(BlockPos) -> bool,
    ) {
        if side.is_none() {
            // Gone, another, held or set otherwise: what came to the one before is not its.
            for way in WAYS {
                self.responses.forget(at, Event::Pulse(way));
            }
        }
        if !self.may_take(ctx, at) {
            return;
        }
        let rules = self.rules;
        let cell = ctx.world.cell(at).filter(|cell| !cell.is_mixed());
        let Some((block, part)) = cell.and_then(|cell| Some((cell.first, rules.part(cell.first)?)))
        else {
            return;
        };
        if part.carries.is_some() {
            if !settled(at) {
                self.near.insert(at.chunk());
                self.signals.add(at, generation);
            }
            return;
        }
        for waits in part.ways(side) {
            let (at, event) = whole(ctx.world, ctx.registry, block, at, Event::Signal(waits.way));
            if waits.after > 0 {
                self.timed.insert((at, waits.way), waits);
            } else if self.responses.goes_on(at, generation, self.max_chain) {
                let due = self.now.saturating_add(1);
                self.responses.add(at, event, generation, due);
            }
        }
    }

    /// The answers that take their time begin to wait, or no longer do.
    fn begin(&mut self, ctx: &FlowContext<'_>) {
        for ((at, way), waits) in std::mem::take(&mut self.timed) {
            // What waits begins a chain anew, as what waits in its state does.
            let due = self.now.saturating_add(waits.after);
            let event = Event::Signal(way);
            match self.rules.answer(ctx.world, ctx.registry, at, way) {
                Ok(answer) if answer.as_ref().is_none_or(|answer| answer.to.is_none()) => {
                    // What made it wait did not last. A pulse is answered all the same.
                    self.responses.forget(at, event);
                }
                Ok(_) if waits.stretches => self.responses.add(at, Event::Pulse(way), 0, due),
                _ => self.responses.add(at, event, 0, due),
            }
        }
    }

    /// The carrier at `at`, over an edge from what changed, may meet it no more, or now.
    fn climb(
        &mut self,
        ctx: &FlowContext<'_>,
        at: BlockPos,
        generation: u16,
        settled: &impl Fn(BlockPos) -> bool,
    ) {
        if settled(at) || !self.may_take(ctx, at) {
            return;
        }
        let climbs = |cell| self.rules.carrier(cell).is_some_and(|one| one.climbs);
        if ctx.world.cell(at).is_some_and(climbs) {
            self.near.insert(at.chunk());
            self.signals.add(at, generation);
        }
    }
}

impl FrameEdits {
    /// What the frame's changes make of the signals beside them, within the tick's bounds: those of the
    /// chunks some client holds (`observed`), in turn. `max_chain`: how many rules may follow from one
    /// another. After every other change of the frame.
    pub(crate) fn signal(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        limits: &mut SignalLimits,
        max_chain: u16,
        observed: impl Fn(ChunkPos) -> bool,
    ) {
        if updates.signals.rules.is_empty() {
            return;
        }
        let rules = Arc::clone(&updates.signals.rules);
        let mut follows = Follows {
            rules: &rules,
            signals: &mut updates.signals,
            responses: &mut updates.responses,
            max_chain,
            now: ctx.now,
            taking: BTreeMap::new(),
            near: BTreeSet::new(),
            timed: BTreeMap::new(),
        };
        for (index, record) in self.records.iter().enumerate() {
            if !self.answered.is_fluid_alone(index) {
                let generation = self.answered.generation(index);
                let alike = self.answered.is_linked_alike(index);
                let change = if alike {
                    Change::LinkedAlike
                } else {
                    Change::Any
                };
                follows.follow(ctx, record.pos, generation, change, |_| false);
            }
        }
        // Those time changed before their chunk came: no record says them.
        for &pos in self.aged.arrived() {
            follows.follow(ctx, pos, 0, Change::Any, |_| false);
        }
        follows.signals.wake(&follows.near);
        if self.not_saving {
            follows.begin(ctx);
            return;
        }
        let start = self.records.len();
        let each = *limits;
        let left = &mut limits.per_tick;
        for _ in 0..PASSES {
            let mut chunks = VecDeque::from(follows.signals.chunks(ctx.now, &observed));
            if chunks.is_empty() {
                break;
            }
            while *left > 0
                && let Some(chunk) = chunks.pop_front()
            {
                let (taken, more) = follows.signals.take(chunk, ctx.now);
                if more {
                    chunks.push_back(chunk);
                }
                let cost = self.carry(ctx, &mut follows, each, chunk, taken);
                *left = left.saturating_sub(cost.max(1));
            }
        }
        follows.begin(ctx);
        let records = self.records.get(start..).unwrap_or_default();
        self.signalled = Signalled {
            records: start..self.records.len(),
            messages: messages_of(records),
        };
    }

    /// Works out the networks of `taken`, carriers of `chunk`, that are wrong, and writes them, all or
    /// none. What it cost.
    fn carry(
        &mut self,
        ctx: &mut FlowContext<'_>,
        follows: &mut Follows<'_>,
        limits: SignalLimits,
        chunk: ChunkPos,
        taken: Vec<(BlockPos, u16)>,
    ) -> usize {
        let rules = follows.rules;
        let mut cost = taken.len();
        let mut met = Met::default();
        let mut wrong = Vec::new();
        for (pos, generation) in taken {
            let read = |at| cell_in(ctx.world, at);
            let Some(here) = ctx.world.cell(pos) else {
                continue;
            };
            match rules.agrees(here, pos, &mut met, read) {
                Ok(Some(false)) => wrong.push((pos, generation)),
                Ok(_) => {}
                Err(chunk) => follows.signals.park(pos, generation, Some(chunk)),
            }
        }
        let Some(&(first, generation)) = wrong.first() else {
            follows.signals.take_more(chunk);
            return cost;
        };
        let read = |at| cell_in(ctx.world, at);
        let (network, looked) = rules.network(&wrong, limits.network, read);
        cost += looked;
        follows.signals.looked = follows.signals.looked.saturating_add(looked as u64);
        let known = match network {
            // Each of them alone may do.
            Network::Waits(_) | Network::TooLarge if wrong.len() > 1 => {
                follows.signals.split(chunk, &wrong);
                return cost;
            }
            Network::Waits(chunk) => {
                follows.signals.park(first, generation, Some(chunk));
                return cost;
            }
            Network::TooLarge => {
                follows.signals.refuse(first, generation, limits.network);
                return cost;
            }
            Network::Known(known) => known,
        };
        let Known { settled, writes } = known;
        let chunks: BTreeSet<ChunkPos> = writes.iter().map(|one| one.at.chunk()).collect();
        let uncached = chunks
            .iter()
            .find(|&&chunk| ctx.messages.revision(chunk).is_none());
        if let Some(chunk) = uncached {
            error!(
                ?chunk,
                "a loaded chunk has no cached message: a signal left as it was"
            );
        }
        if uncached.is_some() || !ctx.residency.admits_flows(chunks, ctx.caps) {
            if wrong.len() > 1 {
                follows.signals.split(chunk, &wrong);
                return cost;
            }
            follows.signals.put_off = follows.signals.put_off.saturating_add(1);
            let retry = ctx.now.saturating_add(limits.retry_ticks.max(1));
            follows.signals.hold(first, generation, retry);
            return cost;
        }
        follows.signals.take_more(chunk);
        follows.signals.settled(&settled);
        // Looked up only, never walked.
        let settled: HashSet<BlockPos> = settled.into_iter().collect();
        follows.signals.made = follows.signals.made.saturating_add(1);
        cost += writes.len() * LOOKS_A_WRITE;
        for write in &writes {
            // Its shape stays the same: it closes on no one.
            let start = self.records.len();
            self.change(ctx, &[], write.at, write.was, write.to);
            self.answered
                .made(start..self.records.len(), write.generation);
        }
        follows.signals.written = follows.signals.written.saturating_add(writes.len() as u64);
        for write in writes {
            let settled = |other| settled.contains(&other);
            follows.follow(ctx, write.at, write.generation, Change::Strength, settled);
        }
        cost
    }
}

/// The messages of `records`, one chunk after the other.
fn messages_of(records: &[EditRecord]) -> Vec<(ChunkPos, WorldToClient)> {
    let mut by_chunk: BTreeMap<ChunkPos, Vec<&EditRecord>> = BTreeMap::new();
    for record in records {
        by_chunk.entry(record.pos.chunk()).or_default().push(record);
    }
    let mut messages = Vec::new();
    for (chunk, records) in by_chunk {
        messages.extend(blocks_changed(chunk, &records).map(|message| (chunk, message)));
    }
    messages
}
