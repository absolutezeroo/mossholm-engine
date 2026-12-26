//! How a flowing fluid's surface leans and where it runs (ADR 0047): the height of a
//! cell's surface at its four corners, and the direction it is drawn flowing.
//!
//! A corner's height is a mean over the four cells around it, so cells that share a corner agree
//! on it and the surface has no crack, across chunks too (a mesh samples one cell past its
//! chunk). Minecraft's rule: a cell nearly full weighs ten times, an open cell without the fluid
//! counts as empty, a closed one does not count, and a cell under the same fluid lifts the
//! corner to the top. Ours alone: so does the fluid of a source under a ceiling, where no open
//! surface meets it, or the ceilings of a sea would all have a film of air under them.

use super::fluid_type;
use crate::chunk::storage::BlockId;
use crate::mesher::{PaddedChunk, add, hidden_faces};
use crate::registry::{BlockRegistry, BlockType};
use crate::shape::GRID;
use crate::spatial::raycast::Face;

/// From this height (sixteenths) a cell weighs [`FULL_WEIGHT`]: four fifths of a block.
const NEARLY_FULL: u8 = 13;
const FULL_WEIGHT: u32 = 10;
/// The lowest a corner goes, so that a surface never lies in the plane of the floor under it.
const LOWEST: u8 = 1;

/// Directions a flow is drawn in, a sixteenth of a turn apart ([`FaceFlags::with_flow`]).
///
/// [`FaceFlags::with_flow`]: crate::appearance::FaceFlags::with_flow
const DIRECTIONS: f32 = 16.0;

/// How high a fluid stands in a cell, in sixteenths.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Height {
    at: u8,
    /// The block over it hides whatever touches it from below: its surface is no open one.
    covered: bool,
}

impl Height {
    /// An open cell without the fluid.
    const EMPTY: Self = Self::open(0);

    const fn open(at: u8) -> Self {
        Self { at, covered: false }
    }
}

/// One fluid type seen in a chunk's sample.
#[derive(Clone, Copy)]
pub(in crate::mesher) struct Body<'a> {
    pub padded: &'a PaddedChunk,
    pub registry: &'a BlockRegistry,
    pub kind: BlockType,
}

impl Body<'_> {
    fn holds(&self, p: [i32; 3]) -> bool {
        self.fluid(p).is_some()
    }

    /// The state of this fluid at `p`, if it is there.
    fn fluid(&self, p: [i32; 3]) -> Option<BlockId> {
        let fluid = self.padded.fluid(p);
        (fluid_type(self.registry, fluid) == Some(self.kind)).then_some(fluid)
    }

    /// Whether nothing at `p` stops a body, nor so a fluid.
    fn is_open(&self, p: [i32; 3]) -> bool {
        self.padded
            .cell(p)
            .parts()
            .all(|part| self.registry.collision(part).is_empty())
    }

    /// How high the fluid stands at `p` by its level alone, in sixteenths.
    pub fn level(&self, p: [i32; 3]) -> Option<u8> {
        Some(self.registry.fluid(self.fluid(p)?)?.surface())
    }

    /// How high it stands at `p` for the corners around: [`GRID`] under the same fluid, 0 in an
    /// open cell without it, `None` in a closed one.
    fn height(&self, p: [i32; 3]) -> Option<Height> {
        match self.level(p) {
            Some(_) if self.holds(add(p, [0, 1, 0])) => Some(Height::open(GRID)),
            Some(at) => Some(Height {
                at,
                covered: self.is_covered(p),
            }),
            None => self.is_open(p).then_some(Height::EMPTY),
        }
    }

    /// Whether the block over `p` hides whatever touches it from below.
    pub fn is_covered(&self, p: [i32; 3]) -> bool {
        let over = hidden_faces(self.registry, self.padded, add(p, [0, 1, 0]));
        over & (1 << Face::NegY as u8) != 0
    }

    /// Whether the fluid at `p` stands in the middle of a still surface: the same state all
    /// around it and nothing above, block or fluid. Its corners are then its own height and it does not flow,
    /// which most of a sea learns here, without its eight neighbours' heights.
    pub fn is_still(&self, p: [i32; 3]) -> bool {
        let own = [self.padded.fluid(p); 3];
        (-1..=1).all(|dz| {
            let over = add(p, [0, 1, dz]);
            self.padded.fluids_across(add(p, [0, 0, dz])) == own
                && self.padded.fluids_across(over) == [BlockId::AIR; 3]
                && self.padded.blocks_across(over) == [BlockId::AIR; 3]
        })
    }

    /// The surface's height at the corners of cell `p`, in sixteenths: `[x][z]`, 0 the lower
    /// side of each axis. `p` holds the fluid.
    pub fn corners(&self, p: [i32; 3]) -> [[u8; 2]; 2] {
        let around: [[Option<Height>; 3]; 3] = std::array::from_fn(|x| {
            std::array::from_fn(|z| self.height(add(p, [x as i32 - 1, 0, z as i32 - 1])))
        });
        let own = around[1][1].unwrap_or(Height::open(GRID));
        if own.at == GRID {
            return [[GRID; 2]; 2];
        }
        std::array::from_fn(|x| {
            std::array::from_fn(|z| {
                let (x, z) = (2 * x, 2 * z);
                corner(own, around[x][1], around[1][z], around[x][z])
            })
        })
    }

    /// Where the surface at `p` is drawn flowing (a [`FaceFlags::with_flow`] direction), `None`
    /// when it is still: towards the lower levels beside it, a fall over an open edge counting
    /// a whole block more. The direction the simulation pushes a body in.
    ///
    /// [`FaceFlags::with_flow`]: crate::appearance::FaceFlags::with_flow
    pub fn flow(&self, p: [i32; 3]) -> Option<u8> {
        let own = i32::from(self.level(p)?);
        let (mut x, mut z) = (0, 0);
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let beside = add(p, [dx, 0, dz]);
            let drop = match self.level(beside) {
                Some(level) => own - i32::from(level),
                None => match self.level(add(beside, [0, -1, 0])) {
                    Some(level) if self.is_open(beside) => own + i32::from(GRID) - i32::from(level),
                    _ => 0,
                },
            };
            x += dx * drop;
            z += dz * drop;
        }
        (x != 0 || z != 0).then(|| direction(x, z))
    }
}

