//! A block's look moved and turned in its cell by the cell's position (`offset`, ADR 0022
//! amendment of 2026-12-23), so that many of one block do not stand in rows. Only the look: what
//! the block collides with and is aimed at stays in its place. Like the random quarter turns of
//! a face, a fixed hash of the position: the same block always stands the same way, on every
//! client, and nothing is stored nor sent.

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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Moved {
    pub by: [i8; 3],
    /// Counter-clockwise seen from above ([`CellTurn::about_y`]), `0..4`.
    pub quarter_turns: u8,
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

    /// `one` turned as the look is, still in its cell: only [`Self::by`] moves it out.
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
