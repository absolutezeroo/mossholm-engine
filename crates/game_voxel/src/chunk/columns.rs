//! Which columns of a chunk differ between two versions of it: what a consumer that depends
//! on whole columns (per-column decoration or meshes split by columns) rebuilds after an edit
//! or a reload, without comparing anything itself. Written for a per-column decoration
//! layer (removed on 2026-12-11 until that decoration becomes blocks); kept as a tested
//! building block.

use super::storage::ChunkStorage;
use crate::spatial::coords::{CHUNK_SIZE, LocalPos};

/// Chunk side, in columns.
const SIDE: u16 = CHUNK_SIZE as u16;

/// A set of the 32 × 32 columns `(x, z)` of a chunk: bit `x` of word `z`.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct ColumnMask([u32; CHUNK_SIZE as usize]);

/// The layers [`ChunkStorage::differing_columns`] compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnLayers {
    /// Every layer of the column.
    All,
    /// The bottom layer only (what lies right over the chunk below).
    Bottom,
}

impl ColumnMask {
    /// Every column.
    pub const FULL: Self = Self([u32::MAX; CHUNK_SIZE as usize]);
    /// No column.
    pub const EMPTY: Self = Self([0; CHUNK_SIZE as usize]);

    /// The set whose row `z` is `rows[z]` (bit `x`): a wire or disk form.
    #[must_use]
    pub const fn from_rows(rows: [u32; CHUNK_SIZE as usize]) -> Self {
        Self(rows)
    }

    /// Its rows, bit `x` of row `z`.
    #[must_use]
    pub const fn rows(&self) -> [u32; CHUNK_SIZE as usize] {
        self.0
    }

    /// Removes column `(x, z)`; out of the chunk, nothing.
    pub fn remove(&mut self, x: u16, z: u16) {
        if let (true, Some(row)) = (x < SIDE, self.0.get_mut(usize::from(z))) {
            *row &= !(1 << x);
        }
    }

    /// Adds column `(x, z)`; out of the chunk, nothing.
    pub fn insert(&mut self, x: u16, z: u16) {
        if let (true, Some(row)) = (x < SIDE, self.0.get_mut(usize::from(z))) {
            *row |= 1 << x;
        }
    }

    /// Whether column `(x, z)` is in the set (never out of the chunk).
    pub fn contains(&self, x: u16, z: u16) -> bool {
        x < SIDE
            && self
                .0
                .get(usize::from(z))
                .is_some_and(|row| row & (1 << x) != 0)
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&row| row == 0)
    }

    /// The columns not in the set.
    #[must_use]
    pub fn complement(self) -> Self {
        Self(self.0.map(|row| !row))
    }

    /// The columns of either set.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let mut rows = self.0;
        for (row, other) in rows.iter_mut().zip(other.0) {
            *row |= other;
        }
        Self(rows)
    }

    /// These columns and the 8 around each, within the chunk: what a value read from a
    /// column and its neighbours may change.
    #[must_use]
    pub fn dilated(self) -> Self {
        let mut rows = [0_u32; CHUNK_SIZE as usize];
        for (z, row) in rows.iter_mut().enumerate() {
            let low = z.saturating_sub(1);
            let high = (z + 1).min(CHUNK_SIZE as usize - 1);
            // The rows z - 1 to z + 1, each widened by one column on both sides.
            *row = self.0[low..=high]
                .iter()
                .fold(0, |acc, &r| acc | r | (r << 1) | (r >> 1));
        }
        Self(rows)
    }

    /// Whether any column of the box `x0..x1` × `z0..z1` is in the set (bounds clipped to the
    /// chunk).
    pub fn any_in(&self, (x0, x1): (u16, u16), (z0, z1): (u16, u16)) -> bool {
        let (x1, z1) = (x1.min(SIDE), z1.min(SIDE));
        if x0 >= x1 {
            return false;
        }
        // `x1 - x0` columns from `x0`: at most 32 bits.
        let width = u32::from(x1 - x0);
        let bits = if width >= 32 {
            u32::MAX
        } else {
            ((1_u32 << width) - 1) << x0
        };
        (z0..z1).any(|z| {
            self.0
                .get(usize::from(z))
                .is_some_and(|row| row & bits != 0)
        })
    }
}

impl core::fmt::Debug for ColumnMask {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let columns: Vec<(u16, u16)> = (0..SIDE)
            .flat_map(|z| (0..SIDE).map(move |x| (x, z)))
            .filter(|&(x, z)| self.contains(x, z))
            .collect();
        write!(f, "ColumnMask{columns:?}")
    }
}

impl ChunkStorage {
    /// The columns where `self` and `other` hold different blocks in `layers`. Equal uniform
    /// chunks cost nothing; otherwise every voxel of the layers is read once on each side.
    pub fn differing_columns(&self, other: &Self, layers: ColumnLayers) -> ColumnMask {
        if let (Self::Uniform(a), Self::Uniform(b)) = (self, other) {
            return if a == b {
                ColumnMask::default()
            } else {
                ColumnMask::FULL
            };
        }
        let heights = match layers {
            ColumnLayers::All => 0..SIDE,
            ColumnLayers::Bottom => 0..1,
        };
        let mut mask = ColumnMask::default();
        // ponytail: reads voxel by voxel (~0.1 ms a chunk in an optimized build, and only for
        // a chunk that was replaced); compare packed words if it ever shows in a profile.
        for y in heights {
            for z in 0..SIDE {
                for x in 0..SIDE {
                    if mask.contains(x, z) {
                        continue;
                    }
                    let Some(pos) = LocalPos::new(x, y, z) else {
                        continue;
                    };
                    if self.get(pos) != other.get(pos) {
                        mask.insert(x, z);
                    }
                }
            }
        }
        mask
    }
}

#[cfg(test)]
mod tests;
