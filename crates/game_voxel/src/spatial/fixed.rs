//! Fixed-point sub-block positions and integer boxes, for the deterministic simulation.
//!
//! One block is `1 << SUB_BLOCK_SHIFT` = 4096 units. Conversions to blocks live only in
//! [`SubBlockPos::block`], [`SubBlockPos::from_block`] and [`Aabb::cells`]: never divide a
//! sub-block coordinate by 4096 elsewhere. `>> 12` rounds towards negative infinity, like the
//! `>> 5` of [`BlockPos::split`], so it is correct for negative coordinates.
//!
//! An `i32` covers ±2^19 blocks, 16 times the world bounds ([`crate::WORLD_HALF_EXTENT`]).

use serde::{Deserialize, Serialize};

use crate::BlockPos;

/// Number of fractional bits of a sub-block coordinate.
pub const SUB_BLOCK_SHIFT: u32 = 12;
/// Number of sub-block units in one block (4096).
pub const SUB_BLOCK_UNITS: i32 = 1 << SUB_BLOCK_SHIFT;

/// Position in 1/4096 of a block. Also used as a displacement in the same unit.
///
/// `Ord` is lexicographic on `(x, y, z)`; it only exists to give collections a deterministic order.
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default, Serialize, Deserialize,
)]
pub struct SubBlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl SubBlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// Block containing this position (floor, also for negative coordinates).
    pub const fn block(self) -> BlockPos {
        BlockPos::new(
            self.x >> SUB_BLOCK_SHIFT,
            self.y >> SUB_BLOCK_SHIFT,
            self.z >> SUB_BLOCK_SHIFT,
        )
    }

    /// Minimum corner of `block`. Exact for coordinates within ±2^19 (the whole world).
    pub const fn from_block(block: BlockPos) -> Self {
        Self::new(
            block.x << SUB_BLOCK_SHIFT,
            block.y << SUB_BLOCK_SHIFT,
            block.z << SUB_BLOCK_SHIFT,
        )
    }
}

/// Axis-aligned box in sub-block units, `min` inclusive and `max` exclusive on every axis.
///
/// Positions must stay far from the `i32` limits (the world bounds guarantee it).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Aabb {
    pub min: SubBlockPos,
    pub max: SubBlockPos,
}

impl Aabb {
    /// Box standing on `feet`: centered horizontally, `half_width` on X and Z, `height` on Y.
    pub const fn from_feet(feet: SubBlockPos, half_width: i32, height: i32) -> Self {
        Self {
            min: SubBlockPos::new(feet.x - half_width, feet.y, feet.z - half_width),
            max: SubBlockPos::new(feet.x + half_width, feet.y + height, feet.z + half_width),
        }
    }

    /// The unit cube of `block`.
    pub const fn block(block: BlockPos) -> Self {
        let min = SubBlockPos::from_block(block);
        Self {
            min,
            max: SubBlockPos::new(
                min.x + SUB_BLOCK_UNITS,
                min.y + SUB_BLOCK_UNITS,
                min.z + SUB_BLOCK_UNITS,
            ),
        }
    }

    /// This box moved by `delta`.
    pub const fn translated(self, delta: SubBlockPos) -> Self {
        Self {
            min: SubBlockPos::new(
                self.min.x + delta.x,
                self.min.y + delta.y,
                self.min.z + delta.z,
            ),
            max: SubBlockPos::new(
                self.max.x + delta.x,
                self.max.y + delta.y,
                self.max.z + delta.z,
            ),
        }
    }

    /// Strict overlap: boxes that only share a face do not overlap.
    pub const fn overlaps(self, other: Self) -> bool {
        self.min.x < other.max.x
            && other.min.x < self.max.x
            && self.min.y < other.max.y
            && other.min.y < self.max.y
            && self.min.z < other.max.z
            && other.min.z < self.max.z
    }

