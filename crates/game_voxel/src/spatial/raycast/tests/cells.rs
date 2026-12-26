//! The raycast through partial cells: a slab hit on its own faces, the nearest of a cell's boxes,
//! and any boxes against a naive reference.

use proptest::prelude::*;

use super::{small_world, unit};
use crate::spatial::raycast::*;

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

/// A collision box rising past its cell (a fence's post, the camera's rays) is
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

/// A ramp rising from nothing to a block towards +X, in the origin cell.
fn ramp_world(block: BlockPos) -> RayCell<'static> {
    let ramp = crate::shape::Shape::rising(Face::PosX, 0, 16).unwrap();
    if (block.x, block.y, block.z) == (0, 0, 0) {
        RayCell::Ramp(ramp.ramp().unwrap())
    } else {
        RayCell::Empty
    }
}

#[test]
fn a_ramp_is_hit_on_its_incline() {
    let cast = |from: [f32; 3], to: [f32; 3]| raycast_cells(from, to, 8.0, ramp_world);
    // From above, a quarter along: a quarter high, on its top.
    let hit = cast([0.25, 2.0, 0.5], [0.0, -1.0, 0.0]).unwrap();
    assert_eq!(hit.face, Some(Face::PosY));
    assert!((hit.point[1] - 0.25).abs() < 1e-5, "{hit:?}");
    // From its low side, level: the incline, as far in as the ray is high.
    let hit = cast([-1.0, 0.75, 0.5], [1.0, 0.0, 0.0]).unwrap();
    assert_eq!(hit.face, Some(Face::PosY));
    assert!((hit.point[0] - 0.75).abs() < 1e-5, "{hit:?}");
    // From its high side: that side.
    let hit = cast([2.0, 0.75, 0.5], [-1.0, 0.0, 0.0]).unwrap();
    assert_eq!(hit.face, Some(Face::PosX));
    // From beside: its flank under the incline, nothing over it.
    let hit = cast([0.75, 0.5, -1.0], [0.0, 0.0, 1.0]).unwrap();
    assert_eq!(hit.face, Some(Face::NegZ));
    assert_eq!(cast([0.25, 0.5, -1.0], [0.0, 0.0, 1.0]), None);
    // Along the incline, over it: never met. From inside: no face.
    assert_eq!(cast([-0.5, 0.0, 0.5], [1.0, 1.0, 0.0]), None);
    let hit = cast([0.75, 0.25, 0.5], [0.0, 1.0, 0.0]).unwrap();
    assert_eq!((hit.face, hit.distance), (None, 0.0));
}
