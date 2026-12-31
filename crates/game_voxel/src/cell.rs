//! Cells of two parts (ADR 0036 and its amendment of 2026-12-18): a cell holds one
//! block, or two halves of different materials on opposite sides of it (one material's half
//! below, another's above), each breakable on its own. The second part lives in a second
//! layer of the chunk, absent where no cell is mixed. Which pairs exist, and what a mixed cell is to its
//! readers, the registry says ([`BlockRegistry::normalize_cell`](crate::BlockRegistry::normalize_cell)).

use crate::BlockId;

/// What a cell holds: its first part, and a second one (air when there is none).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Cell {
    pub first: BlockId,
    pub second: BlockId,
}

impl Cell {
    /// A cell of one block.
    #[must_use]
    pub const fn single(block: BlockId) -> Self {
        Self {
            first: block,
            second: BlockId::AIR,
        }
    }

    /// Whether it holds two parts.
    #[must_use]
    pub fn is_mixed(self) -> bool {
        self.second != BlockId::AIR
    }

    /// Its parts, the second only when there is one.
    pub fn parts(self) -> impl Iterator<Item = BlockId> {
        std::iter::once(self.first).chain(self.is_mixed().then_some(self.second))
    }
}