    /// Blocks this box strictly overlaps, in a fixed order (Y, then Z, then X).
    ///
    /// The last cell on an axis is `(max - 1) >> 12`, not `max >> 12`: a box whose top lies
    /// exactly on `y = 64` does not reach the row above. Empty if the box is empty on an axis.
    pub fn cells(self) -> impl Iterator<Item = BlockPos> {
        let (lo, hi) = (
            self.min.block(),
            SubBlockPos::new(self.max.x - 1, self.max.y - 1, self.max.z - 1).block(),
        );
        (lo.y..=hi.y).flat_map(move |y| {
            (lo.z..=hi.z).flat_map(move |z| (lo.x..=hi.x).map(move |x| BlockPos::new(x, y, z)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const U: i32 = SUB_BLOCK_UNITS;

    #[test]
    fn block_floors_negative_and_border_values() {
        // (sub-block, block) on one axis.
        let cases = [(-U - 1, -2), (-U, -1), (-1, -1), (0, 0), (U - 1, 0), (U, 1)];
        for (sub, block) in cases {
            assert_eq!(
                SubBlockPos::new(sub, sub, sub).block(),
                BlockPos::new(block, block, block),
                "sub {sub}"
            );
        }
    }

    #[test]
    fn player_box_on_floor_covers_two_rows_not_three() {
        // 0.6 x 1.8 x 0.6 player standing exactly on y = 64, centered in block (0, 64, 0).
        let feet = SubBlockPos::new(U / 2, 64 * U, U / 2);
        let player = Aabb::from_feet(feet, 1229, 7373);
        let cells: Vec<BlockPos> = player.cells().collect();
        assert_eq!(cells, [BlockPos::new(0, 64, 0), BlockPos::new(0, 65, 0)]);
    }

    #[test]
    fn cells_stop_at_exact_block_boundary() {
        // Box covering exactly block (-1, -1, -1): max lies on 0, so block 0 is excluded.
        let cube = Aabb::block(BlockPos::new(-1, -1, -1));
        assert_eq!(
            cube.cells().collect::<Vec<_>>(),
            [BlockPos::new(-1, -1, -1)]
        );

        // One unit more on X reaches the next block.
        let wider = Aabb {
            max: SubBlockPos::new(1, 0, 0),
            ..cube
        };
        assert_eq!(
            wider.cells().collect::<Vec<_>>(),
            [BlockPos::new(-1, -1, -1), BlockPos::new(0, -1, -1)]
        );
    }

    #[test]
    fn cells_order_is_y_then_z_then_x() {
        let b = Aabb {
            min: SubBlockPos::new(0, 0, 0),
            max: SubBlockPos::new(2 * U, 2 * U, 2 * U),
        };
        let cells: Vec<_> = b.cells().map(|p| (p.x, p.y, p.z)).collect();
        assert_eq!(
            cells,
            [
                (0, 0, 0),
                (1, 0, 0),
                (0, 0, 1),
                (1, 0, 1),
                (0, 1, 0),
                (1, 1, 0),
                (0, 1, 1),
                (1, 1, 1)
            ]
        );
    }

    #[test]
    fn empty_box_has_no_cells() {
        let p = SubBlockPos::new(U, U, U);
        assert_eq!(Aabb { min: p, max: p }.cells().count(), 0);
    }

    #[test]
    fn touching_boxes_do_not_overlap() {
        let a = Aabb::block(BlockPos::new(0, 0, 0));
        assert!(!a.overlaps(Aabb::block(BlockPos::new(1, 0, 0))));
        assert!(!a.overlaps(Aabb::block(BlockPos::new(0, -1, 0))));
        assert!(!a.overlaps(Aabb::block(BlockPos::new(0, 0, 1))));
        assert!(a.overlaps(a));
        assert!(a.overlaps(a.translated(SubBlockPos::new(U - 1, 0, 0))));
        assert!(!a.overlaps(a.translated(SubBlockPos::new(U, 0, 0))));
        assert!(a.overlaps(a.translated(SubBlockPos::new(1 - U, 1 - U, 1 - U))));
    }

    #[test]
    fn from_feet_and_translated() {
        let b = Aabb::from_feet(SubBlockPos::new(10, 20, 30), 5, 100);
        assert_eq!(b.min, SubBlockPos::new(5, 20, 25));
        assert_eq!(b.max, SubBlockPos::new(15, 120, 35));
        let moved = b.translated(SubBlockPos::new(-10, 1, 0));
        assert_eq!(moved.min, SubBlockPos::new(-5, 21, 25));
        assert_eq!(moved.max, SubBlockPos::new(5, 121, 35));
    }

    /// World-sized coordinates (±2^19 blocks fit, keep a margin for box extents).
    fn coord() -> impl Strategy<Value = i32> {
        -(1 << 30)..(1 << 30)
    }

    proptest! {
        #[test]
        fn block_is_exact_floor(x in any::<i32>(), y in any::<i32>(), z in any::<i32>()) {
            let b = SubBlockPos::new(x, y, z).block();
            prop_assert_eq!(b.x, x.div_euclid(U));
            prop_assert_eq!(b.y, y.div_euclid(U));
            prop_assert_eq!(b.z, z.div_euclid(U));
            // `floor` in f64 agrees (exact: every i32 is representable).
            prop_assert_eq!(f64::from(b.x), (f64::from(x) / f64::from(U)).floor());
        }

        #[test]
        fn from_block_round_trips(x in -(1 << 19)..(1 << 19), y in -(1 << 19)..(1 << 19), z in -(1 << 19)..(1 << 19)) {
            let block = BlockPos::new(x, y, z);
            prop_assert_eq!(SubBlockPos::from_block(block).block(), block);
        }

        #[test]
        fn block_is_consistent_with_split(x in any::<i32>(), y in any::<i32>(), z in any::<i32>()) {
            // Sub-block -> block -> chunk equals a single shift by 12 + 5.
            let (chunk, local) = SubBlockPos::new(x, y, z).block().split();
            prop_assert_eq!(chunk.x, x >> 17);
            prop_assert_eq!(chunk.y, y >> 17);
            prop_assert_eq!(i32::from(local.z()), (z >> SUB_BLOCK_SHIFT) & 31);
        }

        /// `cells` yields exactly the blocks whose cube strictly overlaps the box.
        #[test]
        fn cells_match_strict_overlap(
            min in (coord(), coord(), coord()),
            size in (0..3 * U, 0..3 * U, 0..3 * U),
        ) {
            let b = Aabb {
                min: SubBlockPos::new(min.0, min.1, min.2),
                max: SubBlockPos::new(min.0 + size.0, min.1 + size.1, min.2 + size.2),
            };
            let cells: Vec<BlockPos> = b.cells().collect();
            for &c in &cells {
                prop_assert!(Aabb::block(c).overlaps(b), "{:?} does not overlap {:?}", c, b);
            }
            // Neighbourhood of the box: anything overlapping must have been yielded.
            let lo = b.min.block();
            for y in lo.y - 1..=lo.y + 4 {
                for z in lo.z - 1..=lo.z + 4 {
                    for x in lo.x - 1..=lo.x + 4 {
                        let c = BlockPos::new(x, y, z);
                        prop_assert_eq!(Aabb::block(c).overlaps(b), cells.contains(&c), "{:?}", c);
                    }
                }
            }
        }
    }
}
