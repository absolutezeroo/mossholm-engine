//! A ramp under a moving box (ADR 0008, amendment of 2026-12-25): a height function along one
//! horizontal axis, never a plane with a normal.
//!
//! The box stands at the ramp's height under its **highest contact corner**, the one that is the
//! farthest up. Two formulas say everything, `t` being how far along the rise that corner is:
//!
//! ```text
//! height at t      = low + ceil(t * rise / SUB_BLOCK_UNITS)
//! farthest t at y  = floor((y - low) * SUB_BLOCK_UNITS / rise)
//! ```
//!
//! They agree exactly (`height(t) <= y` is `t <= farthest(y)`), so a box resting on the ramp is
//! never found inside it. Both are asked within one cell: every product stays under 2^25.

use game_voxel::{Aabb, Face, SUB_BLOCK_UNITS, SubBlockPos, shape::Ramp};

use super::{Axis, clamp_axis, span};

/// A ramp in its cell, in simulation units.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Incline {
    /// The box it is cut from: the cell, up to its high end.
    hull: Aabb,
    /// The horizontal axis it rises along, and whether that is towards its positive side.
    axis: Axis,
    positive: bool,
    /// The height of its low end.
    low: i32,
}

impl Incline {
    /// `ramp`, cut from `hull` (the box of its shape, in its cell).
    pub(super) fn new(ramp: Ramp, hull: Aabb) -> Self {
        let (axis, positive) = match ramp.toward() {
            Face::NegX => (Axis::X, false),
            Face::PosX => (Axis::X, true),
            Face::NegZ => (Axis::Z, false),
            Face::PosZ | Face::NegY | Face::PosY => (Axis::Z, true),
        };
        let low = hull.min.y + ramp.low_units();
        Self {
            hull,
            axis,
            positive,
            low,
        }
    }

    /// How much higher its high end is: above zero, a block at most.
    fn rise(&self) -> i32 {
        self.hull.max.y - self.low
    }

    fn across(&self) -> Axis {
        if self.axis == Axis::X {
            Axis::Z
        } else {
            Axis::X
        }
    }

    /// It as a box for one that spans `min..max` along its rise: as high as it is under it. `None`
    /// when that one is not over it.
    fn column(&self, (min, max): (i32, i32)) -> Option<Aabb> {
        let (start, end) = span(self.hull, self.axis);
        if min >= end || start >= max {
            return None;
        }
        let along = if self.positive {
            max - start
        } else {
            end - min
        };
        let risen = along.min(SUB_BLOCK_UNITS) * self.rise();
        let mut solid = self.hull;
        // Rounded up: `risen` is above zero.
        solid.max.y = self.low + (risen + SUB_BLOCK_UNITS - 1) / SUB_BLOCK_UNITS;
        Some(solid)
    }

    /// How far the move `sideways` goes up it, 0 for one across it or down.
    pub(super) fn uphill(&self, sideways: SubBlockPos) -> i32 {
        let along = if self.axis == Axis::X {
            sideways.x
        } else {
            sideways.z
        };
        if self.positive { along } else { -along }.max(0)
    }

    /// Its height under the highest place of a move that sweeps `region`, if the move passes over
    /// it.
    pub(super) fn crest(&self, region: Aabb) -> Option<i32> {
        overlap(region, self.hull, self.across())
            .then(|| self.column(span(region, self.axis)))?
            .map(|solid| solid.max.y)
    }

    /// Whether `body` is inside it, strictly.
    pub(super) fn holds(&self, body: Aabb) -> bool {
        self.column(span(body, self.axis))
            .is_some_and(|solid| solid.overlaps(body))
    }

    /// `d`, a move of `moving` along `axis`, shortened so that it does not enter the ramp. As with
    /// a box, one it is already inside does not hold it.
    pub(super) fn clamp(&self, moving: Aabb, axis: Axis, d: i32) -> i32 {
        if axis != self.axis {
            let solid = self.column(span(moving, self.axis));
            return solid.map_or(d, |solid| clamp_axis(&[solid], moving, axis, d));
        }
        if d == 0 || (d > 0) != self.positive {
            // Down it: only its high end is ever in the way.
            return clamp_axis(&[self.hull], moving, axis, d);
        }
        if !overlap(moving, self.hull, Axis::Y) || !overlap(moving, self.hull, self.across()) {
            return d;
        }
        // The feet are under its high end: less than its rise over its low one.
        let above = (moving.min.y - self.low).max(0);
        let along = above * SUB_BLOCK_UNITS / self.rise();
        let ((min, max), (start, end)) = (span(moving, axis), span(self.hull, axis));
        let free = if self.positive {
            start + along - max
        } else {
            min - (end - along)
        };
        if free < 0 {
            d
        } else if self.positive {
            d.min(free)
        } else {
            d.max(-free)
        }
    }
}

fn overlap(a: Aabb, b: Aabb, axis: Axis) -> bool {
    let ((a_min, a_max), (b_min, b_max)) = (span(a, axis), span(b, axis));
    a_min < b_max && b_min < a_max
}
