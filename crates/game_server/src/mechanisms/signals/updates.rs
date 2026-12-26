//! The carriers to look at, by chunk, and those that wait: for room, for a chunk not loaded, for
//! something to change. In memory only: a chunk that comes back has those that may be wrong found again
//! ([`super::SignalRules::scan`]).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::warn;
use game_voxel::{BlockId, BlockPos, ChunkPos, LocalPos};

use super::SignalRules;
use crate::mechanisms::Mechanism;
use crate::round_robin::round_robin;

/// Most carriers of one chunk that wait; past it a new one is dropped and counted.
const MAX_WAITING_SIGNALS_PER_CHUNK: usize = 8192;
/// Most carriers that wait, all together; past it as above.
const MAX_WAITING_SIGNALS: usize = 131_072;
/// Chunks with carriers to look at served per tick. The next tick goes on where it stopped.
const CHUNKS_LOOKED_AT: usize = 1024;
/// The most carriers of a chunk whose networks are worked out as one.
const MOST_TOGETHER: usize = 256;

/// The signals of a world: the content's rules, what is to be looked at, and counters since the start.
#[derive(Default, Debug)]
pub struct SignalUpdates {
    pub rules: Arc<SignalRules>,
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, Waiting>,
    /// For each chunk not loaded, those with carriers that wait for it: next to it. Some may wait for it
    /// no more.
    awaited: BTreeMap<ChunkPos, BTreeSet<ChunkPos>>,
    /// Those to look at, now or once there is room.
    len: usize,
    parked_len: usize,
    cursor: Option<ChunkPos>,
    /// Networks worked out, the carriers looked at for that, and those written.
    pub made: u64,
    pub looked: u64,
    pub written: u64,
    /// Networks put off for want of room among the modified chunks.
    pub put_off: u64,
    /// Changes left as they are, their network having more carriers than one may
    /// (`signal_network_max_cells`): looked at again when something changes in its reach.
    pub refused: u64,
    /// Carriers past what may wait.
    pub dropped: u64,
}

/// The carriers of a chunk that wait, each in one of these, and how many rules what made it wait comes
/// from.
#[derive(Default, Debug)]
struct Waiting {
    /// To look at.
    cells: BTreeMap<LocalPos, u16>,
    /// To look at from the tick `retry` on, when there may be room for them.
    held: BTreeMap<LocalPos, u16>,
    retry: u32,
    /// To look at once this chunk comes, or something changes in reach.
    parked: BTreeMap<LocalPos, (u16, Option<ChunkPos>)>,
    /// How many are taken together at most, if not [`MOST_TOGETHER`]: half as many each time they lead
    /// too far, so that one alone is judged in the end whatever the others lead to.
    most: Option<usize>,
}

impl Waiting {
    fn len(&self) -> usize {
        self.cells.len() + self.held.len() + self.parked.len()
    }

    fn is_due(&self, now: u32) -> bool {
        !self.cells.is_empty() || (!self.held.is_empty() && self.retry <= now)
    }
}

/// The chunks a signal may come from, or go to: no network goes farther than twice the steps of a
/// signal, and reads a cell past it, less than a chunk.
fn in_reach(chunk: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    const _: () = assert!(2 * (game_content::blocks::MAX_SIGNAL as i32) < game_voxel::CHUNK_SIZE);
    let around = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y)));
    let around = around.flat_map(|(x, y)| (-1..=1).map(move |z| (x, y, z)));
    around.map(move |(x, y, z)| chunk.offset(x, y, z))
}

impl SignalUpdates {
    /// The carrier at `pos` is to be looked at, for something that comes from `generation` rules: the
    /// fewest, when several things make it so. It waits for nothing else any more.
    pub(crate) fn add(&mut self, pos: BlockPos, generation: u16) {
        let (chunk, local) = pos.split();
        let held = self.chunks.get_mut(&chunk);
        let before = held.map_or(0, |waiting| {
            if let Some(known) = waiting.cells.get_mut(&local) {
                *known = generation.min(*known);
                return usize::MAX;
            }
            if let Some(from) = waiting.held.remove(&local) {
                waiting.cells.insert(local, generation.min(from));
                return usize::MAX;
            }
            if let Some((from, _)) = waiting.parked.remove(&local) {
                waiting.cells.insert(local, generation.min(from));
                self.parked_len -= 1;
                self.len += 1;
                return usize::MAX;
            }
            waiting.len()
        });
        if before == usize::MAX || !self.has_room(chunk, before) {
            return;
        }
        self.len += 1;
        let waiting = self.chunks.entry(chunk).or_default();
        waiting.cells.insert(local, generation);
    }

