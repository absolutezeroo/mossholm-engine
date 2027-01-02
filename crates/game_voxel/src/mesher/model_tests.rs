//! Looks with a free model (ADR 0076): what both meshers say of them.

use super::fixtures::{OPAQUE, sample_blocks, shaped_registry};
use super::unit_faces::unit_faces;
use super::*;
use crate::appearance::{
    BlockAppearance, BlockAppearances, FaceTexture, MAX_CHUNK_MODEL_QUADS, MODEL_NORMAL_UNITS,
    ModelCorner, ModelFace, ModelLooks, ModelQuad, ModelState, Offset,
};
use crate::motion::{Carry, Motion};
use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockTypeDef, LinkSet, Links};

const STONE: BlockId = BlockId(1);
/// Two crossed sheets and nothing else.
const PLANT: BlockId = BlockId(2);
/// A cube that is not opaque, with a sheet beside its shape and a face against its top.
const CASE: BlockId = BlockId(3);
/// Sheets alone that lean out of their cell.
const FAN: BlockId = BlockId(4);

fn registry() -> BlockRegistry {
    shaped_registry(&[
        ("test:stone", OPAQUE, None),
        ("test:plant", BlockFlags::default(), None),
        ("test:case", BlockFlags::default(), None),
        ("test:fan", BlockFlags::default(), None),
    ])
}

fn quad(corners: [[i16; 3]; 4]) -> ModelQuad {
    ModelQuad {
        corners: corners.map(|at| ModelCorner { at, uv: [0; 2] }),
        normal: [0, MODEL_NORMAL_UNITS, 0],
    }
}

fn face(corners: [[i16; 3]; 4], both_sides: bool) -> ModelFace {
    ModelFace {
        quad: quad(corners),
        texture: FaceTexture::default(),
        both_sides,
        linked: LinkSet::EVERY,
    }
}

/// `PLANT` and `FAN` moved by `offset`; the plant of `sheets` sheets.
fn looks_with(offset: Option<Offset>, sheets: i16) -> BlockAppearances {
    // Each at its own height: equal ones would still be drawn, over each other.
    let sheet = |up: i16| {
        face(
            [[0, up, 0], [256, up, 256], [256, 200, 256], [0, 200, 0]],
            true,
        )
    };
    let top = face(
        [[0, 256, 256], [256, 256, 256], [256, 256, 0], [0, 256, 0]],
        false,
    );
    let leaning = face(
        [[0, 0, 128], [256, 0, 128], [256, 90, 380], [0, 90, 380]],
        true,
    );
    let state = |faces, alone| {
        Some(ModelState {
            faces,
            alone,
            until: Some(8),
        })
    };
    BlockAppearances::new(vec![BlockAppearance::MISSING; 5])
        .with_models(ModelLooks::new(vec![
            None,
            None,
            state((0..sheets).map(sheet).collect(), true),
            state(vec![sheet(0), top], false),
            state(vec![leaning], true),
        ]))
        .with_offsets(vec![None, None, offset, None, offset])
}

fn looks() -> BlockAppearances {
    looks_with(None, 2)
}

/// The blocks here and there among stones, in a chunk far from the origin, and some beside it.
fn yard() -> PaddedChunk {
    let chunk = ChunkPos::new(-3, 1, 7);
    let origin = chunk.block(LocalPos::default());
    let kinds = [STONE, PLANT, CASE, FAN];
    let mut blocks = Vec::new();
    for x in -1..=32 {
        for z in -1..=32 {
            for y in 0..3 {
                let pick: i32 = (x * 7 + y * 5 + z * 11_i32).rem_euclid(9);
                if let Some(&block) = kinds.get(pick as usize) {
                    blocks.push(([origin.x + x, origin.y + y, origin.z + z], block));
                }
            }
        }
    }
    sample_blocks(chunk, &blocks)
}

#[test]
fn both_meshers_list_the_same_models() {
    let (padded, registry) = (yard(), registry());
    let offset = Offset {
        sideways: 4,
        down: 0,
        up: 2,
        step: 1,
        rotate: true,
        column: false,
    };
    for looks in [looks(), looks_with(Some(offset), 2)] {
        let naive = mesh_naive(&padded, &registry, &looks);
        let greedy = mesh_greedy(&padded, &registry, &looks);
        assert_eq!(greedy.models, naive.models);
        assert!(unit_faces(&greedy, &looks) == unit_faces(&naive, &looks));
        let expected: Vec<(LocalPos, BlockId)> = LocalPos::all()
            .map(|local| {
                let p = [local.x(), local.y(), local.z()].map(i32::from);
                (local, padded.get(p))
            })
            .filter(|&(_, block)| looks.models().has(block))
            .collect();
        assert!(expected.len() > 100);
        let cells = &naive.models.cells;
        let listed: Vec<_> = cells.iter().map(|of| (of.cell, of.block)).collect();
        assert_eq!(listed, expected, "the chunk's own cells, in their order");
        for cell in cells {
            let p = [cell.cell.x(), cell.cell.y(), cell.cell.z()].map(i32::from);
            assert_eq!(cell.moved, looks.moved(cell.block, padded.block_pos(p)));
            for face in Face::ALL {
                let stone = padded.get(add(p, face.offset())) == STONE;
                assert_eq!(cell.hidden & 1 << face as u8 != 0, stone, "{face:?}");
            }
        }
        let quads = cells
            .iter()
            .map(|of| {
                let faces = looks
                    .models()
                    .faces(of.block, of.moved, of.hidden, of.links);
                faces.count()
            })
            .sum::<usize>();
        assert_eq!(naive.models.quads, quads);
        assert_eq!(naive.models.left_out, None);
    }
}

