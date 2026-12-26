//! What is kept of the cells of the loaded chunks that a cover is to take: when each is, and
//! which are to be judged. In memory only: the scan of a chunk that comes back finds them again
//! ([`super::SpreadRules::scan`]), and they begin again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::warn;
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, ChunkPos, LocalPos};

use super::{READS_PER_CHECK, SpreadRules};
use crate::mechanisms::Mechanism;
use crate::mechanisms::marks::{Changed, Marks};
use crate::round_robin::round_robin;

/// Chunks with a cell to take looked at per tick: a bound on the bookkeeping. The next tick goes on
/// where it stopped.
const CHUNKS_LOOKED_AT: usize = 1024;
/// The most cells that wait for one chunk: past it, one is looked at when something changes near it.
const MAX_PARKED: usize = 4096;

/// The cells that covers take (module doc), and counters since the start.
#[derive(Default, Debug)]
pub struct SpreadUpdates {
    pub rules: Arc<SpreadRules>,
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, Front>,
    len: usize,
    /// The chunks with cells to judge, or with marks to look at.
    checking: BTreeSet<ChunkPos>,
    /// The cells that only this chunk would tell of: one beside theirs. Never an empty entry.
    parked: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// The last chunk whose cells were taken, and the last whose cells were judged.
    grown: Option<ChunkPos>,
    judged: Option<ChunkPos>,
    /// Cells taken.
    pub made: u64,
    /// Cells judged.
    pub checks: u64,
    /// Changes put off for a player in the way.
    pub put_off: u64,
    /// Cells left as they are past what may wait, in their chunk or for one not loaded: they are found
    /// again when something changes near them, or when their chunk loads if it was edited.
    pub dropped: u64,
    /// Whether the operator was told of a chunk with as many as may wait.
    warned: bool,
}

/// A chunk's cells.
#[derive(Default, Debug)]
struct Front {
    owed: BTreeMap<LocalPos, Owed>,
    turns: BTreeSet<(u32, LocalPos)>,
    /// Those to judge.
    checks: BTreeSet<LocalPos>,
    /// The last judged: the next is the one after it, so one that something changes at every tick
    /// never keeps the others waiting.
    checked: Option<LocalPos>,
    /// What changed near them, not looked at yet.
    marked: Option<Changed>,
}

/// A cell that is to be taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Owed {
    /// What stands there: another block begins again.
    pub here: BlockId,
    turn: u32,
}

impl Front {
    fn is_empty(&self) -> bool {
        self.owed.is_empty() && self.checks.is_empty() && self.marked.is_none()
    }
}

impl SpreadUpdates {
    /// The cells `cells` of `chunk` are to be judged.
    fn check(&mut self, chunk: ChunkPos, cells: impl Iterator<Item = LocalPos>) {
        let mut cells = cells.peekable();
        if cells.peek().is_some() {
            self.chunks.entry(chunk).or_default().checks.extend(cells);
            self.checking.insert(chunk);
        }
    }

    /// What is around the cells `marks` names changed: they are to be looked at when their chunk's turn
    /// comes ([`Self::read`]), if it holds a block some cover takes.
    pub(crate) fn mark(&mut self, world: &VoxelWorld, marks: &Marks) {
        for (chunk, changed) in marks.chunks() {
            let Some(blocks) = world.chunk(chunk) else {
                continue;
            };
            let takes = |&id: &BlockId| self.rules.takes(id);
            if blocks.palette().is_none_or(|ids| ids.iter().any(takes)) {
                let front = self.chunks.entry(chunk).or_default();
                front.marked.get_or_insert_default().join(changed);
                self.checking.insert(chunk);
            }
        }
    }

    /// The marked cells of `chunk` that some cover takes are to be judged; what finding them weighs, in
    /// cells judged.
    pub(crate) fn read(&mut self, world: &VoxelWorld, chunk: ChunkPos) -> usize {
        let (Some(front), Some(blocks)) = (self.chunks.get_mut(&chunk), world.chunk(chunk)) else {
            return 0;
        };
        let Some(marked) = front.marked.take() else {
            return 0;
        };
        let mut read = 0_usize;
        for at in marked.cells() {
            read += 1;
            if self.rules.takes(blocks.get(at)) || front.owed.contains_key(&at) {
                front.checks.insert(at);
            }
        }
        read.div_ceil(READS_PER_CHECK)
    }

    /// The next chunk with a cell to judge.
    pub(crate) fn next_to_check(&mut self) -> Option<ChunkPos> {
        let chunk = round_robin(&self.checking, self.judged).next()?;
        self.judged = Some(chunk);
        Some(chunk)
    }

