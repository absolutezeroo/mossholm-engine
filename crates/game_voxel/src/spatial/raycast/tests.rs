//! The raycast through whole blocks: faces, ties, borders and bounds, and the first block a naive
//! walk finds.

mod cells;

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
