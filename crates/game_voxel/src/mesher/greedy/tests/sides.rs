//! Where the merged faces are, and what is said to stop each.

use super::*;
use crate::mesher::{MergedFaces, Stop, merged_faces};

fn merged(padded: &PaddedChunk) -> MergedFaces {
    merged_faces(padded, &registry(), &appearances())
}

fn ground() -> Vec<([i32; 3], BlockId)> {
    stone_at(cuboid([0, 0, 0], [32, 1, 32]))
}

/// How many blocks of side each thing that stops some does, the others left out.
fn stops(faces: &MergedFaces) -> Vec<(Stop, u64)> {
    let all = faces.stops().into_iter();
    all.filter(|(_, blocks)| *blocks > 0).collect()
}

/// The top and the bottom go from edge to edge of the chunk; the four sides end at it but for their upper edge.
#[test]
fn even_ground_stops_at_the_chunk() {
    let faces = merged(&sample_blocks(ORIGIN, &ground()));
    assert_eq!(faces.cubes.len(), 6);
    assert!(faces.others.is_empty());
    let chunk = 2 * 4 * 32 + 4 * (32 + 1 + 1);
    assert_eq!(
        stops(&faces),
        [(Stop::Nothing, 4 * 32), (Stop::Chunk, chunk)]
    );
}

/// What merges is what the mesher merges: the same quads, at the same places, in the same order.
#[test]
fn the_faces_are_those_of_the_mesh() {
    let blocks = [
        ([4, 0, 4], STONE),
        ([5, 0, 4], STONE_TWIN),
        ([6, 0, 4], GRASS),
        ([4, 1, 5], RED_STONE),
        ([9, 0, 9], SLAB),
        ([12, 0, 9], coral(3)),
        ([15, 0, 9], LEAVES),
    ];
    let padded = sample_blocks(ORIGIN, &blocks);
    let faces = merged(&padded);
    let mesh = mesh_greedy(&padded, &registry(), &appearances());
    let quads = mesh.positions.as_chunks::<4>().0;
    assert_eq!(faces.cubes.len() + faces.others.len(), quads.len());
    assert!(!faces.others.is_empty());
    for (i, (face, quad)) in faces.cubes.iter().zip(quads).enumerate() {
        let normal = face.face.offset();
        let corner = |far: bool| {
            let at = |axis: usize| {
                let along = if normal[axis] != 0 {
                    normal[axis].max(0)
                } else if far {
                    face.span[axis]
                } else {
                    0
                };
                (face.cell[axis] + along) as f32
            };
            [at(0), at(1), at(2)]
        };
        assert_eq!((quad[0], quad[2]), (corner(false), corner(true)), "{i}");
        assert_eq!(mesh.blocks[4 * i], face.block, "{i}");
        // Its sides go round it, whatever they are cut into.
        let around: u32 = face.sides.iter().map(|side| side.length()).sum();
        let [a, b]: [i32; 2] = (0..3)
            .filter(|&axis| normal[axis] == 0)
            .map(|axis| face.span[axis])
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert_eq!(around, 2 * (a + b) as u32, "{i}");
    }
}

/// The top of a pair of blocks is two faces, and the side between them is told once of the two.
#[test]
fn another_look_and_another_tint_are_told_apart() {
    for (other, expected) in [(GRASS, Stop::Look), (RED_STONE, Stop::Tint)] {
        let faces = merged(&sample_blocks(
            ORIGIN,
            &[([4, 0, 4], STONE), ([5, 0, 4], other)],
        ));
        let top = (faces.cubes.iter()).filter(|face| face.face == Face::PosY);
        let between: Vec<_> = top
            .flat_map(|face| &face.sides)
            .filter(|side| side.stop == expected)
            .collect();
        let [one, two] = between[..] else {
            panic!("{between:?}");
        };
        assert_eq!(one.ends, two.ends);
        assert_ne!(one.is_again, two.is_again);
        assert_eq!(one.toward, two.toward.opposite());
        let mut beyond = [one.beyond, two.beyond];
        beyond.sort_unstable();
        assert_eq!(beyond, [Some(STONE), Some(other)]);
        // The top, the bottom and the two long sides: four faces cut in two.
        assert_eq!(stops(&faces).last(), Some(&(expected, 4)));
    }
    let alike = [([4, 0, 4], STONE), ([5, 0, 4], STONE_TWIN)];
    let faces = merged(&sample_blocks(ORIGIN, &alike));
    assert_eq!(faces.cubes.len(), 6, "two blocks that look alike are one");
}

#[test]
fn light_and_shade_are_told_apart() {
    let lit = |p: BlockPos| [(p.x & 15) as u8, 0, 0, 15];
    let only = |faces: &MergedFaces, wanted: Stop| {
        let apart = [Stop::Occlusion, Stop::Light, Stop::Shading];
        let all = stops(faces).into_iter().map(|(stop, _)| stop);
        let all: Vec<Stop> = all.filter(|stop| apart.contains(stop)).collect();
        assert_eq!(all, [wanted]);
    };
    let padded = sample_blocks(ORIGIN, &ground()).with_light(ORIGIN, lit);
    only(&merged(&padded), Stop::Light);
    let mut blocks = ground();
    blocks.push(([16, 1, 16], STONE));
    only(&merged(&sample_blocks(ORIGIN, &blocks)), Stop::Occlusion);
}

/// Three blocks in a corner make no rectangle: two faces alike, above and below, are drawn in two.
#[test]
fn faces_alike_that_make_no_rectangle_are_told() {
    let corner = stone_at([[4, 0, 4], [5, 0, 4], [4, 0, 5]]);
    let faces = merged(&sample_blocks(ORIGIN, &corner));
    assert_eq!(stops(&faces).last(), Some(&(Stop::Cut, 2)));
}

#[test]
fn a_cell_is_found_in_the_face_it_merged_into() {
    let faces = merged(&sample_blocks(ORIGIN, &ground()));
    let of = |face: Face, cell: [i32; 3]| {
        let mut all = faces.cubes.iter();
        all.find(|one| one.face == face && one.covers(cell))
    };
    let top = of(Face::PosY, [31, 0, 7]).expect("the top");
    assert_eq!((top.cells(), top.span), (32 * 32, [32, 1, 32]));
    assert!(of(Face::PosY, [31, 1, 7]).is_none());
    assert!(of(Face::PosX, [31, 0, 7]).is_some());
    assert!(of(Face::PosX, [30, 0, 7]).is_none());
}
