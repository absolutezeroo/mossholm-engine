//! A block's look moved and turned in its cell by the cell's position (`offset`, ADR 0022
//! amendment of 2026-12-23), so that many of one block do not stand in rows. Only the look: what
//! the block collides with and is aimed at stays in its place. Like the random quarter turns of
//! a face, a fixed hash of the position: the same block always stands the same way, on every
//! client, and nothing is stored nor sent.
//!
//! A look also turns by less than a quarter turn (a block that faces eight or sixteen ways),
//! which no box can: the mesh keeps it straight and says how each quad is drawn ([`Away`]).

use super::block_hash;
use crate::chunk::storage::BlockId;
use crate::registry::BlockRegistry;
use crate::shape::{Box16, CellTurn, GRID};
use crate::spatial::coords::BlockPos;

/// Farthest a look moves from its place along an axis, in sixteenths of a block.
pub const MAX_OFFSET: u8 = 8;

/// How far a block's look may stand from its place, and whether it turns. Distances in
/// sixteenths of a block, at most [`MAX_OFFSET`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Offset {
    /// Either way along x, and along z.
    pub sideways: u8,
    pub down: u8,
    pub up: u8,
    /// Between two places it may take, counted from its own; 0 as 1.
    pub step: u8,
    /// Turned about the vertical by a random number of quarter turns.
    pub rotate: bool,
    /// The blocks of one column stand alike, as a stack must; else each its own way.
    pub column: bool,
}

/// Where a look stands: moved `by` sixteenths of a block, once turned about the middle of its
/// cell.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Moved {
    pub by: [i8; 3],
    /// Counter-clockwise seen from above ([`CellTurn::about_y`]), `0..4`.
    pub quarter_turns: u8,
    /// Sixteenths of a turn more, the same way: one of [`FINE_TURNS`]. A look turned so is
    /// never moved.
    pub sixteenths: i8,
}

/// The sixteenths of a turn a look turns by past its nearest quarter turn, none left out.
pub const FINE_TURNS: std::ops::RangeInclusive<i8> = -2..=1;

/// Their cosines and sines (the terrain's vertex shader holds the same).
pub const FINE_TURN_COS_SIN: [[f32; 2]; 4] = [
    [
        std::f32::consts::FRAC_1_SQRT_2,
        -std::f32::consts::FRAC_1_SQRT_2,
    ],
    [0.923_879_5, -0.382_683_43],
    [1.0, 0.0],
    [0.923_879_5, 0.382_683_43],
];

/// How a quad is drawn away from its positions, which stay those of its look in its place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Away {
    /// This far along x, y and z, in sixteenths of a block.
    By([i8; 3]),
    /// Turned about the vertical through the middle of its cell.
    Turned {
        /// The cell's x and z in the chunk.
        column: [u8; 2],
        /// Counter-clockwise seen from above, one of [`FINE_TURNS`].
        sixteenths: i8,
    },
}

impl Away {
    /// Where `corner`, a position in the chunk, is drawn.
    #[must_use]
    pub fn place(self, corner: [f32; 3]) -> [f32; 3] {
        match self {
            Self::By(by) => std::array::from_fn(|axis| corner[axis] + f32::from(by[axis]) / 16.0),
            Self::Turned { column, sixteenths } => {
                let [middle_x, middle_z] = column.map(|c| f32::from(c) + 0.5);
                let (x, z) = (corner[0] - middle_x, corner[2] - middle_z);
                let [cos, sin] =
                    usize::try_from(i32::from(sixteenths) - i32::from(*FINE_TURNS.start()))
                        .ok()
                        .and_then(|index| FINE_TURN_COS_SIN.get(index).copied())
                        .unwrap_or([1.0, 0.0]);
                [
                    middle_x + x * cos + z * sin,
                    corner[1],
                    middle_z + z * cos - x * sin,
                ]
            }
        }
    }
}

