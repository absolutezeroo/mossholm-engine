//! The visible cap (ADR 0032, step IM-10): each client receives at most `max` of its candidate
//! players (the grid's visible pairs), the nearest first.
//!
//! Unlike the grid, the relation is directed: `observer` may receive `target` while `target`'s
//! client, holding nearer players, does not receive `observer`. Rules:
//! - a selected target is always a candidate (a lost candidate is dropped at once);
//! - an observer with room takes a new candidate at once; a full one waits for its recompute;
//! - a recompute keeps the `max` best scores, a score being the distance in blocks, lowered
//!   by `margin` for a target already selected (so a crowd standing still swaps nobody, and a
//!   newcomer replaces a selected target only when nearer by more than the margin), ties by
//!   key; after it, `min(max, candidates)` targets are selected.
//!
//! The caller decides when to recompute (a budget per tick); this module only keeps the sets
//! and reports what changed.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// `observer`'s client now receives `target`, or no longer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SeenChange<K> {
    pub observer: K,
    pub target: K,
    pub visible: bool,
}

#[derive(Debug)]
pub struct VisibleCap<K> {
    max: usize,
    margin: u32,
    selected: HashMap<K, HashSet<K>>,
    selected_by: HashMap<K, HashSet<K>>,
    received: usize,
}

impl<K: Copy + Eq + Hash + Ord> VisibleCap<K> {
    pub fn new(max: usize, margin: u32) -> Self {
        Self {
            max,
            margin,
            selected: HashMap::new(),
            selected_by: HashMap::new(),
            received: 0,
        }
    }

    pub fn sees(&self, observer: K, target: K) -> bool {
        self.selected
            .get(&observer)
            .is_some_and(|set| set.contains(&target))
    }

    /// The targets `observer` receives, in no order.
    pub fn seen_by(&self, observer: K) -> impl Iterator<Item = K> + '_ {
        (self.selected.get(&observer).into_iter())
            .flatten()
            .copied()
    }

    /// How many targets `observer` receives.
    pub fn count(&self, observer: K) -> usize {
        self.selected.get(&observer).map_or(0, HashSet::len)
    }

    /// Targets received over all observers (constant time).
    pub fn received(&self) -> usize {
        self.received
    }

    /// `a` and `b` became candidates of each other: each side with room receives the other
    /// at once; a full side is pushed to `full` (to recompute).
    pub fn candidate_gained(
        &mut self,
        a: K,
        b: K,
        out: &mut Vec<SeenChange<K>>,
        full: &mut Vec<K>,
    ) {
        for (observer, target) in [(a, b), (b, a)] {
            if self.count(observer) < self.max {
                if self.select(observer, target) {
                    out.push(SeenChange {
                        observer,
                        target,
                        visible: true,
                    });
                }
            } else {
                full.push(observer);
            }
        }
    }

    /// `a` and `b` are no longer candidates of each other: dropped both ways; an observer that
    /// lost a target is pushed to `freed` (it has room for another).
    pub fn candidate_lost(&mut self, a: K, b: K, out: &mut Vec<SeenChange<K>>, freed: &mut Vec<K>) {
        for (observer, target) in [(a, b), (b, a)] {
            if self.deselect(observer, target) {
                out.push(SeenChange {
                    observer,
                    target,
                    visible: false,
                });
                freed.push(observer);
            }
        }
    }

    /// `key` is gone: forgotten as observer and as target, without changes (its entity is
    /// despawned); the observers that received it are pushed to `freed`.
    pub fn remove(&mut self, key: K, freed: &mut Vec<K>) {
        if let Some(targets) = self.selected.remove(&key) {
            self.received = self.received.saturating_sub(targets.len());
            for target in targets {
                if let Some(set) = self.selected_by.get_mut(&target) {
                    set.remove(&key);
                    if set.is_empty() {
                        self.selected_by.remove(&target);
                    }
                }
            }
        }
        if let Some(observers) = self.selected_by.remove(&key) {
            self.received = self.received.saturating_sub(observers.len());
            let mut observers: Vec<K> = observers.into_iter().collect();
            observers.sort_unstable();
            for observer in observers {
                if let Some(set) = self.selected.get_mut(&observer) {
                    set.remove(&key);
                    if set.is_empty() {
                        self.selected.remove(&observer);
                    }
                }
                freed.push(observer);
            }
        }
    }

    /// Chooses `observer`'s targets among `candidates` (each with its distance in blocks):
    /// the `max` best scores (see the module), and reports the difference, sorted by target.
    pub fn recompute(
        &mut self,
        observer: K,
        candidates: &[(K, u32)],
        out: &mut Vec<SeenChange<K>>,
    ) {
        let start = out.len();
        let mut ranked: Vec<(u32, K)> = candidates
            .iter()
            .map(|&(target, distance)| {
                let score = if self.sees(observer, target) {
                    distance.saturating_sub(self.margin)
                } else {
                    distance
                };
                (score, target)
            })
            .collect();
        ranked.sort_unstable();
        let chosen: HashSet<K> = ranked
            .iter()
            .take(self.max)
            .map(|&(_, target)| target)
            .collect();
        let current: Vec<K> = self
            .selected
            .get(&observer)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        for target in current {
            if !chosen.contains(&target) && self.deselect(observer, target) {
                out.push(SeenChange {
                    observer,
                    target,
                    visible: false,
                });
            }
        }
        for &target in &chosen {
            if self.select(observer, target) {
                out.push(SeenChange {
                    observer,
                    target,
                    visible: true,
                });
            }
        }
        out[start..].sort_unstable_by_key(|change| change.target);
    }

    fn select(&mut self, observer: K, target: K) -> bool {
        let added = self.selected.entry(observer).or_default().insert(target);
        if added {
            self.selected_by.entry(target).or_default().insert(observer);
            self.received += 1;
        }
        added
    }

    fn deselect(&mut self, observer: K, target: K) -> bool {
        let Some(set) = self.selected.get_mut(&observer) else {
            return false;
        };
        if !set.remove(&target) {
            return false;
        }
        if set.is_empty() {
            self.selected.remove(&observer);
        }
        if let Some(set) = self.selected_by.get_mut(&target) {
            set.remove(&observer);
            if set.is_empty() {
                self.selected_by.remove(&target);
            }
        }
        self.received = self.received.saturating_sub(1);
        true
    }
}

#[cfg(test)]
mod tests;
