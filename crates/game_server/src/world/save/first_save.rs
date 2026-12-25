//! First saves (step S4b-6a): the explored chunks (generated and integrated with nothing on
//! disk) waiting for their first checkpoint, those of them the unload sweep waits for (served
//! first, at most `max_unload_waits`), and the two round robin cursors the scheduler serves
//! them with.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_voxel::ChunkPos;

use crate::world::round_robin;

#[derive(Debug, Default)]
pub(super) struct FirstSaves {
    /// Explored chunks waiting for their first save.
    explored: BTreeSet<ChunkPos>,
    /// Chunks the unload sweep wants to drop that still need their first save: served first.
    /// A chunk saved since (`saved`) may stay here until the scheduler meets it.
    unload_waiting: BTreeSet<ChunkPos>,
    /// The last chunk given its first save: the next tick starts after it.
    first_cursor: Option<ChunkPos>,
    /// The last chunk the unload class saved: the next tick starts after it.
    unload_cursor: Option<ChunkPos>,
    /// Explored chunks unloaded without their first save because `max_unload_waits` chunks
    /// were already held for theirs.
    dropped: u64,
}

impl FirstSaves {
    /// `pos` was explored: it waits for its first save.
    pub(super) fn explored(&mut self, pos: ChunkPos) {
        self.explored.insert(pos);
    }

    /// `pos` waits for its first save.
    pub(super) fn needs(&self, pos: ChunkPos) -> bool {
        self.explored.contains(&pos)
    }

    /// How many chunks wait for their first save.
    pub(super) fn waiting(&self) -> usize {
        self.explored.len()
    }

    /// `pos` is on disk (read back from the database): no first save. Its place in the unload
    /// class, if any, is freed when the scheduler meets it.
    pub(super) fn saved(&mut self, pos: ChunkPos) {
        self.explored.remove(&pos);
    }

    /// `pos` was checkpointed or unloaded: out of both classes.
    pub(super) fn remove(&mut self, pos: ChunkPos) {
        self.explored.remove(&pos);
        self.unload_waiting.remove(&pos);
    }

    /// `pos` is wanted again: it leaves the unload class (keeping its first save).
    pub(super) fn cancel_unload_wait(&mut self, pos: ChunkPos) {
        self.unload_waiting.remove(&pos);
    }

    /// Nothing waits for a first save any more (the saves halted, or there is no database).
    pub(super) fn clear(&mut self) {
        self.explored.clear();
        self.unload_waiting.clear();
    }

    /// See `ChunkSaves::wants_unload`.
    pub(super) fn wants_unload(&mut self, pos: ChunkPos, max_waits: usize) -> bool {
        if !self.explored.contains(&pos) {
            return false;
        }
        if self.unload_waiting.contains(&pos) {
            return true;
        }
        if self.unload_waiting.len() < max_waits {
            self.unload_waiting.insert(pos);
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
        self.explored.remove(&pos);
        false
    }

    /// Explored chunks unloaded without their first save since startup.
    pub(super) fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The unload class's next `budget` chunks, round robin after the last one served.
    pub(super) fn unload_turn(&self, budget: usize) -> Vec<ChunkPos> {
        round_robin(&self.unload_waiting, self.unload_cursor)
            .take(budget)
            .collect()
    }

    /// The first-save class's next `budget` chunks, round robin after the last one served.
    pub(super) fn first_turn(&self, budget: usize) -> Vec<ChunkPos> {
        round_robin(&self.explored, self.first_cursor)
            .take(budget)
            .collect()
    }

    /// The unload class saved `pos`: its next turn starts after it.
    pub(super) fn served_unload(&mut self, pos: ChunkPos) {
        self.unload_cursor = Some(pos);
    }

    /// The first-save class saved `pos`: its next turn starts after it.
    pub(super) fn served_first(&mut self, pos: ChunkPos) {
        self.first_cursor = Some(pos);
    }

    /// Chunks held in the unload class.
    #[cfg(test)]
    pub(super) fn waiting_len(&self) -> usize {
        self.unload_waiting.len()
    }

    /// Whether `pos` is held in the unload class.
    #[cfg(test)]
    pub(super) fn is_waiting(&self, pos: ChunkPos) -> bool {
        self.unload_waiting.contains(&pos)
    }
}
