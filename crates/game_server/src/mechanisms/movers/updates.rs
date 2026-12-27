//! Which blocks that move stacks have to do so, and when: each of the loaded chunks, found by the chunks it
//! has to know of, and the dates of those that are not asleep. In memory only: all of it is found again when
//! a chunk comes back. Dates are of the world's clock.
//!
//! What wakes one gives it a date `every` later, never this tick: what comes into a block stays there that
//! long at least when it was asleep, and a row of them carries a thing one block at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::warn;
use game_voxel::{BlockId, BlockPos, ChunkPos, Face, LocalPos};

use super::{Mover, MoverRules, Way};
use crate::mechanisms::Mechanism;

/// The most of them that have to know of one chunk beside their own, or whose box is there: what lies there
/// and moves is looked for in each box. One past them moves nothing until it is written again or its chunk
/// comes back.
pub(crate) const MAX_MOVERS_PER_CHUNK: usize = 1024;

/// Past this many cells of a chunk where stacks changed in one tick, every block whose box is in that chunk
/// looks again, instead of those whose box holds one of them.
const MOST_CELLS_LOOKED_FOR: usize = 64;

/// What became of a move.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Went {
    Moved,
    /// Nothing to move, or no room for it: until something changes.
    Nothing,
    /// What it depends on is being read: until it is.
    Waits,
    /// It cannot be done before that date, and nothing will tell.
    Later(u64),
}

/// What one of them has to do one way.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Plan {
    /// `None`: it sleeps.
    date: Option<u64>,
    /// The times it still does so; `None`: as long as it is in its state.
    left: Option<u8>,
    /// Whether the first of these times waits for nothing.
    at_once: bool,
}

/// The blocks that move stacks, and counters since the start.
#[derive(Default, Debug)]
pub struct MoverUpdates {
    pub rules: Arc<MoverRules>,
    /// The state of each, by chunk. Never an empty entry.
    chunks: BTreeMap<ChunkPos, BTreeMap<LocalPos, BlockId>>,
    /// Those that have to know of each chunk ([`Mover::chunks`]). Never an empty entry.
    reached: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// How many have a box.
    boxes: usize,
    /// What each does, for the ways of its state.
    plans: BTreeMap<(BlockPos, Way), Plan>,
    /// Those with a date.
    dates: BTreeSet<(u64, BlockPos, Way)>,
    /// Those that something woke since the last [`Self::plan`].
    woken: BTreeSet<(BlockPos, Way)>,
    /// Moves made.
    pub made: u64,
    /// Looks that found nothing to move.
    pub idle: u64,
    /// Blocks past [`MAX_MOVERS_PER_CHUNK`].
    pub dropped: u64,
}

