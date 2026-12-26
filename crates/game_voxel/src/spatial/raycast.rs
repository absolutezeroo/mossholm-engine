//! Voxel raycast (Amanatides & Woo DDA), modeled on fenomas/fast-voxel-raycast.
//!
//! Aiming is client-side presentation, so this works in `f32`. The rules that matter for the
//! game (place position, reach) are recomputed in integers from the returned [`RayHit`].

use serde::{Deserialize, Serialize};

use crate::BlockPos;
use crate::shape::{Box16, Ramp, face_axis};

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

/// First solid block met by a ray.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct RayHit {
    pub block: BlockPos,
    /// Face the ray entered through; `None` if the ray starts inside `block`, or on its
    /// boundary heading inwards (it can be broken, but nothing can be placed against it).
    pub face: Option<Face>,
    /// Where the ray entered `block` (the origin if it starts inside), in blocks.
    pub point: [f32; 3],
    /// Distance from the origin to the entry point, in blocks (0 if the ray starts inside).
    pub distance: f32,
}

/// Beyond 2^24, `f32` has no fractional bits left: a block position is meaningless.
const MAX_ORIGIN: f32 = 16_777_216.0;

/// What the ray meets in one cell (ADR 0034): the selection shape of its block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RayCell<'a> {
    /// Not loaded: the ray stops there without a hit instead of going through.
    Unknown,
    /// Nothing to hit (air): the ray goes on.
    Empty,
    /// The whole cell (the fast path of every full cube).
    Full,
    /// These boxes, in sixteenths of the cell (a selection shape, or a collision one whose box
    /// may rise past the cell: only its part inside the cell is hit); the ray goes on through
    /// their empty parts. Borrowed from the registry's tables, or owned when the shape is
    /// computed on read (a branching block, ADR 0034 amendment of 2026-12-21).
    Boxes(std::borrow::Cow<'a, [Box16]>),
    /// Under this ramp.
    Ramp(Ramp),
}

/// Walks the blocks crossed by the ray from `origin` along `dir` (any non-zero length) and
/// returns the first one for which `is_solid` is `Some(true)`, if it is entered within
/// `max_distance` blocks: [`raycast_cells`] with every solid cell full.
///
/// `is_solid` returns `None` for an unknown block (chunk not loaded): the ray stops there
/// without a hit instead of going through. Returns `None` as well for a zero or non-finite
/// `dir`, a non-finite `max_distance`, or an origin beyond ±2^24.
///
/// When the ray crosses an edge or a corner exactly, the tie is broken in the order X, Y, Z.
/// An origin exactly on a block boundary belongs to the block the ray goes into.
pub fn raycast(
    origin: [f32; 3],
    dir: [f32; 3],
    max_distance: f32,
    mut is_solid: impl FnMut(BlockPos) -> Option<bool>,
) -> Option<RayHit> {
    raycast_cells(origin, dir, max_distance, |block| match is_solid(block) {
        None => RayCell::Unknown,
        Some(false) => RayCell::Empty,
        Some(true) => RayCell::Full,
    })
}

/// [`raycast`] through partial cells: in a [`RayCell::Boxes`] cell, the hit is the first box
/// the ray enters (its `face` the box face entered, which may lie inside the cell: a bottom
/// half's top is hit at half height), and a ray that misses every box goes on to the next
/// cell. A box flush with the face the ray entered the cell through is hit on that face, as a
/// full cell is; a ray starting inside a box hits it with no face, at distance 0. A [`Ramp`] is the
/// box it is cut from, hit on its top where the ray meets the incline.
pub fn raycast_cells<'a>(
    origin: [f32; 3],
    dir: [f32; 3],
    max_distance: f32,
    mut cell_of: impl FnMut(BlockPos) -> RayCell<'a>,
) -> Option<RayHit> {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if !(len > 0.0 && len.is_finite() && max_distance.is_finite())
        || !origin.iter().all(|c| c.abs() < MAX_ORIGIN)
    {
        return None;
    }
    let unit = dir.map(|d| d / len);

    let mut cell = [0i32; 3];
    let mut step = [0i32; 3];
    let mut t_delta = [f32::INFINITY; 3];
    let mut t_max = [f32::INFINITY; 3];
    for axis in 0..3 {
        let (p, d) = (origin[axis], unit[axis]);
        let floor = p.floor();
        // On a boundary going negative, the ray never enters the block at `floor`.
        let start = if d < 0.0 && p == floor {
            floor - 1.0
        } else {
            floor
        };
        // |start| < 2^24 + 1, so the cast is exact.
        cell[axis] = start as i32;
        if d != 0.0 {
            step[axis] = if d > 0.0 { 1 } else { -1 };
            t_delta[axis] = (1.0 / d).abs();
            // Distance to the first boundary, in (0, 1]: never 0, so no `0 * inf`.
            let first = if d > 0.0 { start + 1.0 - p } else { p - start };
            t_max[axis] = t_delta[axis] * first;
        }
    }

    let mut t = 0.0;
    let mut face = None;
    while t <= max_distance {
        let block = BlockPos::new(cell[0], cell[1], cell[2]);
        let hit = |distance: f32, face| RayHit {
            block,
            face,
            point: [0, 1, 2].map(|axis| origin[axis] + unit[axis] * distance),
            distance,
        };
        match cell_of(block) {
            RayCell::Unknown => return None,
            RayCell::Full => return Some(hit(t, face)),
            RayCell::Boxes(boxes) => {
                let exit = t_max[0].min(t_max[1]).min(t_max[2]);
                if let Some((distance, entered)) =
                    first_box(origin, unit, block, &boxes, None, (t, face), exit)
                    && distance <= max_distance
                {
                    return Some(hit(distance, entered));
                }
            }
            RayCell::Ramp(ramp) => {
                let exit = t_max[0].min(t_max[1]).min(t_max[2]);
                let hull = [ramp.hull()];
                if let Some((distance, entered)) =
                    first_box(origin, unit, block, &hull, Some(ramp), (t, face), exit)
                    && distance <= max_distance
                {
                    return Some(hit(distance, entered));
                }
            }
            RayCell::Empty => {}
        }
        // Ties go to the lowest axis: X, then Y, then Z.
        let axis = if t_max[0] <= t_max[1] && t_max[0] <= t_max[2] {
            0
        } else if t_max[1] <= t_max[2] {
            1
        } else {
            2
        };
        cell[axis] += step[axis];
        t = t_max[axis];
        t_max[axis] += t_delta[axis];
        // The entered face points back against the step.
        face = Some(entered_face(axis, step[axis] > 0));
    }
    None
}

