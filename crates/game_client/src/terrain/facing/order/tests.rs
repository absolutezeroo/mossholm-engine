use std::collections::BTreeSet;

use super::*;

/// The corners of a face of direction `face`, at `at` sixteenths along its axis, `slope` more at
/// two of them.
fn side(face: u32, at: u32, slope: u32) -> [[u32; 3]; 4] {
    let axis = face / 2 % 3;
    [[0, 0], [16, 0], [16, 16], [0, 16]].map(|[u, v]| {
        let mut position = [u, u, u];
        position[axis as usize] = at + if v == 0 { 0 } else { slope };
        position[(axis as usize + 1) % 3] = v;
        let [x, y, z] = position;
        [x | y << POSITION_BITS | z << (2 * POSITION_BITS), face, 0]
    })
}

/// A mesh of these faces, one after the other.
fn mesh(faces: &[[[u32; 3]; 4]]) -> (Vec<u32>, Vec<[u32; 3]>) {
    let indices = (0..faces.len() as u32)
        .flat_map(|face| [0, 1, 2, 0, 2, 3].map(|corner| 4 * face + corner))
        .collect();
    (indices, faces.concat())
}

/// The numbers of the faces `indices` draw.
fn drawn(indices: &[u32]) -> Vec<u32> {
    indices.chunks(6).map(|face| face[0] / 4).collect()
}

/// `count` numbers under `below`, always the same.
fn rolls(count: usize, below: u64) -> impl Iterator<Item = u32> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    std::iter::repeat_with(move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below) as u32
    })
    .take(count)
}

#[test]
fn an_eye_sees_the_sides_turned_to_it() {
    let seen = |eye| Seen::of(eye, eye, [0, 0, 0]);
    // East and up of it, and north: its east, its top and its north sides.
    assert_eq!(seen([3, 1, -2]), Seen(0b01_10_10));
    // Level with it, both its top and its bottom.
    assert_eq!(seen([3, 0, -2]), Seen(0b01_11_10));
    // In it, everything.
    assert_eq!(seen([0, 0, 0]), Seen(0b11_11_11));
    // Two eyes, on either side of it.
    assert_eq!(Seen::of([-1, 1, 1], [1, 1, 1], [0; 3]), Seen(0b10_10_11));
}

/// Every face an eye can see is in the run, once; a face always drawn is in all of them.
#[test]
fn a_run_holds_all_that_is_seen() {
    for count in [0, 1, 7, 60] {
        // Face 6 and 7 are the shader's own; past them, a slope.
        let kinds: Vec<u32> = rolls(count, 9).collect();
        let faces: Vec<_> = kinds
            .iter()
            .map(|&kind| match kind {
                8 => side(3, 32, 8),
                kind => side(kind, 48, 0),
            })
            .collect();
        let (indices, vertices) = mesh(&faces);
        let (arranged, runs) = arrange(&indices, &vertices);
        assert_eq!(runs.total() as usize, arranged.len());
        for bits in 0..64 {
            let seen = Seen(bits);
            let run = runs.shown(seen);
            let shown = drawn(&arranged[run.start as usize..run.end as usize]);
            let needed: BTreeSet<u32> = (0..)
                .zip(&kinds)
                .filter(|&(_, &kind)| kind >= 6 || seen.has(kind as usize))
                .map(|(face, _)| face)
                .collect();
            let held: BTreeSet<u32> = shown.iter().copied().collect();
            assert!(held.is_superset(&needed), "{bits:b}: {held:?} {needed:?}");
        }
    }
}

/// With as many faces each way, an eye off the chunk's slices is given a half of them, or those
/// and the bottoms; one level with it the four directions it sees.
#[test]
fn a_run_holds_little_else() {
    let faces: Vec<_> = (0..6).map(|face| side(face, 16, 0)).collect();
    let (indices, vertices) = mesh(&faces);
    let (_, runs) = arrange(&indices, &vertices);
    let length = |eye: [i32; 3]| runs.shown(Seen::of(eye, eye, [0; 3])).len() / 6;
    let above = [[1, 1], [-1, 1], [-1, -1], [1, -1]].map(|[x, z]| length([x, 1, z]));
    assert_eq!(above, [4, 3, 4, 3]);
    let level = [[1, 1], [-1, 1], [-1, -1], [1, -1]].map(|[x, z]| length([x, 0, z]));
    assert_eq!(level, [4; 4]);
    // Straight above, and in it.
    assert!(length([0, 1, 0]) <= 7);
    assert!(length([0, 0, 0]) <= 8);
    // Half as many again as the faces.
    assert_eq!(runs.total(), 9 * 6);
}

#[test]
fn a_mesh_seen_from_behind_alone_draws_nothing() {
    let (indices, vertices) = mesh(&[side(3, 16, 0), side(3, 32, 0)]);
    let (_, runs) = arrange(&indices, &vertices);
    let below = Seen::of([0, -1, 0], [0, -1, 0], [0; 3]);
    assert!(runs.shown(below).is_empty());
}
