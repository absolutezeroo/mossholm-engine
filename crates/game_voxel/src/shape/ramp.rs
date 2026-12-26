//! A ramp: the one shape that is no box (ADR 0008, amendment of 2026-12-25). It is a box whose top
//! rises evenly from one side of its cell to the other, kept beside that box: a reader that knows
//! only boxes sees the box, never less than the ramp.

use super::{Box16, FaceSupport, Footprint, GRID, Shape, ShapeError, face_axis};
use crate::SUB_BLOCK_UNITS;
use crate::spatial::raycast::Face;

/// The sides a ramp may rise to, in the order of their numbers in [`Shape::ramp_code`].
const SIDES: [Face; 4] = [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ];

/// How the top of a cell rises.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Ramp {
    toward: Face,
    from: u8,
    to: u8,
}

impl Ramp {
    /// The side it is the highest at: never the top nor the bottom.
    #[must_use]
    pub const fn toward(self) -> Face {
        self.toward
    }

    /// Its heights at its low and high ends, in sixteenths of a block: the first below the second.
    #[must_use]
    pub const fn heights(self) -> (u8, u8) {
        (self.from, self.to)
    }

    /// The height of its low end over the bottom of its cell, in simulation units.
    #[must_use]
    pub const fn low_units(self) -> i32 {
        self.from as i32 * (SUB_BLOCK_UNITS / GRID as i32)
    }

    /// The box it is cut from.
    #[must_use]
    pub const fn hull(self) -> Box16 {
        Box16 {
            min: [0; 3],
            max: [GRID, self.to, GRID],
        }
    }

    /// Its height `along` its rise, counted from its low side: in the unit of `along`, of which
    /// there are `side` in a block, rounded down.
    #[must_use]
    pub fn height_at(self, along: i32, side: i32) -> i32 {
        let sixteenths = i32::from(self.from) * side + i32::from(self.to - self.from) * along;
        sixteenths.div_euclid(i32::from(GRID))
    }

    /// Its number, from 1 up.
    fn code(self) -> u8 {
        let side = SIDES.iter().position(|&side| side == self.toward);
        // At most 3, and 15 for a low end under a high one.
        1 + side.unwrap_or(0) as u8 + 4 * self.from
    }
}

impl Shape {
    /// The ramp from `from` to `to` sixteenths of a block, the highest at its side `toward`.
    pub fn rising(toward: Face, from: u8, to: u8) -> Result<Self, ShapeError> {
        let ramp = Ramp { toward, from, to };
        if from >= to || to > GRID || !SIDES.contains(&toward) {
            return Err(ShapeError::BadRamp { from, to });
        }
        Ok(Self {
            boxes: vec![ramp.hull()],
            ramp: Some(ramp),
        })
    }

    /// The ramp its only box is cut to, if it is one.
    #[inline]
    #[must_use]
    pub const fn ramp(&self) -> Option<Ramp> {
        self.ramp
    }

    /// What tells its ramp from its box, on one byte: 0 without one.
    #[must_use]
    pub fn ramp_code(&self) -> u8 {
        self.ramp.map_or(0, Ramp::code)
    }

    /// This shape of boxes cut as `code` says ([`Self::ramp_code`]).
    pub fn cut(self, code: u8) -> Result<Self, ShapeError> {
        let Some(number) = code.checked_sub(1) else {
            return Ok(self);
        };
        let to = self.boxes.first().map_or(0, |one| one.max[1]);
        let from = number / 4;
        let toward = SIDES.get(usize::from(number % 4)).copied();
        let ramp = Self::rising(toward.unwrap_or(Face::PosY), from, to)?;
        if ramp.boxes == self.boxes {
            Ok(ramp)
        } else {
            Err(ShapeError::BadRamp { from, to })
        }
    }
}

impl Ramp {
    /// What a side of the cell offers ([`Shape::face_support`]): the bottom whole, nothing on top,
    /// and beside, the squares wholly under the incline.
    pub(super) fn face_support(self, face: Face) -> FaceSupport {
        let (axis, positive) = face_axis(face);
        if axis == 1 {
            return if positive {
                FaceSupport::None
            } else {
                FaceSupport::Full
            };
        }
        let (rise_axis, rises) = face_axis(self.toward);
        // The height at the low side of each of the face's 16 columns.
        let height = |column: u8| {
            if axis == rise_axis {
                if positive == rises {
                    self.to
                } else {
                    self.from
                }
            } else {
                let along = if rises { column } else { GRID - 1 - column };
                // Between its two heights.
                self.height_at(i32::from(along), i32::from(GRID)) as u8
            }
        };
        let mut rows = [0_u16; 16];
        for column in 0..GRID {
            for row in rows.iter_mut().take(usize::from(height(column))) {
                *row |= 1 << column;
            }
        }
        FaceSupport::of_footprint(Footprint(rows))
    }
}