    /// Whether one more may wait in `chunk`, where `held` do. Counted when not.
    fn has_room(&mut self, chunk: ChunkPos, held: usize) -> bool {
        if held < MAX_WAITING_SIGNALS_PER_CHUNK && self.len + self.parked_len < MAX_WAITING_SIGNALS
        {
            return true;
        }
        if self.dropped == 0 {
            warn!(
                ?chunk,
                max = MAX_WAITING_SIGNALS,
                max_per_chunk = MAX_WAITING_SIGNALS_PER_CHUNK,
                "operator alert: too many blocks that carry a signal wait to be looked at; those \
                 past the bound stay as they are"
            );
        }
        self.dropped = self.dropped.saturating_add(1);
        false
    }

    /// The carrier at `pos`, just taken, waits for `awaited`, or for something to change in reach.
    pub(crate) fn park(&mut self, pos: BlockPos, generation: u16, awaited: Option<ChunkPos>) {
        let (chunk, local) = pos.split();
        let held = self.chunks.get(&chunk).map_or(0, Waiting::len);
        if !self.has_room(chunk, held) {
            return;
        }
        let waiting = self.chunks.entry(chunk).or_default();
        if waiting
            .parked
            .insert(local, (generation, awaited))
            .is_none()
        {
            self.parked_len += 1;
        }
        if let Some(awaited) = awaited {
            self.awaited.entry(awaited).or_default().insert(chunk);
        }
    }

    /// The carrier at `pos`, just taken, is looked at again at the tick `retry`, or when others of its
    /// chunk that wait for room are.
    pub(crate) fn hold(&mut self, pos: BlockPos, generation: u16, retry: u32) {
        let (chunk, local) = pos.split();
        let held = self.chunks.get(&chunk).map_or(0, Waiting::len);
        if !self.has_room(chunk, held) {
            return;
        }
        let waiting = self.chunks.entry(chunk).or_default();
        if waiting.held.is_empty() {
            waiting.retry = retry;
        }
        if waiting.held.insert(local, generation).is_none() {
            self.len += 1;
        }
    }

    /// The change at `pos`, just taken, is left as it is: its network is too large.
    pub(crate) fn refuse(&mut self, pos: BlockPos, generation: u16, most: usize) {
        if self.refused == 0 {
            warn!(
                ?pos,
                most,
                "operator alert: a signal goes through more blocks than it may, and stays as it was \
                 (see `signal_network_max_cells`)"
            );
        }
        self.refused = self.refused.saturating_add(1);
        self.park(pos, generation, None);
    }

    /// Something changed beside carriers of the chunks `changed`: a network that reached too far may no
    /// longer.
    pub(crate) fn wake(&mut self, changed: &BTreeSet<ChunkPos>) {
        if self.parked_len == 0 {
            return;
        }
        let near: BTreeSet<ChunkPos> = changed.iter().copied().flat_map(in_reach).collect();
        for chunk in near {
            self.unpark(chunk, |_| true);
        }
    }

    /// The carriers of `chunk` that wait for a chunk `which` names are to be looked at.
    fn unpark(&mut self, chunk: ChunkPos, which: impl Fn(Option<ChunkPos>) -> bool) {
        let Some(waiting) = self.chunks.get_mut(&chunk) else {
            return;
        };
        let cells = &mut waiting.cells;
        let before = waiting.parked.len();
        waiting.parked.retain(|&local, &mut (generation, awaited)| {
            let goes = which(awaited);
            if goes {
                cells.insert(local, generation);
            }
            !goes
        });
        let woken = before - waiting.parked.len();
        self.parked_len -= woken;
        self.len += woken;
    }

    /// The chunks to serve at `now`, those `observed`, from the one after the last served.
    pub(crate) fn chunks(&self, now: u32, observed: impl Fn(ChunkPos) -> bool) -> Vec<ChunkPos> {
        round_robin(&self.chunks, self.cursor)
            .filter(|chunk| {
                self.chunks.get(chunk).is_some_and(|one| one.is_due(now)) && observed(*chunk)
            })
            .take(CHUNKS_LOOKED_AT)
            .collect()
    }

