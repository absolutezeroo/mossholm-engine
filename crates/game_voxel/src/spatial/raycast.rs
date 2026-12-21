//! Voxel raycast (Amanatides & Woo DDA), modeled on fenomas/fast-voxel-raycast.
//!
//! Aiming is client-side presentation, so this works in `f32`. The rules that matter for the
//! game (place position, reach) are recomputed in integers from the returned [`RayHit`].

use serde::{Deserialize, Serialize};

use crate::BlockPos;
use crate::shape::Box16;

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

/// What the ray meets in one cell (step B3-2a, ADR 0034): the selection shape of its block.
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
/// full cell is; a ray starting inside a box hits it with no face, at distance 0.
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
                    first_box(origin, unit, block, &boxes, (t, face), exit)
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
/// intervals; ties to the earlier box).
fn first_box(
    origin: [f32; 3],
    unit: [f32; 3],
    block: BlockPos,
    boxes: &[Box16],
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
        if !missed && near <= far && best.is_none_or(|(distance, _)| near < distance) {
            best = Some((near, face));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    /// [`super::raycast`], checking its entry point (on the ray, at `distance`, on the hit
    /// block's closed box), then cleared so the tests compare the rest.
    fn raycast(
        origin: [f32; 3],
        dir: [f32; 3],
        max_distance: f32,
        is_solid: impl FnMut(BlockPos) -> Option<bool>,
    ) -> Option<RayHit> {
        let hit = super::raycast(origin, dir, max_distance, is_solid)?;
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        let block = [hit.block.x, hit.block.y, hit.block.z];
        for axis in 0..3 {
            let expected = origin[axis] + dir[axis] / len * hit.distance;
            let slack = 1e-3 * (1.0 + expected.abs());
            assert!((hit.point[axis] - expected).abs() <= slack, "{hit:?}");
            let low = block[axis] as f32;
            assert!(
                hit.point[axis] >= low - slack && hit.point[axis] <= low + 1.0 + slack,
                "{hit:?}"
            );
        }
        Some(RayHit {
            point: [0.0; 3],
            ..hit
        })
    }

    /// World where exactly the listed blocks are solid and everything is known.
    fn world(solid: &[BlockPos]) -> impl FnMut(BlockPos) -> Option<bool> + '_ {
        |p| Some(solid.contains(&p))
    }

    fn b(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos::new(x, y, z)
    }

    fn hit(block: BlockPos, face: Face, distance: f32) -> Option<RayHit> {
        Some(RayHit {
            block,
            face: Some(face),
            distance,
            point: [0.0; 3],
        })
    }

    #[test]
    fn face_neighbor_is_the_place_position() {
        let target = b(-1, 5, 0);
        assert_eq!(Face::PosY.neighbor(target), b(-1, 6, 0));
        assert_eq!(Face::NegX.neighbor(target), b(-2, 5, 0));
        assert_eq!(Face::PosZ.neighbor(target), b(-1, 5, 1));
        assert_eq!(Face::PosX.neighbor(b(i32::MAX, 0, 0)), b(i32::MIN, 0, 0));
    }

    #[test]
    fn hits_along_each_axis_both_directions() {
        let o = [0.5, 0.5, 0.5];
        let cases = [
            ([1.0, 0.0, 0.0], b(3, 0, 0), Face::NegX),
            ([-1.0, 0.0, 0.0], b(-3, 0, 0), Face::PosX),
            ([0.0, 1.0, 0.0], b(0, 3, 0), Face::NegY),
            ([0.0, -1.0, 0.0], b(0, -3, 0), Face::PosY),
            ([0.0, 0.0, 1.0], b(0, 0, 3), Face::NegZ),
            ([0.0, 0.0, -1.0], b(0, 0, -3), Face::PosZ),
        ];
        for (dir, block, face) in cases {
            assert_eq!(
                raycast(o, dir, 10.0, world(&[block])),
                hit(block, face, 2.5),
                "{dir:?}"
            );
        }
    }

    #[test]
    fn negative_origin_uses_floor_not_truncation() {
        // -0.3 as i32 == 0, but the origin is in block -1: block 0 is entered at 0.3.
        let r = raycast([-0.3, 0.5, 0.5], [1.0, 0.0, 0.0], 5.0, world(&[b(0, 0, 0)]));
        let r = r.unwrap();
        assert_eq!((r.block, r.face), (b(0, 0, 0), Some(Face::NegX)));
        assert!((r.distance - 0.3).abs() < 1e-6);

        // Going negative from -0.3: block -1 is the origin, block -2 is entered at 0.7.
        let r = raycast(
            [-0.3, 0.5, 0.5],
            [-1.0, 0.0, 0.0],
            5.0,
            world(&[b(-2, 0, 0)]),
        );
        let r = r.unwrap();
        assert_eq!((r.block, r.face), (b(-2, 0, 0), Some(Face::PosX)));
        assert!((r.distance - 0.7).abs() < 1e-6);
    }

    #[test]
    fn origin_on_boundary_belongs_to_the_block_ahead() {
        // x = 2.0 going -X: block 2 is behind the ray, block 1 is entered at t = 0.
        let solid = [b(2, 0, 0)];
        assert_eq!(
            raycast([2.0, 0.5, 0.5], [-1.0, 0.0, 0.0], 5.0, world(&solid)),
            None
        );
        let solid = [b(1, 0, 0)];
        let r = raycast([2.0, 0.5, 0.5], [-1.0, 0.0, 0.0], 5.0, world(&solid)).unwrap();
        assert_eq!((r.block, r.distance), (b(1, 0, 0), 0.0));
        // Same on a negative boundary, going +X: block -2 is behind.
        let solid = [b(-2, 0, 0)];
        assert_eq!(
            raycast([-1.0, 0.5, 0.5], [1.0, 0.0, 0.0], 5.0, world(&solid)),
            None
        );
        // ... and going -X from -1.0, block -2 is entered at once.
        let r = raycast([-1.0, 0.5, 0.5], [-1.0, 0.0, 0.0], 5.0, world(&solid)).unwrap();
        assert_eq!((r.block, r.distance), (b(-2, 0, 0), 0.0));
        // Next block after a boundary start is one full block away.
        let solid = [b(0, 0, 0)];
        assert_eq!(
            raycast([2.0, 0.5, 0.5], [-1.0, 0.0, 0.0], 5.0, world(&solid)),
            hit(b(0, 0, 0), Face::PosX, 1.0)
        );
    }

    #[test]
    fn zero_components_never_step_on_their_axis() {
        // Ray in the XZ plane at y = 0.5: the row y = 1 just above must never be touched.
        let mut visited = BTreeSet::new();
        let r = raycast([0.5, 0.5, 0.5], [3.0, 0.0, 1.0], 6.0, |p| {
            visited.insert(p);
            Some(false)
        });
        assert_eq!(r, None);
        assert!(visited.iter().all(|p| p.y == 0), "{visited:?}");
        assert!(visited.len() > 4);
    }

    #[test]
    fn crosses_chunk_borders_in_negative_coordinates() {
        // From block 1 to block -33 along -X: crosses x = 0 and x = -32.
        let solid = [b(-33, 0, 0)];
        let r = raycast([1.5, 0.5, 0.5], [-1.0, 0.0, 0.0], 40.0, world(&solid));
        assert_eq!(r, hit(b(-33, 0, 0), Face::PosX, 33.5));
        let r = raycast(
            [-33.5, 0.5, 0.5],
            [1.0, 0.0, 0.0],
            70.0,
            world(&[b(32, 0, 0)]),
        );
        assert_eq!(r, hit(b(32, 0, 0), Face::NegX, 65.5));
    }

    #[test]
    fn max_distance_applies_to_the_entry_point() {
        let solid = [b(3, 0, 0)]; // entered at t = 2.5
        let o = [0.5, 0.5, 0.5];
        let x = [1.0, 0.0, 0.0];
        assert_eq!(
            raycast(o, x, 2.5, world(&solid)),
            hit(b(3, 0, 0), Face::NegX, 2.5)
        );
        assert_eq!(raycast(o, x, 2.499, world(&solid)), None);
        // The direction length does not scale the distance.
        assert_eq!(
            raycast(o, [7.0, 0.0, 0.0], 2.5, world(&solid)),
            hit(b(3, 0, 0), Face::NegX, 2.5)
        );
    }

    #[test]
    fn origin_inside_solid_has_no_face() {
        let r = raycast(
            [-0.5, 0.5, 0.5],
            [1.0, 1.0, 0.0],
            5.0,
            world(&[b(-1, 0, 0)]),
        );
        assert_eq!(
            r,
            Some(RayHit {
                block: b(-1, 0, 0),
                face: None,
                distance: 0.0,
                point: [0.0; 3],
            })
        );
    }

    #[test]
    fn unknown_block_stops_the_ray() {
        // Solid block behind an unloaded one: never reached.
        let r = raycast([0.5, 0.5, 0.5], [1.0, 0.0, 0.0], 10.0, |p| match p.x {
            2 => None,
            4 => Some(true),
            _ => Some(false),
        });
        assert_eq!(r, None);
    }

    #[test]
    fn ties_go_to_x_then_y_then_z() {
        let o = [0.5, 0.5, 0.5];
        let mut path = Vec::new();
        raycast(o, [1.0, 1.0, 1.0], 1.0, |p| {
            path.push(p);
            Some(false)
        });
        assert_eq!(path, [b(0, 0, 0), b(1, 0, 0), b(1, 1, 0), b(1, 1, 1)]);

        // On an edge, only the X-first neighbour is visited: (0, 1, 0) is not hit.
        let diag = [1.0, 1.0, 0.0];
        assert_eq!(raycast(o, diag, 0.8, world(&[b(0, 1, 0)])), None);
        let r = raycast(o, diag, 0.8, world(&[b(1, 0, 0)])).unwrap();
        assert_eq!((r.block, r.face), (b(1, 0, 0), Some(Face::NegX)));
        // Y before Z.
        let r = raycast(o, [0.0, -1.0, -1.0], 0.8, world(&[b(0, -1, 0)])).unwrap();
        assert_eq!((r.block, r.face), (b(0, -1, 0), Some(Face::PosY)));
    }

    #[test]
    fn invalid_input_returns_none() {
        let any = |_| Some(true);
        let o = [0.5, 0.5, 0.5];
        assert_eq!(raycast(o, [0.0; 3], 5.0, any), None);
        assert_eq!(raycast(o, [f32::NAN, 0.0, 1.0], 5.0, any), None);
        assert_eq!(raycast(o, [1.0, 0.0, 0.0], f32::INFINITY, any), None);
        assert_eq!(raycast(o, [1.0, 0.0, 0.0], f32::NAN, any), None);
        assert_eq!(
            raycast([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 5.0, any),
            None
        );
        assert_eq!(raycast([1e30, 0.0, 0.0], [1.0, 0.0, 0.0], 5.0, any), None);
        assert_eq!(raycast(o, [1.0, 0.0, 0.0], -1.0, any), None);
    }

    /// Random small world: cubes in `-4..4` on every axis, air elsewhere.
    fn small_world() -> impl Strategy<Value = BTreeSet<BlockPos>> {
        proptest::collection::btree_set(
            (-4..4, -4..4, -4..4).prop_map(|(x, y, z)| b(x, y, z)),
            0..60,
        )
    }

    fn unit() -> impl Strategy<Value = f32> {
        -1.0f32..1.0
    }

    /// Distance to the nearest integer plane on any axis.
    fn boundary_gap(p: [f32; 3]) -> f32 {
        p.iter()
            .map(|c| (c - c.round()).abs())
            .fold(f32::INFINITY, f32::min)
    }

    proptest! {
        /// The DDA agrees with a brute-force march in small steps: no solid block is skipped
        /// before the hit, and the hit point lies on the reported block and face.
        #[test]
        fn dda_matches_brute_force_march(
            solid in small_world(),
            origin in (-4.0f32..4.0, -4.0f32..4.0, -4.0f32..4.0),
            dir in (unit(), unit(), unit()),
            max_distance in 0.0f32..12.0,
        ) {
            let origin = [origin.0, origin.1, origin.2];
            let dir = [dir.0, dir.1, dir.2];
            let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
            prop_assume!(len > 0.1);
            let d = dir.map(|c| c / len);
            let at = |t: f32| [0, 1, 2].map(|i| origin[i] + d[i] * t);
            let cell = |p: [f32; 3]| b(p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32);

            let result = raycast(origin, dir, max_distance, |p| Some(solid.contains(&p)));
            let end = result.map_or(max_distance, |h| h.distance);

            // Brute force: every sample strictly before the hit (or up to the max) is in air.
            const EPS: f32 = 1e-3;
            let mut t = 0.0;
            while t < end - EPS {
                let p = at(t);
                if boundary_gap(p) > EPS {
                    prop_assert!(!solid.contains(&cell(p)), "skipped {:?} at t = {}", cell(p), t);
                }
                t += 2e-3;
            }

            if let Some(h) = result {
                prop_assert!(solid.contains(&h.block));
                prop_assert!(h.distance <= max_distance);
                let p = at(h.distance);
                let lo = [h.block.x, h.block.y, h.block.z].map(|c| c as f32);
                for i in 0..3 {
                    prop_assert!(p[i] >= lo[i] - EPS && p[i] <= lo[i] + 1.0 + EPS, "{:?} not on {:?}", p, h);
                }
                match h.face {
                    None => prop_assert_eq!(h.distance, 0.0),
                    Some(face) => {
                        let n = face.offset();
                        let axis = n.iter().position(|&c| c != 0).unwrap();
                        let plane = lo[axis] + if n[axis] > 0 { 1.0 } else { 0.0 };
                        prop_assert!((p[axis] - plane).abs() < EPS, "{:?} not on face {:?}", p, face);
                        // Entering: moving against the outward normal.
                        prop_assert!(d[axis] * n[axis] as f32 <= 0.0);
                    }
                }
            }
        }
    }

    /// A bottom slab at the origin cell: `(0, 0, 0)` to `(16, 8, 16)` sixteenths.
    const SLAB: [Box16; 1] = [Box16 {
        min: [0, 0, 0],
        max: [16, 8, 16],
    }];

    /// The slab at (0, 0, 0), a full block at (2, 0, 0), air elsewhere: all known.
    fn slab_world(block: BlockPos) -> RayCell<'static> {
        match (block.x, block.y, block.z) {
            (0, 0, 0) => RayCell::Boxes(std::borrow::Cow::Borrowed(&SLAB[..])),
            (2, 0, 0) => RayCell::Full,
            _ => RayCell::Empty,
        }
    }

    #[test]
    fn a_slab_is_hit_on_its_own_faces() {
        // From above: its top, at half height.
        let hit = raycast_cells([0.5, 2.0, 0.5], [0.0, -1.0, 0.0], 8.0, slab_world).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(0, 0, 0), Some(Face::PosY))
        );
        assert!((hit.distance - 1.5).abs() < 1e-6, "{hit:?}");
        assert!((hit.point[1] - 0.5).abs() < 1e-6, "{hit:?}");
        // From the west, low: its west face, flush with the cell's.
        let hit = raycast_cells([-1.0, 0.25, 0.5], [1.0, 0.0, 0.0], 8.0, slab_world).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(0, 0, 0), Some(Face::NegX))
        );
        assert!((hit.distance - 1.0).abs() < 1e-6, "{hit:?}");
        // From the west, high: through the empty half to the block beyond.
        let hit = raycast_cells([-1.0, 0.75, 0.5], [1.0, 0.0, 0.0], 8.0, slab_world).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(2, 0, 0), Some(Face::NegX))
        );
        // Starting in the empty half, looking down: its top, entered from inside the cell.
        let hit = raycast_cells([0.5, 0.75, 0.5], [0.0, -1.0, 0.0], 8.0, slab_world).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(0, 0, 0), Some(Face::PosY))
        );
        assert!((hit.distance - 0.25).abs() < 1e-6, "{hit:?}");
        // Starting inside the slab: no face, distance 0 (it can be broken, not placed against).
        let hit = raycast_cells([0.5, 0.25, 0.5], [0.0, 1.0, 0.0], 8.0, slab_world).unwrap();
        assert_eq!(
            (hit.block, hit.face, hit.distance),
            (BlockPos::new(0, 0, 0), None, 0.0)
        );
        // The top beyond the reach: nothing.
        assert_eq!(
            raycast_cells([0.5, 2.0, 0.5], [0.0, -1.0, 0.0], 1.4, slab_world),
            None
        );
        // An unknown cell after the empty half stops the ray.
        let unknown = |block: BlockPos| match block.x {
            0 => slab_world(block),
            _ => RayCell::Unknown,
        };
        assert_eq!(
            raycast_cells([0.5, 0.75, 0.5], [1.0, 0.0, 0.0], 8.0, unknown),
            None
        );
    }

    /// Two boxes in one cell, the later in order nearer the ray: the nearer is hit.
    #[test]
    fn the_nearest_box_of_a_cell_is_hit() {
        let boxes = [
            Box16 {
                min: [0, 0, 0],
                max: [4, 16, 16],
            },
            Box16 {
                min: [8, 0, 0],
                max: [16, 16, 16],
            },
        ];
        let cell = |block: BlockPos| match block.x {
            0 => RayCell::Boxes(std::borrow::Cow::Borrowed(&boxes[..])),
            _ => RayCell::Empty,
        };
        let hit = raycast_cells([2.0, 0.5, 0.5], [-1.0, 0.0, 0.0], 8.0, cell).unwrap();
        assert_eq!(hit.face, Some(Face::PosX));
        assert!((hit.distance - 1.0).abs() < 1e-6, "{hit:?}");
    }

    /// A collision box rising past its cell (a fence's post, the camera's rays: step B3-3) is
    /// hit only while the ray is in its own cell.
    #[test]
    fn a_rising_box_is_hit_in_its_own_cell_only() {
        let post = [Box16 {
            min: [6, 0, 6],
            max: [10, 24, 10],
        }];
        let cell = |block: BlockPos| match (block.x, block.y, block.z) {
            (0, 0, 0) => RayCell::Boxes(std::borrow::Cow::Borrowed(&post[..])),
            _ => RayCell::Empty,
        };
        let inside = raycast_cells([-1.0, 0.75, 0.5], [1.0, 0.0, 0.0], 8.0, cell).unwrap();
        assert_eq!(inside.block, BlockPos::new(0, 0, 0));
        assert_eq!(
            raycast_cells([-1.0, 1.25, 0.5], [1.0, 0.0, 0.0], 8.0, cell),
            None
        );
    }

    fn any_box() -> impl Strategy<Value = Box16> {
        (
            0_u8..16,
            0_u8..16,
            0_u8..16,
            1_u8..=16,
            1_u8..=16,
            1_u8..=16,
        )
            .prop_map(|(x, y, z, w, h, d)| Box16 {
                min: [x, y, z],
                max: [(x + w).min(16), (y + h).min(16), (z + d).min(16)],
            })
    }

    proptest! {
        /// A cell holding the full box is hit exactly as a full cell: same block, face and
        /// distance (the box path agrees with the DDA's).
        #[test]
        fn a_full_box_is_hit_as_a_full_cell(
            solid in small_world(),
            origin in (-4.0f32..4.0, -4.0f32..4.0, -4.0f32..4.0),
            dir in (unit(), unit(), unit()),
            max_distance in 0.0f32..12.0,
        ) {
            let origin = [origin.0, origin.1, origin.2];
            let dir = [dir.0, dir.1, dir.2];
            let full = [Box16::FULL];
            let cells = |solid_cell: bool, as_box: bool| match (solid_cell, as_box) {
                (false, _) => RayCell::Empty,
                (true, false) => RayCell::Full,
                (true, true) => RayCell::Boxes(std::borrow::Cow::Borrowed(&full[..])),
            };
            let plain = raycast_cells(origin, dir, max_distance, |p| cells(solid.contains(&p), false));
            let boxed = raycast_cells(origin, dir, max_distance, |p| cells(solid.contains(&p), true));
            match (plain, boxed) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    prop_assert_eq!((a.block, a.face), (b.block, b.face));
                    prop_assert!((a.distance - b.distance).abs() < 1e-3, "{:?} {:?}", a, b);
                }
                (a, b) => prop_assert!(false, "{:?} {:?}", a, b),
            }
        }

        /// Against up to three boxes per cell, the ray agrees with a march in small steps: no
        /// point well inside a box before the hit, and the hit point on one of the cell's boxes
        /// (on the face named).
        #[test]
        fn boxes_match_a_brute_force_march(
            cells in prop::collection::vec(
                (
                    (-3_i32..3, -3_i32..3, -3_i32..3),
                    prop::collection::vec(any_box(), 1..4),
                ),
                0..12,
            ),
            origin in (-4.0f32..4.0, -4.0f32..4.0, -4.0f32..4.0),
            dir in (unit(), unit(), unit()),
        ) {
            const EPS: f32 = 1e-3;
            let world: std::collections::BTreeMap<(i32, i32, i32), Vec<Box16>> =
                cells.into_iter().collect();
            let origin = [origin.0, origin.1, origin.2];
            let dir = [dir.0, dir.1, dir.2];
            let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
            prop_assume!(len > 0.1);
            let lookup = |p: BlockPos| {
                world
                    .get(&(p.x, p.y, p.z))
                    .map_or(RayCell::Empty, |boxes| RayCell::Boxes(std::borrow::Cow::Borrowed(boxes)))
            };
            let result = raycast_cells(origin, dir, 12.0, lookup);
            let at = |t: f32| [0, 1, 2].map(|i| origin[i] + dir[i] / len * t);
            let bounds = |block: (i32, i32, i32), one: &Box16| {
                let corner = [block.0, block.1, block.2].map(|c| c as f32);
                (
                    [0, 1, 2].map(|i| corner[i] + f32::from(one.min[i]) / 16.0),
                    [0, 1, 2].map(|i| corner[i] + f32::from(one.max[i]) / 16.0),
                )
            };
            let deep_inside = |p: [f32; 3]| {
                world.iter().any(|(&block, boxes)| {
                    boxes.iter().any(|one| {
                        let (lo, hi) = bounds(block, one);
                        (0..3).all(|i| p[i] > lo[i] + EPS && p[i] < hi[i] - EPS)
                    })
                })
            };
            let end = result.map_or(12.0, |hit| hit.distance);
            let mut t = 0.0;
            while t < end - EPS {
                prop_assert!(!deep_inside(at(t)), "went through a box at t = {}", t);
                t += 2e-3;
            }
            if let Some(hit) = result {
                let block = (hit.block.x, hit.block.y, hit.block.z);
                let p = at(hit.distance);
                let on_a_box = world[&block].iter().any(|one| {
                    let (lo, hi) = bounds(block, one);
                    let on = (0..3).all(|i| p[i] >= lo[i] - EPS && p[i] <= hi[i] + EPS);
                    let on_face = hit.face.is_none_or(|face| {
                        let n = face.offset();
                        let axis = n.iter().position(|&c| c != 0).unwrap_or(0);
                        let plane = if n[axis] > 0 { hi[axis] } else { lo[axis] };
                        (p[axis] - plane).abs() < EPS && dir[axis] * n[axis] as f32 <= 0.0
                    });
                    on && on_face
                });
                prop_assert!(on_a_box, "{:?} at {:?} on no box of {:?}", hit, p, world[&block]);
                if hit.face.is_none() {
                    prop_assert_eq!(hit.distance, 0.0);
                }
            }
        }
    }
}