/// The face a ray moving along `axis` (`forward`: towards +) enters a box or a cell through.
const fn entered_face(axis: usize, forward: bool) -> Face {
    match (axis, forward) {
        (0, true) => Face::NegX,
        (0, false) => Face::PosX,
        (1, true) => Face::NegY,
        (1, false) => Face::PosY,
        (_, true) => Face::NegZ,
        (_, false) => Face::PosZ,
    }
}

/// The first of `boxes` (in sixteenths of `block`) the ray meets between `entry` (the distance
/// and face it entered the cell at) and `exit`: its distance and the face entered, `entry`'s
/// own when the box is flush with it or holds the ray's start (per-axis entry and exit
/// intervals; ties to the earlier box). Only what is under `ramp` is there to be met.
fn first_box(
    origin: [f32; 3],
    unit: [f32; 3],
    block: BlockPos,
    boxes: &[Box16],
    ramp: Option<Ramp>,
    entry: (f32, Option<Face>),
    exit: f32,
) -> Option<(f32, Option<Face>)> {
    let corner = [block.x, block.y, block.z].map(|c| c as f32);
    let mut best: Option<(f32, Option<Face>)> = None;
    for one in boxes {
        let (mut near, mut face) = entry;
        let mut far = exit;
        let mut missed = false;
        for axis in 0..3 {
            let low = corner[axis] + f32::from(one.min[axis]) / 16.0;
            let high = corner[axis] + f32::from(one.max[axis]) / 16.0;
            let (o, d) = (origin[axis], unit[axis]);
            if d == 0.0 {
                missed |= o < low || o > high;
                continue;
            }
            let (to_low, to_high) = ((low - o) / d, (high - o) / d);
            let (enter, leave) = if d > 0.0 {
                (to_low, to_high)
            } else {
                (to_high, to_low)
            };
            if enter > near {
                near = enter;
                face = Some(entered_face(axis, d > 0.0));
            }
            far = far.min(leave);
        }
        if let Some(ramp) = ramp {
            // How far over the incline the ray is at its start, and by how much more each block.
            let (above, grows) = over_incline(origin, unit, corner, ramp);
            let meets = -above / grows;
            if grows == 0.0 {
                missed |= above > 0.0;
            } else if grows > 0.0 {
                far = far.min(meets);
            } else if meets > near {
                near = meets;
                face = Some(Face::PosY);
            }
        }
        if !missed && near <= far && best.is_none_or(|(distance, _)| near < distance) {
            best = Some((near, face));
        }
    }
    best
}

/// The height of `origin` over the incline of `ramp`, in the cell whose lowest corner is `corner`,
/// and what a block along `unit` adds to it.
fn over_incline(origin: [f32; 3], unit: [f32; 3], corner: [f32; 3], ramp: Ramp) -> (f32, f32) {
    let (axis, positive) = face_axis(ramp.toward());
    let (from, to) = ramp.heights();
    let from = f32::from(from) / 16.0;
    let grade = f32::from(to) / 16.0 - from;
    let from_corner = origin[axis] - corner[axis];
    let (along, moves) = if positive {
        (from_corner, unit[axis])
    } else {
        (1.0 - from_corner, -unit[axis])
    };
    (
        origin[1] - corner[1] - from - grade * along,
        unit[1] - grade * moves,
    )
}

#[cfg(test)]
mod tests;