impl Offset {
    /// Where the look of the block at `pos` stands.
    #[must_use]
    pub fn at(self, pos: BlockPos) -> Moved {
        let seed = if self.column {
            BlockPos::new(pos.x, 0, pos.z)
        } else {
            pos
        };
        // A byte for each axis, then two bits apart from the top two, which turn the faces of
        // `random_rotation`.
        let bits = block_hash(seed);
        let sideways = |bits| place(bits, self.sideways, self.sideways, self.step);
        Moved {
            by: [
                sideways(bits),
                place(bits >> 8, self.down, self.up, self.step),
                sideways(bits >> 16),
            ],
            quarter_turns: if self.rotate {
                ((bits >> 24) & 3) as u8
            } else {
                0
            },
            sixteenths: 0,
        }
    }

    /// Whether the look of `id` may stand elsewhere than its cell: drawn as boxes, hiding none
    /// of its neighbours' faces (there would be a hole beside it), and no branch, whose parts
    /// meet those of the next cells.
    #[must_use]
    pub fn suits(registry: &BlockRegistry, id: BlockId) -> bool {
        id != BlockId::AIR
            && !registry.selection(id).is_full()
            && registry.occluded_faces(id) == 0
            && registry.branch(id).is_none()
    }
}

/// One of the places from `below` under its own to `above` over it, `step` apart, chosen by the
/// low byte of `bits`.
fn place(bits: u32, below: u8, above: u8, step: u8) -> i8 {
    let step = i32::from(step.max(1));
    let [below, above] = [below, above].map(|far| i32::from(far.min(MAX_OFFSET)) / step);
    // At most 17 places: the product stays under 2^13, and the place within MAX_OFFSET.
    let chosen = ((bits & 0xff) as i32 * (below + above + 1)) >> 8;
    ((chosen - below) * step) as i8
}

impl Moved {
    /// The turn of the look's boxes and faces.
    #[must_use]
    pub fn turn(self) -> CellTurn {
        CellTurn::about_y(self.quarter_turns)
    }

    /// How the quads of a look standing so in the cell `p` of a chunk are drawn, once its boxes
    /// have made its quarter turns; `None` in its place.
    pub(crate) fn away(self, p: [i32; 3]) -> Option<Away> {
        if self.sixteenths != 0 {
            // A cell of the chunk: 0 to 31.
            let column = [p[0], p[2]].map(|c| c as u8);
            return Some(Away::Turned {
                column,
                sixteenths: self.sixteenths,
            });
        }
        (self.by != [0; 3]).then_some(Away::By(self.by))
    }

    /// `one` turned by the look's quarter turns, still in its cell: only [`Self::by`] and
    /// [`Self::sixteenths`] bring it out.
    #[must_use]
    pub fn turned(self, one: Box16) -> Box16 {
        if self.quarter_turns == 0 {
            return one;
        }
        // About the vertical, a box keeps its height: always a box.
        self.turn().apply(one).unwrap_or(one)
    }

    /// Whether the face of `one` on its cell's side (across `axis`, on its `positive` side)
    /// still lies against the neighbour there once moved: not drawn away from it, nor past the
    /// neighbour's edges.
    pub(crate) fn stays_against(self, one: &Box16, axis: usize, positive: bool) -> bool {
        if self.sixteenths != 0 {
            // Its sides leave the cell's; its top and its bottom stay flat, and within the cell
            // however it turns while no corner is farther from the middle than a side is.
            let half = i32::from(GRID / 2);
            let farthest = |a: usize| {
                let [min, max] = [one.min[a], one.max[a]].map(|c| i32::from(c) - half);
                (min * min).max(max * max)
            };
            return axis == 1 && farthest(0) + farthest(2) <= half * half;
        }
        (0..3).all(|a| {
            let by = i32::from(self.by[a]);
            if a == axis {
                if positive { by >= 0 } else { by <= 0 }
            } else {
                by == 0
                    || (i32::from(one.min[a]) + by >= 0
                        && i32::from(one.max[a]) + by <= i32::from(GRID))
            }
        })
    }
}

#[cfg(test)]
mod tests;
