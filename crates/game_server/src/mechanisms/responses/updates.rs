//! The events waiting to be judged: each chunk's by the tick they are due, each once
//! until it is judged, and those that wait for a chunk not loaded. So a tick that cannot judge them
//! all leaves no more than its blocks can be told, however fast they answer each other, and one
//! chunk leaves room to the others. In memory only: a stop, or an unload of their chunk,
//! loses them, and a rule that must hold reads the world when its chunk loads (`loaded`).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::warn;
use game_voxel::{BlockPos, ChunkPos, LocalPos};

use super::bodies::Steps;
use super::{
    DEFAULT_MAX_RESPONSE_CHAIN, DEFAULT_RESPONSES_PER_CHUNK_PER_TICK, DEFAULT_RESPONSES_PER_TICK,
    Event, ResponseRules,
};
use super::{MAX_RESPONSE_CHAIN, MAX_RESPONSES_PER_TICK};
use crate::mechanisms::scheduled::DEFAULT_REVERT_RETRY_TICKS;
use crate::mechanisms::{Bounded, MAX_REVERT_RETRY_TICKS, Mechanism};

/// Most events waiting, all together; past it a new one is dropped and counted.
pub const MAX_QUEUED_RESPONSES: usize = 65_536;

/// Most events waiting in one chunk; past it a new one is dropped and counted.
pub const MAX_QUEUED_RESPONSES_PER_CHUNK: usize = 4096;

/// Chunks with events looked at per tick: a bound on the bookkeeping. The next tick goes on where it
/// stopped.
const CHUNKS_LOOKED_AT: usize = 1024;

/// The most blocks a tick says it stopped in a chain without end, for whoever watches them.
const MAX_ENDED: usize = 64;

/// What the blocks that answer may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ResponseLimits {
    /// Events judged per tick.
    pub per_tick: usize,
    /// Of those, in one chunk.
    pub per_chunk: usize,
    /// How many rules may follow from one another.
    pub max_chain: u16,
    /// Ticks before a change that could not be made is tried again.
    pub retry_ticks: u32,
}

impl Default for ResponseLimits {
    fn default() -> Self {
        Self {
            per_tick: DEFAULT_RESPONSES_PER_TICK,
            per_chunk: DEFAULT_RESPONSES_PER_CHUNK_PER_TICK,
            max_chain: DEFAULT_MAX_RESPONSE_CHAIN,
            retry_ticks: DEFAULT_REVERT_RETRY_TICKS,
        }
    }
}

impl Bounded for ResponseLimits {
    fn clamped(self) -> Self {
        Self {
            per_tick: self.per_tick.clamp(1, MAX_RESPONSES_PER_TICK),
            per_chunk: self.per_chunk.clamp(1, MAX_RESPONSES_PER_TICK),
            max_chain: self.max_chain.clamp(1, MAX_RESPONSE_CHAIN),
            retry_ticks: self.retry_ticks.clamp(1, MAX_REVERT_RETRY_TICKS),
        }
    }
}

/// The server's answers: the content's rules, the events to come, and counters since the start.
/// Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct ResponseUpdates {
    pub rules: Arc<ResponseRules>,
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, Waiting>,
    /// The events that wait for each chunk not loaded: one beside theirs. Never an empty entry.
    parked: BTreeMap<ChunkPos, BTreeMap<(BlockPos, Event), u16>>,
    /// The events of both.
    len: usize,
    cursor: Option<ChunkPos>,
    pub(crate) steps: Steps,
    /// Rules run.
    pub made: u64,
    /// Words heard.
    pub told: u64,
    /// Changes put off: a player in the way, no room among the modified chunks, or a part of the
    /// block not loaded.
    pub put_off: u64,
    /// Events past [`MAX_QUEUED_RESPONSES`] or [`MAX_QUEUED_RESPONSES_PER_CHUNK`].
    pub dropped: u64,
    /// Events past the longest chain ([`ResponseLimits::max_chain`]).
    pub ended: u64,
    /// The blocks of those since the last taking, the first [`MAX_ENDED`].
    ended_at: Vec<BlockPos>,
}

