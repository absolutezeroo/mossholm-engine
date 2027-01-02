//! The meshes of the models: what a chunk's hold, what they cover and how far they are drawn.

use bevy::mesh::{Indices, VertexAttributeValues};
use game_voxel::{
    BlockId, LocalPos,
    appearance::{BlockAppearance, FaceTexture, ModelFace, ModelLooks, ModelQuad, ModelState},
    registry::{LinkSet, Links},
};

use super::*;
use crate::terrain::vertex::TERRAIN_VERTEX;

const SHEET: BlockId = BlockId(1);
const FAR_SHEET: BlockId = BlockId(2);
const EVERYWHERE: BlockId = BlockId(3);
/// Drawn everywhere, where something goes.
const LINKED: BlockId = BlockId(4);

/// An upright sheet from the lower left corner of its cell, a quarter of a block out of it.
fn quad() -> ModelQuad {
    let corner = |x, y, uv| ModelCorner { at: [x, y, 0], uv };
    ModelQuad {
        corners: [
            corner(-64, 0, [0, 256]),
            corner(256, 0, [256, 256]),
            corner(256, 256, [256, 0]),
            corner(-64, 256, [0, 0]),
        ],
        normal: [0, game_voxel::appearance::MODEL_NORMAL_UNITS, 0],
    }
}

fn looks() -> BlockAppearances {
    let state = |both_sides, until, linked| {
        Some(ModelState {
            faces: vec![ModelFace {
                quad: quad(),
                texture: FaceTexture::default(),
                both_sides,
                linked,
            }],
            alone: true,
            until,
        })
    };
    BlockAppearances::new(vec![BlockAppearance::MISSING; 5]).with_models(ModelLooks::new(vec![
        None,
        state(true, Some(4), LinkSet::EVERY),
        state(false, Some(9), LinkSet::EVERY),
        state(false, None, LinkSet::EVERY),
        state(false, None, LinkSet::of(|links| links == Links::CROSS)),
    ]))
}

fn models(cells: &[(BlockId, Moved)]) -> ChunkModels {
    ChunkModels {
        cells: cells
            .iter()
            .map(|&(block, moved)| ModelCell {
                cell: LocalPos::new(3, 4, 5).unwrap(),
                block,
                light: [255; 4],
                moved,
                hidden: 0,
                links: Links::default(),
            })
            .collect(),
        quads: cells.len(),
        left_out: None,
    }
}

#[test]
fn a_sheet_is_drawn_from_the_sides_it_is_seen_from() {
    let cells = [(SHEET, Moved::default()), (FAR_SHEET, Moved::default())];
    let drawn = ModelMesh::new(&models(&cells), &looks()).unwrap();
    let Ok(VertexAttributeValues::Uint32x3(vertices)) = drawn.mesh.try_attribute(TERRAIN_VERTEX)
    else {
        panic!("the packed vertices");
    };
    let corners: Vec<u16> = vertices
        .iter()
        .map(|&words| ModelVertex::unpack(words).unwrap().corner)
        .collect();
    // One shape for the two of them.
    assert_eq!(corners, [0, 1, 2, 3, 0, 1, 2, 3]);
    let Some(Indices::U16(indices)) = drawn.mesh.indices() else {
        panic!("indices of two bytes");
    };
    let [front, back, other] = [0, 6, 12].map(|at| indices[at..at + 6].to_vec());
    assert_eq!(indices.len(), 18);
    assert_eq!(front, [0, 1, 2, 0, 2, 3]);
    assert_eq!(back, [3, 2, 0, 2, 1, 0], "wound the other way");
    assert_eq!(other, [4, 5, 6, 4, 6, 7]);
}

/// Without it the sheets that lean out of their chunk would vanish at the edge of the screen.
#[test]
fn a_mesh_covers_its_models_where_they_are_drawn() {
    let covered = |moved| {
        let drawn = ModelMesh::new(&models(&[(SHEET, moved)]), &looks()).unwrap();
        let bounds = drawn.mesh.final_aabb.unwrap();
        [bounds.min, bounds.max].map(|at| at.to_array())
    };
    assert_eq!(
        covered(Moved::default()),
        [[2.75, 4.0, 5.0], [4.0, 5.0, 5.0]]
    );
    let moved = Moved {
        by: [8, -4, 0],
        quarter_turns: 1,
        sixteenths: 0,
    };
    // Turned, its left side is at the back of the cell and it stands along z.
    assert_eq!(covered(moved), [[3.5, 3.75, 5.0], [3.5, 4.75, 6.25]]);
}

#[test]
fn the_models_of_a_chunk_go_as_far_as_the_farthest() {
    let still = Moved::default();
    let until = |cells: &[BlockId]| {
        let cells: Vec<_> = cells.iter().map(|&block| (block, still)).collect();
        ModelMesh::new(&models(&cells), &looks()).unwrap().until
    };
    assert_eq!(until(&[SHEET]), DrawnUntil(Some(4)));
    assert_eq!(until(&[FAR_SHEET, SHEET]), DrawnUntil(Some(9)));
    assert_eq!(until(&[SHEET, EVERYWHERE, SHEET]), DrawnUntil(None));
    // Nothing is drawn of it here: it asks for nothing.
    assert_eq!(until(&[LINKED, SHEET]), DrawnUntil(Some(4)));
    assert!(ModelMesh::new(&models(&[(LINKED, still)]), &looks()).is_none());
    assert!(ModelMesh::new(&models(&[]), &looks()).is_none());
    assert!(ModelMesh::new(&models(&[(BlockId(0), still)]), &looks()).is_none());
}

#[test]
fn models_are_drawn_up_to_their_distance() {
    let camera = ChunkPos::new(-2, 3, 5);
    let until = DrawnUntil(Some(5));
    assert!(until.reaches(camera, camera));
    assert!(until.reaches(ChunkPos::new(1, 3, 9), camera), "3, 4, 5");
    assert!(!until.reaches(ChunkPos::new(1, 4, 9), camera));
    assert!(!until.reaches(ChunkPos::new(-2, -3, 5), camera));
    // Far apart as chunks may be, without a sum past the numbers.
    let ends = [i32::MIN, i32::MAX].map(|end| ChunkPos::new(end, end, end));
    assert!(!until.reaches(ends[0], ends[1]));
    assert!(DrawnUntil::default().reaches(ends[0], ends[1]));
}