impl MoverUpdates {
    /// The state of the one at `pos`, if one is there.
    pub(crate) fn state(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk)?.get(&local).copied()
    }

    /// `block` was written at `pos`, whole in its cell; `None`: no such block. Those beside it look again.
    pub(crate) fn settled(&mut self, pos: BlockPos, block: Option<BlockId>) {
        self.settle(pos, block, false);
        self.changed(pos);
    }

    /// What `cell` holds is another, or it was read: the one there and those beside look again.
    pub(crate) fn changed(&mut self, cell: BlockPos) {
        if self.plans.is_empty() {
            return;
        }
        self.wake(cell);
        for side in Face::ALL {
            self.wake(side.neighbor(cell));
        }
    }

    fn wake(&mut self, pos: BlockPos) {
        for way in Way::ALL {
            if self.plans.contains_key(&(pos, way)) {
                self.woken.insert((pos, way));
            }
        }
    }

    /// `block` is at `pos`; `arrives`: it came with its chunk, as it was left.
    fn settle(&mut self, pos: BlockPos, block: Option<BlockId>, arrives: bool) {
        let rules = Arc::clone(&self.rules);
        let block = block.filter(|&id| rules.mover(id).is_some());
        let old = self.state(pos);
        if old == block {
            return;
        }
        let before = old.map(|old| (old, self.remove(pos)));
        let Some((block, mover)) = block.and_then(|id| Some((id, rules.mover(id)?))) else {
            return;
        };
        if !self.insert(pos, block, mover) {
            return;
        }
        for way in Way::ALL {
            let Some(moving) = mover.way(way) else {
                continue;
            };
            let did = before.as_ref().and_then(|(old, plans)| {
                let known = rules.moving(*old, way)?;
                Some((known, plans.iter().find(|(own, _)| *own == way)?.1))
            });
            let plan = match did {
                // The rest of its state is another, not what it does.
                Some((known, plan)) if known == moving => plan,
                // It goes on, elsewhere or otherwise.
                Some((known, plan)) if known.times.is_some() == moving.times.is_some() => {
                    Plan { date: None, ..plan }
                }
                None if arrives => Plan {
                    left: moving.times.map(|_| 0),
                    ..Plan::default()
                },
                _ => Plan {
                    left: moving.times,
                    at_once: moving.times.is_some(),
                    date: None,
                },
            };
            self.plans.insert((pos, way), plan);
            match plan.date {
                Some(date) => {
                    self.dates.insert((date, pos, way));
                }
                None => {
                    self.woken.insert((pos, way));
                }
            }
        }
    }

    /// Whether there was room for it.
    fn insert(&mut self, pos: BlockPos, block: BlockId, mover: &Mover) -> bool {
        let chunks = mover.chunks(pos);
        let full = |chunk: &&ChunkPos| {
            let reached = self.reached.get(chunk);
            reached.is_some_and(|reached| reached.len() >= MAX_MOVERS_PER_CHUNK)
        };
        if let Some(chunk) = chunks.iter().find(full) {
            if self.dropped == 0 {
                warn!(
                    ?pos,
                    ?chunk,
                    max = MAX_MOVERS_PER_CHUNK,
                    "operator alert: too many blocks gather and throw items in this chunk; those past the \
                     bound move nothing"
                );
            }
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        for chunk in chunks {
            self.reached.entry(chunk).or_default().insert(pos);
        }
        if mover.cells(pos).is_some() {
            self.boxes = self.boxes.saturating_add(1);
        }
        let (chunk, local) = pos.split();
        self.chunks.entry(chunk).or_default().insert(local, block);
        true
    }

    /// The one at `pos` is there no more: what it had to do.
    fn remove(&mut self, pos: BlockPos) -> Vec<(Way, Plan)> {
        let (chunk, local) = pos.split();
        let Some(own) = self.chunks.get_mut(&chunk) else {
            return Vec::new();
        };
        let Some(block) = own.remove(&local) else {
            return Vec::new();
        };
        if own.is_empty() {
            self.chunks.remove(&chunk);
        }
        let rules = Arc::clone(&self.rules);
        if let Some(mover) = rules.mover(block) {
            for chunk in mover.chunks(pos) {
                if let Some(reached) = self.reached.get_mut(&chunk) {
                    reached.remove(&pos);
                    if reached.is_empty() {
                        self.reached.remove(&chunk);
                    }
                }
            }
            if mover.cells(pos).is_some() {
                self.boxes = self.boxes.saturating_sub(1);
            }
        }
        let mut plans = Vec::new();
        for way in Way::ALL {
            self.woken.remove(&(pos, way));
            if let Some(plan) = self.plans.remove(&(pos, way)) {
                if let Some(date) = plan.date {
                    self.dates.remove(&(date, pos, way));
                }
                plans.push((way, plan));
            }
        }
        plans
    }

    /// Whether some block of the loaded chunks picks up what lies in the world.
    pub(crate) fn has_boxes(&self) -> bool {
        self.boxes > 0
    }

    /// Those that have to know of `chunk`, and whose box holds what `holds` says of its two corners.
    fn boxed(
        &self,
        chunk: ChunkPos,
        holds: impl Fn((BlockPos, BlockPos)) -> bool,
    ) -> Vec<(BlockPos, Way)> {
        let reached = self.reached.get(&chunk).into_iter().flatten().copied();
        let looks = reached.filter(|&pos| {
            let mover = self.state(pos).and_then(|block| self.rules.mover(block));
            mover.and_then(|mover| mover.cells(pos)).is_some_and(&holds)
        });
        looks.map(|pos| (pos, Way::Gathers)).collect()
    }

    /// Something of the stacks lying in `cells` is another: those whose box holds one look again.
    pub(crate) fn stirred(&mut self, cells: impl IntoIterator<Item = BlockPos>) {
        let mut by_chunk: BTreeMap<ChunkPos, Vec<BlockPos>> = BTreeMap::new();
        for cell in cells {
            by_chunk.entry(cell.chunk()).or_default().push(cell);
        }
        for (chunk, cells) in by_chunk {
            let found = if cells.len() > MOST_CELLS_LOOKED_FOR {
                self.boxed(chunk, |_| true)
            } else {
                self.boxed(chunk, |(low, high)| {
                    cells.iter().any(|cell| {
                        (low.x..=high.x).contains(&cell.x)
                            && (low.y..=high.y).contains(&cell.y)
                            && (low.z..=high.z).contains(&cell.z)
                    })
                })
            };
            self.woken.extend(found);
        }
    }

    /// The stacks lying in `chunk` are known from now on.
    pub(crate) fn known(&mut self, chunk: ChunkPos) {
        let found = self.boxed(chunk, |_| true);
        self.woken.extend(found);
    }

    /// `chunk` entered the world, its cells `moving` ([`MoverRules::scan`]) holding what `block` says. Those of
    /// others that have to know of it look again.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        moving: &[LocalPos],
        block: impl Fn(BlockPos) -> Option<BlockId>,
    ) {
        for &local in moving {
            let pos = chunk.block(local);
            self.settle(pos, block(pos), true);
        }
        let reached = self.reached.get(&chunk).cloned();
        for pos in reached.into_iter().flatten() {
            self.wake(pos);
        }
    }

    /// Gives a date to each that something woke and that has none.
    pub(crate) fn plan(&mut self, now: u64) {
        for (pos, way) in std::mem::take(&mut self.woken) {
            let every = self.every(pos, way);
            let Some(plan) = self.plans.get_mut(&(pos, way)) else {
                continue;
            };
            if plan.date.is_some() || plan.left == Some(0) {
                continue;
            }
            let wait = if plan.at_once { 0 } else { every };
            plan.at_once = false;
            let date = now.saturating_add(wait);
            plan.date = Some(date);
            self.dates.insert((date, pos, way));
        }
    }

    fn every(&self, pos: BlockPos, way: Way) -> u64 {
        let moving = self.state(pos).and_then(|id| self.rules.moving(id, way));
        moving.map_or(1, |moving| moving.every)
    }

    /// The first one that has something to do by `now`, which then sleeps until [`Self::went`] says otherwise.
    pub(crate) fn due(&mut self, now: u64) -> Option<(BlockPos, Way)> {
        let &(date, pos, way) = self.dates.first().filter(|&&(date, ..)| date <= now)?;
        self.dates.remove(&(date, pos, way));
        if let Some(plan) = self.plans.get_mut(&(pos, way)) {
            plan.date = None;
        }
        Some((pos, way))
    }

    /// The one at `pos` did what [`Self::due`] asked of it at `now`. One that does so a number of times does
    /// not try the same time twice, but for one that could not be tried.
    pub(crate) fn went(&mut self, (pos, way): (BlockPos, Way), went: Went, now: u64) {
        match went {
            Went::Moved => self.made = self.made.saturating_add(1),
            Went::Nothing | Went::Waits | Went::Later(_) => self.idle = self.idle.saturating_add(1),
        }
        let next = now.saturating_add(self.every(pos, way));
        let Some(plan) = self.plans.get_mut(&(pos, way)) else {
            return;
        };
        let date = match (&mut plan.left, went) {
            (Some(left), Went::Moved | Went::Nothing) => {
                *left = left.saturating_sub(1);
                (*left > 0).then_some(next)
            }
            (None, Went::Moved) => Some(next),
            (None, Went::Nothing) | (_, Went::Waits) => None,
            (_, Went::Later(date)) => Some(date.max(next)),
        };
        plan.date = date;
        self.dates.extend(date.map(|date| (date, pos, way)));
    }

    /// Those that have something to do, now or later.
    #[must_use]
    pub fn len(&self) -> usize {
        self.dates.len() + self.woken.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dates.is_empty() && self.woken.is_empty()
    }
}

impl Mechanism for MoverUpdates {
    type Rules = MoverRules;

    fn follow(&mut self, rules: &Arc<MoverRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world: so do its blocks. Those of others beside it go on without it.
    fn unloaded(&mut self, chunk: ChunkPos) {
        let own = self.chunks.get(&chunk).into_iter().flatten();
        let own: Vec<BlockPos> = own.map(|(&local, _)| chunk.block(local)).collect();
        for pos in own {
            self.remove(pos);
        }
    }
}