/// A chunk's events, by when they are due, and where to find one.
#[derive(Default, Debug)]
struct Waiting {
    turns: BTreeSet<(u32, LocalPos, Event)>,
    /// When each is due, and how many rules it comes from.
    events: BTreeMap<(LocalPos, Event), (u32, u16)>,
}

impl ResponseUpdates {
    /// `event` of the block at `pos`, which comes from `generation` rules, is to be judged at `due`.
    /// One already waiting is not one more: it is judged once, at the first of both ticks, on what
    /// both made of the world, and as the one that comes from fewer rules: what a player does is
    /// never taken for the end of a chain (which ends all the same: none but the players' starts
    /// again from fewer).
    pub(crate) fn add(&mut self, pos: BlockPos, event: Event, generation: u16, due: u32) {
        let (chunk, local) = pos.split();
        let waiting = self.chunks.get_mut(&chunk);
        let held = waiting.as_ref().map_or(0, |waiting| waiting.events.len());
        if let Some(waiting) = waiting
            && let Some(known) = waiting.events.get_mut(&(local, event))
        {
            let (before, from) = *known;
            *known = (before.min(due), from.min(generation));
            if due < before {
                waiting.turns.remove(&(before, local, event));
                waiting.turns.insert((due, local, event));
            }
            return;
        }
        if self.len >= MAX_QUEUED_RESPONSES || held >= MAX_QUEUED_RESPONSES_PER_CHUNK {
            if self.dropped == 0 {
                warn!(
                    ?chunk,
                    max = MAX_QUEUED_RESPONSES,
                    max_per_chunk = MAX_QUEUED_RESPONSES_PER_CHUNK,
                    "operator alert: too many events for the blocks that answer them; those past \
                     the bound are lost"
                );
            }
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        self.len += 1;
        let waiting = self.chunks.entry(chunk).or_default();
        waiting.events.insert((local, event), (due, generation));
        waiting.turns.insert((due, local, event));
    }

    /// `event` of the block at `pos` is not to be judged after all.
    pub(crate) fn forget(&mut self, pos: BlockPos, event: Event) {
        let (chunk, local) = pos.split();
        let Entry::Occupied(mut waiting) = self.chunks.entry(chunk) else {
            return;
        };
        if let Some((due, _)) = waiting.get_mut().events.remove(&(local, event)) {
            waiting.get_mut().turns.remove(&(due, local, event));
            self.len = self.len.saturating_sub(1);
        }
        if waiting.get().events.is_empty() {
            waiting.remove();
        }
    }

    /// Whether an event that comes from `generation` rules goes on, when at most `max` may: past it
    /// blocks answer each other without end.
    pub(crate) fn goes_on(&mut self, pos: BlockPos, generation: u16, max: u16) -> bool {
        if generation <= max {
            return true;
        }
        if self.ended == 0 {
            warn!(
                ?pos,
                max,
                "operator alert: blocks answer each other without end; stopped (see \
                 `max_response_chain`)"
            );
        }
        self.ended = self.ended.saturating_add(1);
        if self.ended_at.len() < MAX_ENDED {
            self.ended_at.push(pos);
        }
        false
    }

    /// The blocks stopped in a chain without end since the last taking.
    pub(crate) fn take_ended(&mut self) -> Vec<BlockPos> {
        std::mem::take(&mut self.ended_at)
    }

    /// `event` of the block at `pos` is judged once `chunk` is loaded.
    pub(crate) fn park(&mut self, pos: BlockPos, event: Event, generation: u16, chunk: ChunkPos) {
        let events = self.parked.entry(chunk).or_default();
        match events.entry((pos, event)) {
            Entry::Vacant(parked) => {
                parked.insert(generation);
                self.len += 1;
            }
            Entry::Occupied(mut parked) => {
                let parked = parked.get_mut();
                *parked = generation.min(*parked);
            }
        }
    }

    /// The chunks to look at this tick, from the one after the last looked at.
    pub(crate) fn chunks(&self) -> Vec<ChunkPos> {
        crate::round_robin::round_robin(&self.chunks, self.cursor)
            .take(CHUNKS_LOOKED_AT)
            .collect()
    }

    /// `chunk` has its share of the tick: the next tick starts after it.
    pub(crate) fn served(&mut self, chunk: ChunkPos) {
        self.cursor = Some(chunk);
    }

    /// Whether `chunk` has an event due at `now`.
    pub(crate) fn is_due(&self, chunk: ChunkPos, now: u32) -> bool {
        self.chunks
            .get(&chunk)
            .and_then(|waiting| waiting.turns.first())
            .is_some_and(|&(due, ..)| due <= now)
    }

    /// The next event of `chunk` due at `now`, taken out, and how many rules it comes from.
    pub(crate) fn next(&mut self, chunk: ChunkPos, now: u32) -> Option<(BlockPos, Event, u16)> {
        if !self.is_due(chunk, now) {
            return None;
        }
        let waiting = self.chunks.get_mut(&chunk)?;
        let (_, local, event) = waiting.turns.pop_first()?;
        let (_, generation) = waiting.events.remove(&(local, event))?;
        if waiting.events.is_empty() {
            self.chunks.remove(&chunk);
        }
        self.len = self.len.saturating_sub(1);
        Some((chunk.block(local), event, generation))
    }

    /// `chunk` entered the world at `now`, its cells `answering` it ([`ResponseRules::scan`]); the
    /// events that waited for it are judged again.
    pub(crate) fn integrated(&mut self, chunk: ChunkPos, answering: &[LocalPos], now: u32) {
        if let Some(events) = self.parked.remove(&chunk) {
            self.len = self.len.saturating_sub(events.len());
            for ((pos, event), generation) in events {
                self.add(pos, event, generation, now);
            }
        }
        for &local in answering {
            self.add(chunk.block(local), Event::Loaded, 0, now);
        }
    }

    /// How many ticks past its turn the one that has waited longest is, at `now`. Not in the metrics:
    /// what waits where no player is near is not late, and only the tests know that all is watched.
    #[cfg(test)]
    pub(crate) fn overdue(&self, now: u32) -> u32 {
        let first = |waiting: &Waiting| waiting.turns.first().map(|turn| turn.0);
        let soonest = self.chunks.values().filter_map(first).min();
        soonest.map_or(0, |due| now.saturating_sub(due))
    }

    /// Events waiting, for their tick or for a chunk.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Mechanism for ResponseUpdates {
    type Rules = ResponseRules;

    fn follow(&mut self, rules: &Arc<ResponseRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world: so do the events of its blocks. Those of others that wait for it go
    /// on waiting.
    fn unloaded(&mut self, chunk: ChunkPos) {
        if let Some(waiting) = self.chunks.remove(&chunk) {
            self.len = self.len.saturating_sub(waiting.events.len());
        }
        // A test reads no further than `game_content::blocks::MAX_NEAR` cells from its block, whose parts are
        // not far either (`game_voxel::registry::MAX_PART_DISTANCE`), less than a chunk both together: no event
        // waits for a chunk that is not next to its own.
        let around = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y)));
        let around = around.flat_map(|(x, y)| (-1..=1).map(move |z| (x, y, z)));
        for (x, y, z) in around {
            let neighbour = chunk.offset(x, y, z);
            if let Some(events) = self.parked.get_mut(&neighbour) {
                let before = events.len();
                events.retain(|(pos, _), _| pos.chunk() != chunk);
                self.len = self.len.saturating_sub(before - events.len());
                if events.is_empty() {
                    self.parked.remove(&neighbour);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: BlockPos = BlockPos::new(1, 2, 3);
    const B: BlockPos = BlockPos::new(40, 2, 3);
    /// Beside `A`'s chunk.
    const BESIDE: ChunkPos = ChunkPos::new(-1, 0, 0);

    fn empty(updates: &ResponseUpdates) -> bool {
        updates.chunks.is_empty() && updates.parked.is_empty() && updates.is_empty()
    }

    /// An event told again before it is judged is judged once, at the first of its ticks, as the one
    /// that comes from fewer rules; in the order they are due.
    #[test]
    fn an_event_is_judged_once() {
        let mut updates = ResponseUpdates::default();
        updates.add(A, Event::Changed, 7, 8);
        updates.add(A, Event::Changed, 2, 5);
        updates.add(A, Event::Changed, 9, 9);
        updates.add(A, Event::Pressed, 0, 6);
        updates.add(A, Event::Loaded, 0, 4);
        assert_eq!(updates.len(), 3);
        let chunk = A.chunk();
        assert!(!updates.is_due(chunk, 3));
        assert_eq!(updates.next(chunk, 3), None);
        assert_eq!(updates.next(chunk, 5), Some((A, Event::Loaded, 0)));
        assert_eq!(updates.next(chunk, 5), Some((A, Event::Changed, 2)));
        assert_eq!(updates.next(chunk, 5), None);
        assert_eq!(updates.next(chunk, 6), Some((A, Event::Pressed, 0)));
        assert!(empty(&updates));
    }

    /// An event waits for the chunk its test needs, and goes with its own block's.
    #[test]
    fn an_event_waits_for_a_chunk() {
        let mut updates = ResponseUpdates::default();
        updates.park(A, Event::Changed, 3, BESIDE);
        updates.park(A, Event::Changed, 1, BESIDE);
        assert_eq!(updates.len(), 1);
        updates.integrated(B.chunk(), &[B.split().1], 8);
        assert_eq!(updates.next(B.chunk(), 8), Some((B, Event::Loaded, 0)));
        updates.integrated(BESIDE, &[], 9);
        assert_eq!(updates.next(A.chunk(), 9), Some((A, Event::Changed, 1)));
        assert!(empty(&updates));

        updates.park(A, Event::Changed, 0, BESIDE);
        updates.add(A, Event::Pressed, 0, 9);
        updates.unloaded(BESIDE);
        assert_eq!(updates.len(), 2, "its own chunk is still there");
        updates.unloaded(A.chunk());
        assert!(empty(&updates));
    }

    /// Past the bounds an event is lost and counted; one already known is not one more.
    #[test]
    fn what_waits_is_bounded() {
        let mut updates = ResponseUpdates::default();
        updates.add(A, Event::Changed, 4, 5);
        updates.len = MAX_QUEUED_RESPONSES;
        updates.add(B, Event::Changed, 0, 5);
        updates.add(A, Event::Changed, 1, 5);
        assert_eq!((updates.dropped, updates.len()), (1, MAX_QUEUED_RESPONSES));
        assert_eq!(updates.next(A.chunk(), 5), Some((A, Event::Changed, 1)));

        // One chunk never takes the room of the others.
        let mut updates = ResponseUpdates::default();
        let here = A.chunk();
        for at in LocalPos::all() {
            updates.add(here.block(at), Event::Loaded, 0, 5);
        }
        assert_eq!(updates.len(), MAX_QUEUED_RESPONSES_PER_CHUNK);
        assert_eq!(updates.dropped, 32_768 - 4096);
        updates.add(B, Event::Loaded, 0, 5);
        assert_eq!(updates.next(B.chunk(), 5), Some((B, Event::Loaded, 0)));
        updates.unloaded(here);
        assert!(empty(&updates));
    }

    /// A chain goes on up to its longest, and what ends is counted.
    #[test]
    fn a_chain_ends() {
        let mut updates = ResponseUpdates::default();
        assert!(updates.goes_on(A, 3, 3));
        assert!(!updates.goes_on(A, 4, 3));
        assert!(!updates.goes_on(A, u16::MAX, 3));
        assert_eq!(updates.ended, 2);
    }
}
