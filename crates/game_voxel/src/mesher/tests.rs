//! The naive mesher and the chunk's sample: which faces show, their corners' light, their texture
//! and their winding.

mod sample;
mod texture;

use super::fixtures::{OPAQUE, dry, sample_blocks};
use super::*;
use crate::appearance::{BlockAppearance, random_quarter_turns};
use crate::appearance::{BlockAppearances, FaceFlags, FaceTexture};
use crate::registry::BlockFlags;
use std::collections::BTreeMap;

const STONE: BlockId = BlockId(1);
/// Not opaque: hides nothing behind it.
const GLASS: BlockId = BlockId(2);
/// Past the end of the test registry.
const UNKNOWN: BlockId = BlockId(99);

fn registry() -> BlockRegistry {
    super::fixtures::registry(&[("test:stone", OPAQUE), ("test:glass", BlockFlags::SOLID)])
}

/// Meshes chunk (0,0,0) of a world made of the given blocks, air elsewhere.
fn mesh_blocks(blocks: &[([i32; 3], BlockId)]) -> ChunkMesh {
    mesh_chunk(ChunkPos::new(0, 0, 0), blocks, &appearances(&[]))
}

/// Meshes `chunk` of a world made of the given blocks (world positions), air elsewhere.
fn mesh_chunk(
    chunk: ChunkPos,
    blocks: &[([i32; 3], BlockId)],
    appearances: &BlockAppearances,
) -> ChunkMesh {
    mesh_naive(&sample_blocks(chunk, blocks), &registry(), appearances)
}

/// Stone: layer `10 + face index` on each face, only the top tinted, `rotating` faces
/// randomly rotated. Glass: layer 1.
fn appearances(rotating: &[Face]) -> BlockAppearances {
    let mut stone = BlockAppearance::MISSING;
    for &face in rotating {
        stone.random_rotation[face as usize] = true;
    }
    for (i, face) in stone.faces.iter_mut().enumerate() {
        face.layer = 10 + i as u16;
    }
    stone.faces[Face::PosY as usize].flags = FaceFlags::TINTED;
    let glass = BlockAppearance {
        faces: [FaceTexture {
            layer: 1,
            flags: FaceFlags::default(),
        }; 6],
        ..BlockAppearance::MISSING
    };
    BlockAppearances::new(vec![BlockAppearance::MISSING, stone, glass])
}

/// Meshes chunk (0,0,0) of a world made of stone at the given positions.
fn mesh_of(stone: &[[i32; 3]]) -> ChunkMesh {
    let blocks: Vec<_> = stone.iter().map(|&p| (p, STONE)).collect();
    mesh_blocks(&blocks)
}

fn quads(mesh: &ChunkMesh) -> usize {
    mesh.positions.len() / 4
}

/// Every triangle's geometric normal points along its vertices' normal: CCW from outside.
fn assert_counter_clockwise(mesh: &ChunkMesh) {
    for tri in mesh.indices.chunks(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.positions[i as usize]);
        let (e1, e2) = (
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let cross = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        assert_eq!(cross, mesh.normals[tri[0] as usize], "triangle {tri:?}");
    }
}

#[test]
fn lone_block_has_six_open_faces() {
    let mesh = mesh_of(&[[5, 5, 5]]);
    assert_eq!(quads(&mesh), 6);
    assert_eq!(mesh.indices.len(), 36);
    assert!(mesh.ao.iter().all(|&ao| ao == 3));
    assert_counter_clockwise(&mesh);
}

#[test]
fn touching_blocks_hide_shared_faces() {
    let mesh = mesh_of(&[[5, 5, 5], [6, 5, 5]]);
    assert_eq!(quads(&mesh), 10);
    assert_counter_clockwise(&mesh);
}

#[test]
fn full_chunk_meshes_only_its_outside() {
    let all: Vec<[i32; 3]> = LocalPos::all()
        .map(|l| [l.x(), l.y(), l.z()].map(i32::from))
        .collect();
    let mesh = mesh_of(&all);
    assert_eq!(quads(&mesh), 6 * 32 * 32);
    assert_counter_clockwise(&mesh);
}

#[test]
fn neighbour_chunk_blocks_cull_border_faces() {
    // (31,5,5) touches (32,5,5), which lives in the +X neighbour chunk.
    let alone = mesh_of(&[[31, 5, 5]]);
    let touching = mesh_of(&[[31, 5, 5], [32, 5, 5]]);
    assert_eq!(quads(&alone), 6);
    assert_eq!(quads(&touching), 5);
}

