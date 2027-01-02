//! First saves: the explored chunks (generated and integrated with nothing on
//! disk) waiting for their first checkpoint, those of them the unload sweep waits for (served
//! first, at most `max_unload_waits`), and the two round robin cursors the scheduler serves
//! them with.

use std::collections::BTreeSet;

use bevy::prelude::*;

use crate::realm::RealmChunk;
use crate::round_robin::round_robin;

#[derive(Debug, Default)]
pub(super) struct FirstSaves {
    /// Explored chunks waiting for their first save.
    explored: BTreeSet<RealmChunk>,
    /// Chunks the unload sweep wants to drop that still need their first save: served first.
    /// A chunk saved since (`saved`) may stay here until the scheduler meets it.
    unload_waiting: BTreeSet<RealmChunk>,
    /// The last chunk given its first save: the next tick starts after it.
    first_cursor: Option<RealmChunk>,
    /// The last chunk the unload class saved: the next tick starts after it.
    unload_cursor: Option<RealmChunk>,
    /// Explored chunks unloaded without their first save because `max_unload_waits` chunks
    /// were already held for theirs.
    dropped: u64,
}

impl FirstSaves {
    /// `chunk` was explored: it waits for its first save.
    pub(super) fn explored(&mut self, chunk: RealmChunk) {
        self.explored.insert(chunk);
    }

    /// `chunk` waits for its first save.
    pub(super) fn needs(&self, chunk: RealmChunk) -> bool {
        self.explored.contains(&chunk)
    }

    /// How many chunks wait for their first save.
    pub(super) fn waiting(&self) -> usize {
        self.explored.len()
    }

    /// `chunk` is on disk (read back from the database): no first save. Its place in the unload
    /// class, if any, is freed when the scheduler meets it.
    pub(super) fn saved(&mut self, chunk: RealmChunk) {
        self.explored.remove(&chunk);
    }

    /// `chunk` was checkpointed or unloaded: out of both classes.
    pub(super) fn remove(&mut self, chunk: RealmChunk) {
        self.explored.remove(&chunk);
        self.unload_waiting.remove(&chunk);
    }

    /// `chunk` is wanted again: it leaves the unload class (keeping its first save).
    pub(super) fn cancel_unload_wait(&mut self, chunk: RealmChunk) {
        self.unload_waiting.remove(&chunk);
    }

    /// Nothing waits for a first save any more (the saves halted, or there is no database).
    pub(super) fn clear(&mut self) {
        self.explored.clear();
        self.unload_waiting.clear();
    }

    /// See `ChunkSaves::wants_unload`.
    pub(super) fn wants_unload(&mut self, chunk: RealmChunk, max_waits: usize) -> bool {
        if !self.explored.contains(&chunk) {
            return false;
        }
        if self.unload_waiting.contains(&chunk) {
            return true;
        }
        if self.unload_waiting.len() < max_waits {
            self.unload_waiting.insert(chunk);
            return true;
        }
        if self.dropped == 0 {
            warn!(
                max_waits,
                "explored chunks unload without their first save: the saves fall behind \
                 (see `chunk_checkpoints_per_tick` and `max_unload_waits`)"
            );
        }
        self.dropped = self.dropped.saturating_add(1);
        self.explored.remove(&chunk);
        false
    }

    /// Explored chunks unloaded without their first save since startup.
    pub(super) fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The unload class's next `budget` chunks, round robin after the last one served.
    pub(super) fn unload_turn(&self, budget: usize) -> Vec<RealmChunk> {
        round_robin(&self.unload_waiting, self.unload_cursor)
            .take(budget)
            .collect()
    }

    /// The first-save class's next `budget` chunks, round robin after the last one served.
    pub(super) fn first_turn(&self, budget: usize) -> Vec<RealmChunk> {
        round_robin(&self.explored, self.first_cursor)
            .take(budget)
            .collect()
    }

    /// The unload class saved `chunk`: its next turn starts after it.
    pub(super) fn served_unload(&mut self, chunk: RealmChunk) {
        self.unload_cursor = Some(chunk);
    }

    /// The first-save class saved `chunk`: its next turn starts after it.
    pub(super) fn served_first(&mut self, chunk: RealmChunk) {
        self.first_cursor = Some(chunk);
    }

    /// Chunks held in the unload class.
    #[cfg(test)]
    pub(super) fn waiting_len(&self) -> usize {
        self.unload_waiting.len()
    }

    /// Whether `chunk` is held in the unload class.
    #[cfg(test)]
    pub(super) fn is_waiting(&self, chunk: RealmChunk) -> bool {
        self.unload_waiting.contains(&chunk)
    }
}