/// Nothing is drawn of the shape of a look that is its model alone, and its neighbours' faces
/// stay; another keeps its shape.
#[test]
fn a_shape_gives_way_to_its_model() {
    let (padded, registry, looks) = (yard(), registry(), looks());
    let mesh = mesh_naive(&padded, &registry, &looks);
    assert!(!mesh.blocks.iter().any(|block| [PLANT, FAN].contains(block)));
    assert!(mesh.blocks.contains(&CASE) && mesh.blocks.contains(&STONE));
    let mut bare = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |_| BlockId::AIR);
    bare.blocks.clone_from(&padded.blocks);
    for block in &mut bare.blocks {
        if [PLANT, FAN].contains(block) {
            *block = BlockId::AIR;
        }
    }
    let without = mesh_naive(&bare, &registry, &looks);
    assert_eq!(mesh.positions, without.positions);
}

/// A model closed in on its six sides is not listed, unless it leans out of its cell.
#[test]
fn a_model_no_one_sees_is_left_out() {
    let registry = registry();
    for (block, seen) in [(PLANT, 0), (CASE, 0), (FAN, 1)] {
        let around = Face::ALL.map(|face| (add([5, 5, 5], face.offset()), STONE));
        let blocks: Vec<_> = around.into_iter().chain([([5, 5, 5], block)]).collect();
        let padded = sample_blocks(ChunkPos::new(0, 0, 0), &blocks);
        for mesher in [mesh_naive, mesh_greedy] {
            let models = mesher(&padded, &registry, &looks()).models;
            assert_eq!(models.cells.len(), seen, "{block:?}");
        }
    }
}

/// A chunk has room for so many quads: past it a cell shows its boxes, and the mesh names a block
/// that does.
#[test]
fn a_crowded_chunk_draws_boxes_past_its_room() {
    let registry = registry();
    let looks = looks_with(None, 4);
    let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |pos| {
        if (0..6).contains(&pos.y) {
            PLANT
        } else {
            BlockId::AIR
        }
    });
    let room = MAX_CHUNK_MODEL_QUADS / 4;
    assert!(room < 6 * 1024, "more than there is room for");
    let naive = mesh_naive(&padded, &registry, &looks);
    let greedy = mesh_greedy(&padded, &registry, &looks);
    assert_eq!(naive.models, greedy.models);
    assert_eq!(naive.models.cells.len(), room);
    assert_eq!(naive.models.quads, 4 * room);
    assert_eq!(naive.models.left_out, Some(PLANT));
    assert!(naive.blocks.contains(&PLANT) && greedy.blocks.contains(&PLANT));
    assert!(unit_faces(&greedy, &looks) == unit_faces(&naive, &looks));
}

/// A face drawn by what is carried into its block is there where something is, the block beside being in the
/// next chunk or not.
#[test]
fn a_block_that_carries_shows_what_comes_into_it() {
    let (to_east, to_south) = (BlockId(1), BlockId(2));
    let defs = [AIR_NAME, "test:to_east", "test:to_south"].map(|name| BlockDef {
        name: name.to_owned(),
        flags: BlockFlags::default(),
        color: [0; 3],
    });
    let motions = [None, Some(Face::PosX), Some(Face::PosZ)].map(|toward| Motion {
        carry: toward.map(|toward| Carry {
            toward,
            speed: 2000,
            walking: true,
            sneaking: true,
        }),
        ..Motion::NONE
    });
    let types = defs.iter().zip(motions).map(|(def, motion)| BlockTypeDef {
        name: def.name.clone(),
        motion: vec![motion],
        ..BlockTypeDef::default()
    });
    let types = types.collect();
    let registry = BlockRegistry::with_types(defs.to_vec(), types).unwrap();
    let bent = ModelFace {
        linked: LinkSet::of(|links| links != Links::default()),
        ..face(
            [[0, 40, 256], [256, 40, 256], [256, 40, 0], [0, 40, 0]],
            false,
        )
    };
    let state = ModelState {
        faces: vec![bent],
        alone: false,
        until: None,
    };
    let looks = BlockAppearances::new(vec![BlockAppearance::MISSING; 3]).with_models(
        ModelLooks::new(vec![None, Some(state.clone()), Some(state)]),
    );
    // A line from the chunk to the west that turns in the first cell, and one by itself.
    let blocks = [
        ([-1, 5, 5], to_east),
        ([0, 5, 5], to_south),
        ([0, 5, 6], to_south),
        ([9, 5, 5], to_east),
    ];
    let padded = sample_blocks(ChunkPos::new(0, 0, 0), &blocks);
    for mesher in [mesh_naive, mesh_greedy] {
        let models = mesher(&padded, &registry, &looks).models;
        let drawn = models.cells.iter().map(|of| {
            let faces = looks
                .models()
                .faces(of.block, of.moved, of.hidden, of.links);
            (of.cell.x(), of.cell.z(), faces.count())
        });
        assert_eq!(drawn.collect::<Vec<_>>(), [(0, 5, 1), (9, 5, 0), (0, 6, 1)]);
        assert_eq!(models.quads, 2);
    }
}
