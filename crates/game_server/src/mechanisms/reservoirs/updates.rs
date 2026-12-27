//! Which blocks that keep a fluid have something to do, and when: each of the loaded chunks, the dates of
//! those that move some and are not asleep, and those whose level is to be looked at. In memory only: all of
//! it is found again when a chunk comes back. Dates are of the world's clock.
//!
//! What wakes one gives it a date `every` later, never this tick, as for the blocks that move stacks
//! ([`crate::mechanisms::MoverUpdates`]): a row of them carries a fluid one block at a time.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::warn;
use game_voxel::{BlockId, BlockPos, ChunkPos, Face, LocalPos};

use super::{ReservoirRules, Way};
use crate::mechanisms::Mechanism;

/// The most of them in one chunk: those that touch a chunk look again as it comes. One past them neither
/// moves anything nor shows what it holds until it is written again or its chunk comes back.
pub(crate) const MAX_RESERVOIRS_PER_CHUNK: usize = 4_096;

/// What became of a move.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Went {
    Moved,
    /// Nothing to move, or no room for it: until something changes.
    Nothing,
    /// The world has no room for the change now, and nothing will tell when it has: at that date.
    Later(u64),
}

/// The blocks that keep a fluid, and counters since the start.
#[derive(Default, Debug)]
pub struct ReservoirUpdates {
    pub rules: Arc<ReservoirRules>,
    /// The state of each, by chunk. Never an empty entry.
    chunks: BTreeMap<ChunkPos, BTreeMap<LocalPos, BlockId>>,
    /// When each has something to do, for the ways of its state; `None`: it sleeps.
    plans: BTreeMap<(BlockPos, Way), Option<u64>>,
    /// Those with a date.
    dates: BTreeSet<(u64, BlockPos, Way)>,
    /// Those that something woke since the last [`Self::plan`].
    woken: BTreeSet<(BlockPos, Way)>,
    /// Those whose level is to be looked at, each once: since when, or from when for one put off.
    unseen: BTreeMap<BlockPos, u64>,
    /// The same by date: the first is served first.
    looks: BTreeSet<(u64, BlockPos)>,
    /// The date of the last [`Self::plan`].
    clock: u64,
    /// Moves made.
    pub made: u64,
    /// Looks that moved nothing.
    pub idle: u64,
    /// Levels put off, a player being in the way or for want of room.
    pub put_off: u64,
    /// Blocks past [`MAX_RESERVOIRS_PER_CHUNK`].
    pub dropped: u64,
}

