//! The six faces of a block.

use serde::{Deserialize, Serialize};

use super::coords::BlockPos;

/// One of the six faces of a block, named after its outward normal.
///
/// Serialized by variant index: the variant order is part of the wire format.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Face {
    NegX,
    PosX,
    NegY,
    PosY,
    NegZ,
    PosZ,
}

impl Face {
    /// The six faces, in variant order.
    pub const ALL: [Self; 6] = [
        Self::NegX,
        Self::PosX,
        Self::NegY,
        Self::PosY,
        Self::NegZ,
        Self::PosZ,
    ];

    /// The face on the other side of the cell (the neighbour's face this one touches).
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::NegX => Self::PosX,
            Self::PosX => Self::NegX,
            Self::NegY => Self::PosY,
            Self::PosY => Self::NegY,
            Self::NegZ => Self::PosZ,
            Self::PosZ => Self::NegZ,
        }
    }

    /// Outward unit normal, in blocks.
    pub const fn offset(self) -> [i32; 3] {
        match self {
            Self::NegX => [-1, 0, 0],
            Self::PosX => [1, 0, 0],
            Self::NegY => [0, -1, 0],
            Self::PosY => [0, 1, 0],
            Self::NegZ => [0, 0, -1],
            Self::PosZ => [0, 0, 1],
        }
    }

    /// The block across this face of `block` (where a block placed against it goes).
    ///
    /// Wraps at the `i32` limits instead of panicking: check [`BlockPos::is_in_world`] on the
    /// result when `block` is untrusted.
    pub const fn neighbor(self, block: BlockPos) -> BlockPos {
        let [dx, dy, dz] = self.offset();
        BlockPos::new(
            block.x.wrapping_add(dx),
            block.y.wrapping_add(dy),
            block.z.wrapping_add(dz),
        )
    }
}
