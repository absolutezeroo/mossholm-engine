//! [`ColumnMask`]: a set of the columns of a chunk, what the open sky reaches of it and what its
//! blocks stop (ADR 0042).

use crate::spatial::coords::CHUNK_SIZE;

/// Chunk side, in columns.
const SIDE: u16 = CHUNK_SIZE as u16;

/// A set of the 32 × 32 columns `(x, z)` of a chunk: bit `x` of word `z`.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct ColumnMask([u32; CHUNK_SIZE as usize]);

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

#[cfg(test)]
mod tests;