    /// The next cell of `chunk` to judge, taken out.
    pub(crate) fn take_check(&mut self, chunk: ChunkPos) -> Option<BlockPos> {
        if let Some(front) = self.chunks.get_mut(&chunk) {
            let next = round_robin(&front.checks, front.checked).next();
            if let Some(local) = next {
                front.checks.remove(&local);
                front.checked = Some(local);
                self.checks = self.checks.saturating_add(1);
                return Some(chunk.block(local));
            }
            if front.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
        self.checking.remove(&chunk);
        None
    }

    /// The cell `pos`, where `here` stands, is to be taken at the tick `turn`: as it was already, if the
    /// same block was. Not when as many of its chunk wait as may, `max`.
    pub(crate) fn owe(&mut self, pos: BlockPos, here: BlockId, turn: u32, max: usize) {
        let (chunk, local) = pos.split();
        let front = self.chunks.entry(chunk).or_default();
        match front.owed.get(&local) {
            Some(owed) if owed.here == here => return,
            Some(owed) => {
                front.turns.remove(&(owed.turn, local));
            }
            None if front.owed.len() >= max => {
                if front.is_empty() {
                    self.chunks.remove(&chunk);
                }
                if !self.warned {
                    self.warned = true;
                    warn!(
                        ?chunk,
                        max,
                        "operator alert: as many cells of a chunk as may wait to be taken by the \
                         blocks around them; those past it stay as they are until something changes \
                         near them (see `max_spreads_per_chunk`)"
                    );
                }
                self.dropped = self.dropped.saturating_add(1);
                return;
            }
            None => self.len += 1,
        }
        front.owed.insert(local, Owed { here, turn });
        front.turns.insert((turn, local));
    }

    /// Nothing takes the cell `pos` any more.
    pub(crate) fn release(&mut self, pos: BlockPos) {
        let (chunk, local) = pos.split();
        let Some(front) = self.chunks.get_mut(&chunk) else {
            return;
        };
        if let Some(owed) = front.owed.remove(&local) {
            front.turns.remove(&(owed.turn, local));
            self.len = self.len.saturating_sub(1);
            if front.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
    }

    /// The cell `pos` was taken.
    pub(crate) fn taken(&mut self, pos: BlockPos) {
        self.made = self.made.saturating_add(1);
        self.release(pos);
    }

    /// The cell `pos` could not be taken: at `turn` again.
    pub(crate) fn put_off(&mut self, pos: BlockPos, turn: u32) {
        let (chunk, local) = pos.split();
        let Some(front) = self.chunks.get_mut(&chunk) else {
            return;
        };
        if let Some(owed) = front.owed.get_mut(&local) {
            front.turns.remove(&(owed.turn, local));
            owed.turn = turn;
            front.turns.insert((turn, local));
            self.put_off = self.put_off.saturating_add(1);
        }
    }

    /// The cell `pos` is judged once `chunk` is loaded.
    pub(crate) fn park(&mut self, pos: BlockPos, chunk: ChunkPos) {
        let waiting = self.parked.entry(chunk).or_default();
        if waiting.len() < MAX_PARKED {
            waiting.insert(pos);
        } else if !waiting.contains(&pos) {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// The chunks to look at for cells to take, from the one after the last.
    pub(crate) fn chunks(&self) -> Vec<ChunkPos> {
        round_robin(&self.chunks, self.grown)
            .take(CHUNKS_LOOKED_AT)
            .collect()
    }

    /// `chunk` has its share of the tick's changes: the next tick starts after it.
    pub(crate) fn served(&mut self, chunk: ChunkPos) {
        self.grown = Some(chunk);
    }

    /// The next cell of `chunk` due at `now`, which stays so until the caller says what became of it.
    pub(crate) fn due(&self, chunk: ChunkPos, now: u32) -> Option<(BlockPos, Owed)> {
        let front = self.chunks.get(&chunk)?;
        let &(_, local) = front.turns.first().filter(|&&(turn, _)| turn <= now)?;
        Some((chunk.block(local), *front.owed.get(&local)?))
    }

    /// `chunk` entered the world: its cells `cells` are to be judged ([`SpreadRules::scan`]), and those
    /// that waited for it.
    pub(crate) fn integrated(&mut self, chunk: ChunkPos, cells: &[LocalPos]) {
        self.check(chunk, cells.iter().copied());
        for pos in self.parked.remove(&chunk).unwrap_or_default() {
            let (chunk, local) = pos.split();
            self.check(chunk, std::iter::once(local));
        }
    }

    /// The cells that are to be taken.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether nothing is to be taken, nor judged.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// The chunks with cells left to judge.
    #[must_use]
    pub fn checking(&self) -> usize {
        self.checking.len()
    }
}

impl Mechanism for SpreadUpdates {
    type Rules = SpreadRules;

    fn follow(&mut self, rules: &Arc<SpreadRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world, with its cells.
    fn unloaded(&mut self, chunk: ChunkPos) {
        self.checking.remove(&chunk);
        let front = self.chunks.remove(&chunk);
        let owed = front.map_or(0, |front| front.owed.len());
        self.len = self.len.saturating_sub(owed);
        // A cell is judged from no farther than a chunk beside its own: a cover is
        // `game_content::blocks::MAX_NEAR` cells away at most, and what its tests read as many again.
        for near in chunk.neighbourhood() {
            if let Some(waiting) = self.parked.get_mut(&near) {
                waiting.retain(|pos| pos.chunk() != chunk);
                if waiting.is_empty() {
                    self.parked.remove(&near);
                }
            }
        }
    }
}
