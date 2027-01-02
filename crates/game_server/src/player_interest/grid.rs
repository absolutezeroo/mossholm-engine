//! Pure index of players by interest cell, with the visible pairs and their hysteresis.
//!
//! Rules (ADR 0032): a pair whose Chebyshev cell distance is at most `radius` is visible,
//! one past `radius + hysteresis` is hidden, one in between keeps its state. Visibility is
//! symmetric (one radius for everyone) and a player never pairs with itself. The work of a
//! move is bounded by the window it scans and the pairs the mover holds, never by the number
//! of players on the server.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use game_persistence::RealmId;
use game_voxel::ChunkPos;

/// A chunk column of a realm: the horizontal part of a `ChunkPos` (interest ignores height, ADR
/// 0032).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Cell {
    pub realm: RealmId,
    pub x: i32,
    pub z: i32,
}

impl Cell {
    /// The column a chunk of `realm` belongs to.
    pub fn of(realm: RealmId, chunk: ChunkPos) -> Self {
        Self {
            realm,
            x: chunk.x,
            z: chunk.z,
        }
    }

    /// Chebyshev distance in cells, without overflow whatever the cells; `u32::MAX` between two
    /// realms, whatever their columns.
    pub fn distance(self, other: Self) -> u32 {
        if self.realm != other.realm {
            return u32::MAX;
        }
        self.x.abs_diff(other.x).max(self.z.abs_diff(other.z))
    }

    /// Every cell within `radius` of this one, row by row. A cell near `i32`'s ends yields
    /// only the cells that exist.
    fn window(self, radius: u32) -> impl Iterator<Item = Self> {
        let r = i64::from(radius);
        let range = |c: i32| {
            let lo = (i64::from(c) - r).max(i64::from(i32::MIN));
            let hi = (i64::from(c) + r).min(i64::from(i32::MAX));
            // Both ends are within `i32` after the clamps.
            (i32::try_from(lo).unwrap_or(i32::MIN))..=(i32::try_from(hi).unwrap_or(i32::MAX))
        };
        let zs = range(self.z);
        range(self.x).flat_map(move |x| zs.clone().map(move |z| Self { x, z, ..self }))
    }
}

/// One pair whose visibility changed: `a` and `b` now see each other, or no longer do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PairChange<K> {
    pub a: K,
    pub b: K,
    pub visible: bool,
}

/// The index: where each player is, who is in each cell, and the visible pairs.
#[derive(Debug)]
pub struct InterestGrid<K> {
    radius: u32,
    hysteresis: u32,
    at: HashMap<K, Cell>,
    cells: HashMap<Cell, Vec<K>>,
    visible: HashMap<K, HashSet<K>>,
    /// Visible pairs, kept with `visible` (each pair once).
    pairs: usize,
}

impl<K: Copy + Eq + Hash + Ord> InterestGrid<K> {
    /// An empty grid: pairs are visible within `radius` cells and hidden past
    /// `radius + hysteresis`.
    pub fn new(radius: u32, hysteresis: u32) -> Self {
        Self {
            radius,
            hysteresis,
            at: HashMap::new(),
            cells: HashMap::new(),
            visible: HashMap::new(),
            pairs: 0,
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.at.len()
    }

    pub fn cell_of(&self, key: K) -> Option<Cell> {
        self.at.get(&key).copied()
    }

    pub fn is_visible(&self, a: K, b: K) -> bool {
        self.visible.get(&a).is_some_and(|set| set.contains(&b))
    }

    /// The players `key` sees, in key order.
    pub fn visible_to(&self, key: K) -> Vec<K> {
        let mut keys: Vec<K> = self
            .visible
            .get(&key)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        keys.sort_unstable();
        keys
    }

    /// Visible pairs (each pair once), in constant time.
    pub fn pair_count(&self) -> usize {
        self.pairs
    }

    /// How many players `key` sees.
    pub fn visible_count(&self, key: K) -> usize {
        self.visible.get(&key).map_or(0, HashSet::len)
    }

    /// Places `key` in `cell` (a new player, or a known one moved there: then it is a
    /// move) and appends the pairs that changed to `out`, `a` always being `key`, sorted by
    /// `b`.
    pub fn place(&mut self, key: K, cell: Cell, out: &mut Vec<PairChange<K>>) {
        let start = out.len();
        let from = self.at.get(&key).copied();
        if from == Some(cell) {
            return;
        }
        if let Some(from) = from {
            self.leave_cell(key, from);
            // Hide what is now past `radius + hysteresis`; the band keeps its state.
            let hide: Vec<K> = self
                .visible
                .get(&key)
                .into_iter()
                .flatten()
                .copied()
                .filter(|other| {
                    self.at.get(other).is_some_and(|&c| {
                        c.distance(cell) > self.radius.saturating_add(self.hysteresis)
                    })
                })
                .collect();
            for other in hide {
                self.unlink(key, other);
                out.push(PairChange {
                    a: key,
                    b: other,
                    visible: false,
                });
            }
        }
        self.at.insert(key, cell);
        self.cells.entry(cell).or_default().push(key);
        // Show what is now within `radius`. Cells already within `radius` of the old cell
        // hold only visible players (the invariant), so a step scans the new edge only.
        let mut show = Vec::new();
        for c in cell.window(self.radius) {
            if from.is_some_and(|from| from.distance(c) <= self.radius) {
                continue;
            }
            for &other in self.cells.get(&c).into_iter().flatten() {
                if other != key && !self.is_visible(key, other) {
                    show.push(other);
                }
            }
        }
        for other in show {
            self.link(key, other);
            out.push(PairChange {
                a: key,
                b: other,
                visible: true,
            });
        }
        out[start..].sort_unstable_by_key(|change| change.b);
    }

    /// Removes `key` and appends its visible pairs to `out` as hidden, sorted by `b`.
    pub fn remove(&mut self, key: K, out: &mut Vec<PairChange<K>>) {
        let Some(cell) = self.at.remove(&key) else {
            return;
        };
        self.leave_cell(key, cell);
        let mut others: Vec<K> = self
            .visible
            .remove(&key)
            .map(|set| set.into_iter().collect())
            .unwrap_or_default();
        others.sort_unstable();
        self.pairs = self.pairs.saturating_sub(others.len());
        for other in others {
            if let Some(set) = self.visible.get_mut(&other) {
                set.remove(&key);
                if set.is_empty() {
                    self.visible.remove(&other);
                }
            }
            out.push(PairChange {
                a: key,
                b: other,
                visible: false,
            });
        }
    }

    fn leave_cell(&mut self, key: K, cell: Cell) {
        if let Some(keys) = self.cells.get_mut(&cell) {
            keys.retain(|&k| k != key);
            if keys.is_empty() {
                self.cells.remove(&cell);
            }
        }
    }

    fn link(&mut self, a: K, b: K) {
        if self.visible.entry(a).or_default().insert(b) {
            self.pairs += 1;
        }
        self.visible.entry(b).or_default().insert(a);
    }

    fn unlink(&mut self, a: K, b: K) {
        if self.is_visible(a, b) {
            self.pairs = self.pairs.saturating_sub(1);
        }
        for (x, y) in [(a, b), (b, a)] {
            if let Some(set) = self.visible.get_mut(&x) {
                set.remove(&y);
                if set.is_empty() {
                    self.visible.remove(&x);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