#[test]
fn neighbour_blocks_only_ever_add_occlusion_not_faces() {
    // A block outside the chunk is never meshed itself.
    assert!(mesh_of(&[[-1, 5, 5], [32, 0, 0], [5, 32, 5]]).is_empty());
}

#[test]
fn side_neighbour_darkens_the_two_nearest_top_corners() {
    // (6,6,5) sits above and beside (5,5,5): the top face of (5,5,5) gets AO 2 on its
    // two corners at x = 6, and stays open (3) at x = 5.
    let mesh = mesh_of(&[[5, 5, 5], [6, 6, 5]]);
    let top: Vec<([f32; 3], u8)> = (0..mesh.positions.len())
        .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
        .filter(|&i| (5.0..=6.0).contains(&mesh.positions[i][0]))
        .map(|i| (mesh.positions[i], mesh.ao[i]))
        .collect();
    assert_eq!(top.len(), 4, "{top:?}");
    for (pos, ao) in top {
        assert_eq!(ao, if pos[0] == 6.0 { 2 } else { 3 }, "corner {pos:?}");
    }
}

#[test]
fn inner_corner_is_fully_occluded() {
    // Floor block with walls on two sides: the top-face corner where the walls meet is 0.
    let mesh = mesh_of(&[[5, 5, 5], [4, 6, 5], [5, 6, 4]]);
    let corner = (0..mesh.positions.len())
        .find(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i] == [5.0, 6.0, 5.0])
        .unwrap();
    assert_eq!(mesh.ao[corner], 0);
}