/// A corner shared by a cell standing at `own`, those beside it and the one across.
fn corner(
    own: Height,
    beside_x: Option<Height>,
    beside_z: Option<Height>,
    across: Option<Height>,
) -> u8 {
    let reaches = |height: Option<Height>| height.is_some_and(|height| height.at > 0);
    // Across the corner only what a cell beside it joins.
    let across = across.filter(|_| reaches(beside_x) || reaches(beside_z));
    let (mut sum, mut weight) = (0, 0);
    // No surface meets here: the fluid fills all there is, up to its ceiling.
    let mut fills = true;
    for Height { at, covered } in [Some(own), beside_x, beside_z, across]
        .into_iter()
        .flatten()
    {
        if at == GRID {
            return GRID;
        }
        let share = if at >= NEARLY_FULL { FULL_WEIGHT } else { 1 };
        fills &= covered && at >= NEARLY_FULL;
        sum += share * u32::from(at);
        weight += share;
    }
    if fills {
        return GRID;
    }
    // To the nearest sixteenth; `own` always weighs.
    let mean = (2 * sum + weight) / (2 * weight).max(1);
    u8::try_from(mean).unwrap_or(GRID).clamp(LOWEST, GRID)
}

/// The nearest of the sixteen directions to `(x, z)`: 0 along +Z, then a sixteenth of a turn
/// each towards -X, as a texture's quarter turns go on a top face.
#[expect(
    clippy::disallowed_methods,
    reason = "which way a drawn texture flows: no simulation reads it"
)]
fn direction(x: i32, z: i32) -> u8 {
    let turn = (-x as f32).atan2(z as f32) / std::f32::consts::TAU;
    (turn * DIRECTIONS).round().rem_euclid(DIRECTIONS) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_is_the_nearest_sixteenth_of_a_turn() {
        for (x, z, expected) in [
            (0, 1, 0),
            (-1, 1, 2),
            (-3, 0, 4),
            (0, -1, 8),
            (2, 0, 12),
            (1, 100, 0),
            (1, 1, 14),
        ] {
            assert_eq!(direction(x, z), expected, "({x}, {z})");
        }
    }

    /// [`super::corner`] of cells none of which is covered.
    fn corner(own: u8, beside_x: Option<u8>, beside_z: Option<u8>, across: Option<u8>) -> u8 {
        let [x, z, across] = [beside_x, beside_z, across].map(|at| at.map(Height::open));
        super::corner(Height::open(own), x, z, across)
    }

    #[test]
    fn a_corner_is_a_mean_that_favours_the_nearly_full() {
        // Level all around, or closed: the cell's own height.
        assert_eq!(corner(14, Some(14), Some(14), Some(14)), 14);
        assert_eq!(corner(14, None, None, None), 14);
        // An open cell pulls it down, a little for a source, a lot for a low level.
        assert_eq!(corner(14, Some(0), Some(0), Some(14)), 12);
        assert_eq!(corner(7, Some(0), Some(0), None), 2);
        // Never on the floor, up to the top beside a fall.
        assert_eq!(corner(2, Some(0), Some(0), None), 1);
        assert_eq!(corner(2, Some(GRID), None, None), GRID);
        // Across the corner alone, a fall is another surface.
        assert_eq!(corner(14, None, None, Some(GRID)), 14);
    }

    #[test]
    fn a_corner_under_ceilings_alone_is_at_the_top() {
        let under = |at| Height { at, covered: true };
        let open = Height::open;
        let full = under(14);
        assert_eq!(super::corner(full, None, None, None), GRID);
        assert_eq!(
            super::corner(full, Some(full), Some(full), Some(full)),
            GRID
        );
        // An open surface, or a hole, meets it there.
        assert_eq!(super::corner(full, Some(open(14)), None, None), 14);
        assert_eq!(super::corner(full, Some(Height::EMPTY), None, None), 13);
        // A flow is as low as it is anywhere.
        assert_eq!(super::corner(under(7), None, None, None), 7);
        assert_eq!(super::corner(full, Some(under(12)), None, None), 14);
    }
}
