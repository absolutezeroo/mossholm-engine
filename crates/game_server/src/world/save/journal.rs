//! The journal index: each loaded chunk's journal rows since its last checkpoint, their
//! total, and the two orders the checkpoint scheduler reads the head of (longest journal
//! first, oldest journal first). Every change goes through [`JournalIndex::set_rows`],
//! [`JournalIndex::mark_dirty`] and [`JournalIndex::clear_dirty`], which keep the parts in
//! step.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use game_sim::Tick;
use game_voxel::ChunkPos;

use crate::world::ticks_since;

#[derive(Debug, Default)]
pub(super) struct JournalIndex {
    /// Journal rows of each loaded chunk since its last checkpoint (read back at load, then
    /// counted): past `chunk_checkpoint_edits`, its next edit carries a checkpoint, which
    /// deletes them. Without it a chunk loaded from disk never got a checkpoint again, and
    /// its journal grew across sessions until the loader quarantined it.
    rows: BTreeMap<ChunkPos, usize>,
    /// The sum of `rows` (the scheduler's global cap).
    total: usize,
    /// The chunks with journal rows, longest journal first (ties by position): the global
    /// cap looks at its head only.
    by_rows: BTreeSet<(Reverse<usize>, ChunkPos)>,
    /// Chunks with journal rows since their last checkpoint, with the tick of the first one
    /// (or of their load, for rows read back) and its place in `age_order`: the age rule.
    dirty_since: BTreeMap<ChunkPos, (Tick, u64)>,
    /// `dirty_since` in the order the chunks became dirty (oldest first, a counter rather
    /// than the wrapping tick): the age rule looks at its head only.
    age_order: BTreeSet<(u64, ChunkPos)>,
    /// The next place in `age_order`.
    dirty_seq: u64,
}

impl JournalIndex {
    /// Journal rows of `pos` since its last checkpoint (0 if unknown).
    pub(super) fn rows(&self, pos: ChunkPos) -> usize {
        self.rows.get(&pos).copied().unwrap_or(0)
    }

    /// The journal rows of every known chunk together.
    pub(super) fn total(&self) -> usize {
        self.total
    }

    /// Sets chunk `pos`'s journal rows (`None`: forgotten), keeping `total` and `by_rows` in
    /// step.
    pub(super) fn set_rows(&mut self, pos: ChunkPos, rows: Option<usize>) {
        let before = match rows {
            Some(rows) => self.rows.insert(pos, rows),
            None => self.rows.remove(&pos),
        }
        .unwrap_or(0);
        let after = rows.unwrap_or(0);
        self.total = self.total.saturating_sub(before).saturating_add(after);
        if before > 0 {
            self.by_rows.remove(&(Reverse(before), pos));
        }
        if after > 0 {
            self.by_rows.insert((Reverse(after), pos));
        }
    }

    /// `pos` has journal rows from `now` on (kept if it had some already).
    pub(super) fn mark_dirty(&mut self, pos: ChunkPos, now: Tick) {
        if !self.dirty_since.contains_key(&pos) {
            self.dirty_seq = self.dirty_seq.wrapping_add(1);
            self.dirty_since.insert(pos, (now, self.dirty_seq));
            self.age_order.insert((self.dirty_seq, pos));
        }
    }

    /// `pos` has no journal rows any more.
    pub(super) fn clear_dirty(&mut self, pos: ChunkPos) {
        if let Some((_, seq)) = self.dirty_since.remove(&pos) {
            self.age_order.remove(&(seq, pos));
        }
    }

    /// Forgets every chunk, every part at once (no world database: nothing is kept). The
    /// counter goes on.
    pub(super) fn clear(&mut self) {
        *self = Self {
            dirty_seq: self.dirty_seq,
            ..Self::default()
        };
    }

    /// The chunks with journal rows and their rows, most rows first, ties by position.
    pub(super) fn longest_first(&self) -> impl Iterator<Item = (usize, ChunkPos)> + '_ {
        self.by_rows.iter().map(|&(Reverse(rows), pos)| (rows, pos))
    }

    /// The chunks whose journal is at least `age_ticks` old at `now`, oldest first: the head
    /// of the age order, up to the first younger journal.
    pub(super) fn older_than(
        &self,
        now: Tick,
        age_ticks: u32,
    ) -> impl Iterator<Item = ChunkPos> + '_ {
        self.age_order
            .iter()
            .map(|&(_, pos)| pos)
            .take_while(move |pos| {
                self.dirty_since
                    .get(pos)
                    .is_some_and(|&(since, _)| ticks_since(now, since) >= age_ticks)
            })
    }

    /// The chunks with journal rows, in the order they became dirty.
    #[cfg(test)]
    pub(super) fn dirty_order(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.age_order.iter().map(|&(_, pos)| pos)
    }

    /// The tick `pos` became dirty at, if it has journal rows.
    #[cfg(test)]
    pub(super) fn dirty_since(&self, pos: ChunkPos) -> Option<Tick> {
        self.dirty_since.get(&pos).map(|&(since, _)| since)
    }

    /// Chunks marked dirty.
    #[cfg(test)]
    pub(super) fn dirty_len(&self) -> usize {
        self.dirty_since.len()
    }

    /// Chunks whose rows are known (0 included).
    #[cfg(test)]
    pub(super) fn known_len(&self) -> usize {
        self.rows.len()
    }
}