    /// Some carriers of `chunk` to look at at `now`, taken out, and whether more are left: the next
    /// tick starts after it.
    pub(crate) fn take(&mut self, chunk: ChunkPos, now: u32) -> (Vec<(BlockPos, u16)>, bool) {
        self.cursor = Some(chunk);
        let Some(waiting) = self.chunks.get_mut(&chunk) else {
            return (Vec::new(), false);
        };
        if waiting.retry <= now {
            waiting.cells.append(&mut waiting.held);
        }
        let most = waiting.most.unwrap_or(MOST_TOGETHER);
        let mut taken = Vec::with_capacity(most.min(waiting.cells.len()));
        while taken.len() < most
            && let Some((local, generation)) = waiting.cells.pop_first()
        {
            taken.push((chunk.block(local), generation));
        }
        let left = !waiting.cells.is_empty();
        self.len = self.len.saturating_sub(taken.len());
        self.forget_empty(chunk);
        (taken, left)
    }

    fn forget_empty(&mut self, chunk: ChunkPos) {
        if let Entry::Occupied(waiting) = self.chunks.entry(chunk)
            && waiting.get().len() == 0
        {
            waiting.remove();
        }
    }

    /// `taken`, of `chunk`, lead too far together: half as many are taken next.
    pub(crate) fn split(&mut self, chunk: ChunkPos, taken: &[(BlockPos, u16)]) {
        for &(pos, generation) in taken {
            self.add(pos, generation);
        }
        if let Some(waiting) = self.chunks.get_mut(&chunk) {
            waiting.most = Some((taken.len() / 2).max(1));
        }
    }

    /// Those last taken of `chunk` did not lead too far: twice as many may be next.
    pub(crate) fn take_more(&mut self, chunk: ChunkPos) {
        if let Some(waiting) = self.chunks.get_mut(&chunk) {
            let more = waiting.most.map(|most| most * 2);
            waiting.most = more.filter(|&most| most < MOST_TOGETHER);
        }
    }

    /// The carriers `settled` are right: none is left to look at.
    pub(crate) fn settled(&mut self, settled: &[BlockPos]) {
        for (chunk, local) in settled.iter().map(|at| at.split()) {
            if self.len + self.parked_len == 0 {
                return;
            }
            let Some(waiting) = self.chunks.get_mut(&chunk) else {
                continue;
            };
            if waiting
                .cells
                .remove(&local)
                .or(waiting.held.remove(&local))
                .is_some()
            {
                self.len -= 1;
            }
            if waiting.parked.remove(&local).is_some() {
                self.parked_len -= 1;
            }
            self.forget_empty(chunk);
        }
    }

    /// `chunk` entered the world: its carriers among `owed` ([`super::SignalRules::scan`]) and those
    /// that waited for it are to be looked at. The cells of its readers among them, whose turn is the
    /// caller's to give, and how many ticks each waits before it answers. `at`: what stands there.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        owed: &[LocalPos],
        at: impl Fn(BlockPos) -> Option<BlockId>,
    ) -> Vec<(BlockPos, u32)> {
        for waiting in self.awaited.remove(&chunk).unwrap_or_default() {
            self.unpark(waiting, |awaited| awaited == Some(chunk));
        }
        let rules = Arc::clone(&self.rules);
        let mut readers = Vec::new();
        for pos in owed.iter().map(|&local| chunk.block(local)) {
            let Some(part) = at(pos).and_then(|block| rules.part(block)) else {
                continue;
            };
            if part.carries.is_some() {
                self.add(pos, 0);
            } else if let Some(reader) = &part.reads {
                readers.push((pos, reader.after));
            }
        }
        readers
    }

    /// Carriers to look at, now or once there is room.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Carriers that wait for a chunk not loaded, or for a change of a network too large.
    #[must_use]
    pub fn parked(&self) -> usize {
        self.parked_len
    }
}

impl Mechanism for SignalUpdates {
    type Rules = SignalRules;

    fn follow(&mut self, rules: &Arc<SignalRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world: so do its carriers. Those of others that wait for it go on waiting.
    fn unloaded(&mut self, chunk: ChunkPos) {
        let Some(waiting) = self.chunks.remove(&chunk) else {
            return;
        };
        self.len -= waiting.cells.len() + waiting.held.len();
        self.parked_len -= waiting.parked.len();
        for awaited in in_reach(chunk) {
            if let Entry::Occupied(mut by) = self.awaited.entry(awaited) {
                by.get_mut().remove(&chunk);
                if by.get().is_empty() {
                    by.remove();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
