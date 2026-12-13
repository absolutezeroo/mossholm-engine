//! The crossings waiting past the per-tick budget: one entry per waiting player, its latest
//! cell, oldest first.
//!
//! Invariant (review of IM-6): a player has a queue entry while it has a `waiting` cell, so
//! the queue holds at most one entry per waiting player plus one per player gone since it was
//! queued. A player back in its indexed cell keeps its entry (pointing at that cell) and is
//! skipped at its turn without using the budget; dropping its `waiting` cell instead let a
//! player oscillating across a border during a backlog queue itself again and again.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

use super::grid::Cell;

#[derive(Debug)]
pub struct CrossingQueue<K> {
    queue: VecDeque<K>,
    waiting: HashMap<K, Cell>,
}

impl<K> Default for CrossingQueue<K> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            waiting: HashMap::new(),
        }
    }
}

impl<K: Copy + Eq + Hash> CrossingQueue<K> {
    /// `player` stands in `cell` and is indexed in `indexed`.
    pub fn note(&mut self, player: K, cell: Cell, indexed: Cell) {
        if cell != indexed {
            if self.waiting.insert(player, cell).is_none() {
                self.queue.push_back(player);
            }
        } else if let Some(waiting) = self.waiting.get_mut(&player) {
            *waiting = cell;
        }
    }

    /// `player` is gone: its entry, if any, becomes inert.
    pub fn forget(&mut self, player: K) {
        self.waiting.remove(&player);
    }

    pub fn clear(&mut self) {
        self.queue.clear();
        self.waiting.clear();
    }

    /// The next crossing to handle, skipping players gone or back in their indexed cell
    /// (`indexed` gives a player's indexed cell).
    pub fn next(&mut self, indexed: impl Fn(K) -> Option<Cell>) -> Option<(K, Cell)> {
        while let Some(player) = self.queue.pop_front() {
            let Some(cell) = self.waiting.remove(&player) else {
                continue;
            };
            if indexed(player) == Some(cell) {
                continue;
            }
            return Some((player, cell));
        }
        None
    }

    /// Players waiting.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Queue entries (waiting players and inert entries of players gone).
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

#[cfg(test)]
mod tests;
