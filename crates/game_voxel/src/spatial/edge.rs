//! How far a land goes: as far as the world, or less, for a realm that says so (ADR 0109).

use std::num::NonZeroU16;

use super::coords::{BlockPos, CHUNK_SIZE, ChunkPos, WORLD_HALF_EXTENT};

/// Where a land ends, sideways: a whole number of chunks each way from its origin. What is beyond is made of nothing, and a
/// body stops there as at the edge of the world.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LandEdge(Option<NonZeroU16>);

impl LandEdge {
    /// As far as the world goes.
    pub const WORLD: Self = Self(None);
    /// The most chunks one may say: further is the world's.
    pub const MOST: u16 = (WORLD_HALF_EXTENT / CHUNK_SIZE) as u16 - 1;

    /// At `chunks` each way; `None` for none, or past [`Self::MOST`].
    #[must_use]
    pub const fn at(chunks: u16) -> Option<Self> {
        match NonZeroU16::new(chunks) {
            Some(chunks) if chunks.get() <= Self::MOST => Some(Self(Some(chunks))),
            _ => None,
        }
    }

    /// How many chunks each way; `None` as far as the world goes.
    #[must_use]
    pub const fn chunks(self) -> Option<u16> {
        match self.0 {
            Some(chunks) => Some(chunks.get()),
            None => None,
        }
    }

    /// Whether the chunk column `(x, z)` is of the land.
    #[must_use]
    pub const fn holds_chunks(self, x: i32, z: i32) -> bool {
        let Some(chunks) = self.0 else {
            return true;
        };
        let most = chunks.get() as i32;
        -most <= x && x < most && -most <= z && z < most
    }

    /// Whether `cell` is of the land, and so of the world.
    #[must_use]
    pub const fn holds(self, cell: BlockPos) -> bool {
        if !cell.is_in_world() {
            return false;
        }
        let ChunkPos { x, z, .. } = cell.chunk();
        self.holds_chunks(x, z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_land_ends_as_far_on_each_side() {
        let edge = LandEdge::at(2).unwrap();
        for (x, held) in [
            (-65, false),
            (-64, true),
            (0, true),
            (63, true),
            (64, false),
        ] {
            assert_eq!(edge.holds(BlockPos::new(x, 0, 0)), held, "x {x}");
            assert_eq!(edge.holds(BlockPos::new(0, 0, x)), held, "z {x}");
            assert!(LandEdge::WORLD.holds(BlockPos::new(x, 0, x)));
        }
        // Up and down it is the world's.
        assert!(!edge.holds(BlockPos::new(0, crate::WORLD_MAX_Y, 0)));
        assert_eq!((edge.chunks(), LandEdge::WORLD.chunks()), (Some(2), None));
    }

    #[test]
    fn an_edge_past_that_of_the_world_is_none() {
        assert_eq!(LandEdge::at(0), None);
        assert!(LandEdge::at(LandEdge::MOST).is_some());
        assert_eq!(LandEdge::at(LandEdge::MOST + 1), None);
    }
}