impl ReservoirUpdates {
    /// The state of the one at `pos`, if one is there.
    pub(crate) fn state(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk)?.get(&local).copied()
    }

    /// When the one at `pos` has something to do that `way`: `Some(None)` while it sleeps, `None` for one that
    /// does nothing, past the bound of its chunk for instance.
    pub(crate) fn planned(&self, pos: BlockPos, way: Way) -> Option<Option<u64>> {
        self.plans.get(&(pos, way)).copied()
    }

    /// `block` was written at `pos`, whole in its cell, or its fluid was; `None`: no such block. Those beside
    /// it look again.
    pub(crate) fn settled(&mut self, pos: BlockPos, block: Option<BlockId>) {
        self.settle(pos, block);
        self.changed(pos);
    }

    /// What there is at `cell`, or what the block there holds, is another: that one and those beside look
    /// again.
    pub(crate) fn changed(&mut self, cell: BlockPos) {
        if self.chunks.is_empty() {
            return;
        }
        self.look(cell);
        self.wake(cell);
        for side in Face::ALL {
            self.wake(side.neighbor(cell));
        }
    }

    /// The level of the one at `pos` is to be looked at, if it shows one.
    fn look(&mut self, pos: BlockPos) {
        let own = self.state(pos).and_then(|id| self.rules.reservoir(id));
        if own.is_some_and(|own| !own.shows.is_empty()) {
            self.look_from(pos, self.clock);
        }
    }

    /// The level of the one at `pos` is to be looked at from `date` on, unless it waits for that already.
    fn look_from(&mut self, pos: BlockPos, date: u64) {
        if let Entry::Vacant(place) = self.unseen.entry(pos) {
            place.insert(date);
            self.looks.insert((date, pos));
        }
    }

    fn wake(&mut self, pos: BlockPos) {
        for way in Way::ALL {
            if self.plans.contains_key(&(pos, way)) {
                self.woken.insert((pos, way));
            }
        }
    }

    fn settle(&mut self, pos: BlockPos, block: Option<BlockId>) {
        let rules = Arc::clone(&self.rules);
        let old = self.state(pos);
        let block = block.filter(|&id| rules.active(id).is_some());
        if old == block {
            return;
        }
        let before = self.remove(pos);
        let Some((block, own)) = block.and_then(|id| Some((id, rules.active(id)?))) else {
            return;
        };
        if !self.insert(pos, block) {
            return;
        }
        self.look(pos);
        for way in Way::ALL {
            let Some(pouring) = own.way(way) else {
                continue;
            };
            // The rest of its state is another, not what it does: it goes on.
            let same = old
                .and_then(|old| rules.reservoir(old)?.way(way))
                .is_some_and(|did| did == pouring);
            let known = before.iter().find(|(known, _)| *known == way);
            let date = known.and_then(|&(_, date)| date).filter(|_| same);
            self.plans.insert((pos, way), date);
            match date {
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
    fn insert(&mut self, pos: BlockPos, block: BlockId) -> bool {
        let (chunk, local) = pos.split();
        let held = self.chunks.get(&chunk).map_or(0, BTreeMap::len);
        if held >= MAX_RESERVOIRS_PER_CHUNK {
            if self.dropped == 0 {
                warn!(
                    ?pos,
                    max = MAX_RESERVOIRS_PER_CHUNK,
                    "operator alert: too many blocks move or show fluids in this chunk; those past the \
                     bound do nothing"
                );
            }
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        self.chunks.entry(chunk).or_default().insert(local, block);
        true
    }

    /// The one at `pos` is there no more: what it had to do.
    fn remove(&mut self, pos: BlockPos) -> Vec<(Way, Option<u64>)> {
        let (chunk, local) = pos.split();
        let Some(own) = self.chunks.get_mut(&chunk) else {
            return Vec::new();
        };
        if own.remove(&local).is_none() {
            return Vec::new();
        }
        if own.is_empty() {
            self.chunks.remove(&chunk);
        }
        if let Some(date) = self.unseen.remove(&pos) {
            self.looks.remove(&(date, pos));
        }
        let mut plans = Vec::new();
        for way in Way::ALL {
            self.woken.remove(&(pos, way));
            if let Some(date) = self.plans.remove(&(pos, way)) {
                if let Some(date) = date {
                    self.dates.remove(&(date, pos, way));
                }
                plans.push((way, date));
            }
        }
        plans
    }

    /// `chunk` entered the world, its cells `keeping` ([`ReservoirRules::scan`]) holding what `block` says.
    /// Those of the chunks beside it that touch it look again.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        keeping: &[LocalPos],
        block: impl Fn(BlockPos) -> Option<BlockId>,
    ) {
        for &local in keeping {
            let pos = chunk.block(local);
            self.settle(pos, block(pos));
        }
        for side in Face::ALL {
            let beside = chunk.adjacent(side);
            let own = self.chunks.get(&beside).into_iter().flatten();
            let touching: Vec<BlockPos> = own
                .map(|(&local, _)| beside.block(local))
                .filter(|&pos| side.opposite().neighbor(pos).chunk() == chunk)
                .collect();
            for pos in touching {
                self.wake(pos);
            }
        }
    }

    /// Gives a date to each that something woke and that has none.
    pub(crate) fn plan(&mut self, now: u64) {
        self.clock = now;
        for (pos, way) in std::mem::take(&mut self.woken) {
            let date = now.saturating_add(self.every(pos, way));
            if let Some(plan) = self.plans.get_mut(&(pos, way))
                && plan.is_none()
            {
                *plan = Some(date);
                self.dates.insert((date, pos, way));
            }
        }
    }

    fn every(&self, pos: BlockPos, way: Way) -> u64 {
        let own = self.state(pos).and_then(|id| self.rules.reservoir(id));
        own.and_then(|own| own.way(way))
            .map_or(1, |pouring| pouring.every)
    }

    /// The first one that has something to do by `now`, which then sleeps until [`Self::went`] says otherwise.
    pub(crate) fn due(&mut self, now: u64) -> Option<(BlockPos, Way)> {
        let &(date, pos, way) = self.dates.first().filter(|&&(date, ..)| date <= now)?;
        self.dates.remove(&(date, pos, way));
        if let Some(plan) = self.plans.get_mut(&(pos, way)) {
            *plan = None;
        }
        Some((pos, way))
    }

    /// The one at `pos` did what [`Self::due`] asked of it at `now`.
    pub(crate) fn went(&mut self, (pos, way): (BlockPos, Way), went: Went, now: u64) {
        let next = now.saturating_add(self.every(pos, way));
        let date = match went {
            Went::Moved => Some(next),
            Went::Nothing => None,
            Went::Later(date) => Some(date.max(next)),
        };
        if went == Went::Moved {
            self.made = self.made.saturating_add(1);
        } else {
            self.idle = self.idle.saturating_add(1);
        }
        if let Some(plan) = self.plans.get_mut(&(pos, way)) {
            *plan = date;
            self.dates.extend(date.map(|date| (date, pos, way)));
        }
    }

    /// The next one whose level is to be looked at by `now`.
    pub(crate) fn next_unseen(&mut self, now: u64) -> Option<BlockPos> {
        let &(date, pos) = self.looks.first().filter(|&&(date, _)| date <= now)?;
        self.looks.remove(&(date, pos));
        self.unseen.remove(&pos);
        Some(pos)
    }

    /// The level of the one at `pos` could not be shown: at `date`, again.
    pub(crate) fn put_off(&mut self, pos: BlockPos, date: u64) {
        self.put_off = self.put_off.saturating_add(1);
        self.look_from(pos, date);
    }

    /// Those that have something to do, now or later.
    #[must_use]
    pub fn len(&self) -> usize {
        self.dates.len() + self.woken.len() + self.looks.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Mechanism for ReservoirUpdates {
    type Rules = ReservoirRules;

    fn follow(&mut self, rules: &Arc<ReservoirRules>) {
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