#[test]
fn diagonal_follows_the_brighter_corners() {
    // One darkened corner: the split must not touch it twice.
    let mesh = mesh_of(&[[5, 5, 5], [4, 6, 4]]);
    assert_counter_clockwise(&mesh);
    let first = (0..mesh.positions.len())
        .step_by(4)
        .find(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
        .unwrap();
    let dark = (first..first + 4).find(|&i| mesh.ao[i] < 3).unwrap() as u32;
    let quad_start = mesh
        .indices
        .chunks(6)
        .find(|q| q.contains(&(first as u32)))
        .unwrap();
    let uses = quad_start.iter().filter(|&&i| i == dark).count();
    assert_eq!(
        uses, 1,
        "the dark corner should belong to a single triangle"
    );
}

#[test]
fn non_opaque_block_does_not_hide_its_neighbour_face() {
    let mesh = mesh_blocks(&[([5, 5, 5], STONE), ([6, 5, 5], GLASS)]);
    // Stone keeps its six faces (glass hides nothing); glass loses the one against stone.
    let stone_faces = mesh.blocks.iter().filter(|&&b| b == STONE).count() / 4;
    let glass_faces = mesh.blocks.iter().filter(|&&b| b == GLASS).count() / 4;
    assert_eq!((stone_faces, glass_faces), (6, 5));
    // Nor does it darken the AO of the stone faces around it.
    let above = mesh_blocks(&[([5, 5, 5], STONE), ([6, 6, 5], GLASS)]);
    assert!(
        above
            .blocks
            .iter()
            .zip(&above.ao)
            .all(|(&b, &ao)| b != STONE || ao == 3)
    );
    assert_counter_clockwise(&mesh);
}

#[test]
fn unknown_id_is_meshed_and_occludes_like_an_opaque_block() {
    let unknown = mesh_blocks(&[([5, 5, 5], STONE), ([6, 5, 5], UNKNOWN)]);
    assert_eq!(
        quads(&unknown),
        quads(&mesh_of(&[[5, 5, 5], [6, 5, 5]])),
        "shared face hidden on both sides"
    );
    assert!(unknown.blocks.contains(&UNKNOWN));
    let unknown_ao = mesh_blocks(&[([5, 5, 5], STONE), ([6, 6, 5], UNKNOWN)]);
    let stone_ao = mesh_of(&[[5, 5, 5], [6, 6, 5]]);
    assert_eq!(unknown_ao.ao, stone_ao.ao);
}

/// Step B3-4: blocks drawn as their selection boxes.
mod boxes {
    use super::*;
    use crate::shape::Box16;

    const STONE: BlockId = BlockId(1);
    const SLAB: BlockId = BlockId(2);

    fn registry() -> BlockRegistry {
        super::super::fixtures::shaped_registry(&[
            ("test:stone", OPAQUE, None),
            (
                "test:slab",
                OPAQUE,
                Some(vec![Box16 {
                    min: [0; 3],
                    max: [16, 8, 16],
                }]),
            ),
        ])
    }

    fn mesh(blocks: &[([i32; 3], BlockId)]) -> ChunkMesh {
        let padded = sample_blocks(ChunkPos::new(0, 0, 0), blocks);
        mesh_naive(&padded, &registry(), &BlockAppearances::default())
    }

    /// The quads of `mesh` as (normal, the 4 positions).
    fn quads(mesh: &ChunkMesh) -> Vec<([f32; 3], [[f32; 3]; 4])> {
        (0..mesh.positions.len() / 4)
            .map(|q| {
                (
                    mesh.normals[4 * q],
                    std::array::from_fn(|i| mesh.positions[4 * q + i]),
                )
            })
            .collect()
    }

    #[test]
    fn a_lone_slab_is_its_half_box_with_the_textures_lower_half() {
        let mesh = mesh(&[([5, 5, 5], SLAB)]);
        let quads = quads(&mesh);
        assert_eq!(quads.len(), 6);
        for (normal, corners) in &quads {
            let ys: Vec<f32> = corners.iter().map(|c| c[1]).collect();
            match normal {
                [0.0, 1.0, 0.0] => assert!(ys.iter().all(|&y| y == 5.5), "top at half"),
                [0.0, -1.0, 0.0] => assert!(ys.iter().all(|&y| y == 5.0)),
                _ => assert!(ys.iter().all(|&y| y == 5.0 || y == 5.5), "{ys:?}"),
            }
        }
        // A side face: v runs from 0.5 (its top) to 1 (its bottom), the image's lower half.
        let side = (0..mesh.positions.len())
            .filter(|&i| mesh.normals[i] == [1.0, 0.0, 0.0])
            .map(|i| (mesh.positions[i][1], mesh.uvs[i][1]));
        for (y, v) in side {
            assert_eq!(v, 1.0 - (y - 5.0), "y {y}");
        }
        assert!(mesh.ao.iter().all(|&ao| ao == 3), "no AO on boxes");
    }

    #[test]
    fn a_slab_on_a_cube_hides_only_the_faces_it_covers() {
        let mesh = mesh(&[([5, 5, 5], STONE), ([5, 6, 5], SLAB), ([6, 6, 5], STONE)]);
        let quads = quads(&mesh);
        // The stone's top under the slab and the slab's bottom: neither drawn.
        assert!(!quads.iter().any(|(n, c)| *n == [0.0, 1.0, 0.0]
            && c.iter().all(|p| p[1] == 6.0 && (5.0..=6.0).contains(&p[0]))));
        assert!(!quads.iter().any(|(n, c)| *n == [0.0, -1.0, 0.0]
            && c.iter().all(|p| p[1] == 6.0 && (5.0..=6.0).contains(&p[0]))));
        // The stone beside the slab shows its whole west face (the slab covers half).
        assert!(quads.iter().any(|(n, c)| *n == [-1.0, 0.0, 0.0]
            && c.iter().all(|p| p[0] == 6.0)
            && c.iter().any(|p| p[1] == 7.0)));
        // The slab's east side against the stone: hidden.
        assert!(!quads.iter().any(|(n, c)| *n == [1.0, 0.0, 0.0]
            && c.iter().all(|p| p[0] == 6.0 && (6.0..=6.5).contains(&p[1]))));
    }

    #[test]
    fn a_slab_darkens_no_neighbours_ao() {
        // A floor with a slab on it: the floor's top faces around it stay fully lit.
        let mut blocks: Vec<([i32; 3], BlockId)> = (3..8)
            .flat_map(|x| (3..8).map(move |z| ([x, 4, z], STONE)))
            .collect();
        blocks.push(([5, 5, 5], SLAB));
        let mesh = mesh(&blocks);
        let floor_top = (0..mesh.positions.len())
            .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 5.0);
        for i in floor_top {
            assert_eq!(mesh.ao[i], 3, "{:?}", mesh.positions[i]);
        }
    }

    #[test]
    fn a_chunk_full_of_slabs_is_not_known_empty() {
        let registry = registry();
        let slabs = ChunkStorage::Uniform(SLAB);
        let stone = ChunkStorage::Uniform(STONE);
        assert!(!mesh_known_empty(dry(&slabs), &registry, |_| Some(dry(
            &stone
        ))));
        assert!(mesh_known_empty(dry(&stone), &registry, |_| Some(dry(
            &stone
        ))));
    }
}
