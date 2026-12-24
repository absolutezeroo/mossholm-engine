//! Looks that stand by their position (`offset`, [`Offset`]): what the mesh says of them.

use std::sync::Arc;

use super::fixtures::{OPAQUE, sample_blocks, shaped_registry};
use super::unit_faces::unit_faces;
use super::*;
use crate::appearance::{Away, Offset};
use crate::appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture};
use crate::registry::BlockFlags;
use crate::shape::Box16;
use crate::tiles::Joins;

const STONE: BlockId = BlockId(1);
/// Seen through its holes, not solid, half as wide as its cell and as high.
const POST: BlockId = BlockId(2);
/// As wide as its cell along x, not along z, and nearer to the front.
const PANEL: BlockId = BlockId(3);

fn registry() -> BlockRegistry {
    let one = |min, max| Some(vec![Box16 { min, max }]);
    shaped_registry(&[
        ("test:stone", OPAQUE, None),
        (
            "test:post",
            BlockFlags::CUTOUT,
            one([4, 0, 4], [12, 16, 12]),
        ),
        (
            "test:panel",
            BlockFlags::default(),
            one([1, 0, 2], [15, 8, 4]),
        ),
    ])
}

/// Every face of a block on a layer of its own: ten times its id, and the face's number.
fn looks(offset: Option<Offset>) -> BlockAppearances {
    let look = |id: u16| BlockAppearance {
        faces: std::array::from_fn(|face| FaceTexture {
            layer: id * 10 + face as u16,
            flags: FaceFlags::default(),
        }),
        ..BlockAppearance::MISSING
    };
    BlockAppearances::new((0..4).map(look).collect()).with_offsets(vec![None, None, offset, offset])
}

const SIDEWAYS: Offset = Offset {
    sideways: 3,
    down: 2,
    up: 2,
    step: 1,
    rotate: false,
    column: false,
};

/// `POST` and `PANEL` here and there on a floor of stone, in a chunk far from the origin.
fn garden() -> PaddedChunk {
    let chunk = ChunkPos::new(-3, 1, 7);
    let origin = chunk.block(LocalPos::default());
    let mut blocks = Vec::new();
    for x in 0..12 {
        for z in 0..12 {
            let at = |y: i32| [origin.x + x, origin.y + y, origin.z + z];
            blocks.push((at(3), STONE));
            if (x + z) % 2 == 0 {
                blocks.push((at(4), if x % 3 == 0 { PANEL } else { POST }));
            }
        }
    }
    sample_blocks(chunk, &blocks)
}

/// A look that stands away from its place is closed by no look it joins: the one in front is no
/// longer against it.
#[test]
fn a_look_away_from_its_place_keeps_its_end() {
    let rail = BlockId(1);
    let shape = Box16 {
        min: [0, 0, 2],
        max: [16, 4, 4],
    };
    let registry = shaped_registry(&[("test:rail", BlockFlags::default(), Some(vec![shape]))]);
    let offset = Offset {
        sideways: 3,
        down: 0,
        up: 0,
        step: 3,
        rotate: false,
        column: false,
    };
    let joins = Arc::new(Joins::new([rail], false, true));
    let looks = BlockAppearances::new(vec![BlockAppearance::MISSING; 2])
        .with_joins(Vec::new(), vec![None, Some(joins)])
        .with_offsets(vec![None, Some(offset)]);
    let cells = || (0..32).flat_map(|x| (0..32).step_by(2).map(move |z| [x, 8, z]));
    let blocks: Vec<_> = cells().map(|p| (p, rail)).collect();
    let padded = sample_blocks(ChunkPos::new(0, 0, 0), &blocks);
    let in_place = |[x, y, z]: [i32; 3]| looks.moved(rail, BlockPos::new(x, y, z)).by == [0; 3];
    for mesher in [mesh_naive, mesh_greedy] {
        let mesh = mesher(&padded, &registry, &looks);
        // The cells whose end toward +x is drawn.
        let ends: Vec<[i32; 3]> = mesh
            .positions
            .as_chunks::<4>()
            .0
            .iter()
            .zip(mesh.normals.as_chunks::<4>().0)
            .filter(|(_, normals)| normals[0] == [1.0, 0.0, 0.0])
            .map(|(corners, _)| [corners[0][0] as i32 - 1, 8, corners[0][2].floor() as i32])
            .collect();
        let mut closed = 0;
        for [x, y, z] in cells().filter(|cell| cell[0] < 31) {
            let hidden = in_place([x, y, z]) && in_place([x + 1, y, z]);
            assert_eq!(ends.contains(&[x, y, z]), !hidden, "{x} {z}");
            closed += usize::from(hidden);
        }
        assert!(closed > 0, "some stand in their place");
    }
}

/// Its positions and UVs stay those of the look in its place, and each of its quads says how
/// far it is drawn from there: what its cell's position gives.
#[test]
fn a_look_away_from_its_place_says_how_far() {
    let (padded, registry) = (garden(), registry());
    let still = mesh_naive(&padded, &registry, &looks(None));
    assert!(still.moved.is_empty());
    let sideways = Offset {
        // Never away from the stone under it: the same faces are drawn.
        up: 0,
        sideways: 1,
        ..SIDEWAYS
    };
    let looks = looks(Some(sideways));
    let mesh = mesh_naive(&padded, &registry, &looks);
    assert_eq!(
        ChunkMesh {
            moved: Vec::new(),
            ..mesh.clone()
        },
        still
    );
    assert!(mesh.moved.is_sorted_by(|a, b| a.0 < b.0));
    let mut seen = 0;
    for quad in 0..mesh.positions.len() / 4 {
        let block = mesh.blocks[quad * 4];
        let by = mesh
            .moved
            .iter()
            .find(|(of, _)| *of as usize == quad)
            .map_or([0; 3], |(_, away)| match *away {
                Away::By(by) => by,
                Away::Turned { .. } => panic!("only moved"),
            });
        // The middle of the quad, a hair inside its block.
        let inside: [i32; 3] = std::array::from_fn(|axis| {
            let corners = &mesh.positions[quad * 4..quad * 4 + 4];
            let middle = corners.iter().map(|p| p[axis]).sum::<f32>() / 4.0;
            (middle - mesh.normals[quad * 4][axis] / 32.0).floor() as i32
        });
        assert_eq!(by, looks.moved(block, padded.block_pos(inside)).by);
        seen += usize::from(by != [0; 3]);
    }
    assert!(seen > 0);
}

/// Blocks meshed away from their chunk (what falls) look as they did in it.
#[test]
fn blocks_meshed_apart_keep_their_look() {
    let registry = registry();
    let looks = looks(Some(SIDEWAYS));
    let chunk = ChunkPos::new(-3, 1, 7);
    let origin = chunk.block(LocalPos::default());
    let apart = ChunkPos::new(0, 0, 0);
    let meshes: Vec<ChunkMesh> = [(chunk, origin), (apart, BlockPos::new(0, 0, 0))]
        .into_iter()
        .map(|(chunk, from)| {
            let blocks: Vec<_> = (0..8)
                .map(|x| ([from.x + 2 * x, from.y, from.z], POST))
                .collect();
            let padded = sample_blocks(chunk, &blocks).standing_at(origin);
            mesh_naive(&padded, &registry, &looks)
        })
        .collect();
    assert!(!meshes[0].moved.is_empty());
    assert_eq!(meshes[0], meshes[1]);
}

/// Both meshers draw them alike, and splitting a mesh by bucket leaves each quad its own.
#[test]
fn both_meshers_and_every_bucket_agree() {
    let (padded, registry) = (garden(), registry());
    for rotate in [false, true] {
        let looks = looks(Some(Offset { rotate, ..SIDEWAYS }));
        let naive = mesh_naive(&padded, &registry, &looks);
        let greedy = mesh_greedy(&padded, &registry, &looks);
        let faces = unit_faces(&naive, &looks);
        assert_eq!(unit_faces(&greedy, &looks), faces);
        let buckets = greedy.split_buckets(&registry, &looks);
        assert!(!buckets.cutout.moved.is_empty());
        let mut parts = unit_faces(&buckets.opaque, &looks);
        parts.extend(unit_faces(&buckets.cutout, &looks));
        parts.sort();
        assert_eq!(parts, faces);
    }
}

/// A turned look turns its boxes and its faces together: what was in front is on the side the
/// turn brings it to, with the image upright on the sides and turned on the top.
#[test]
fn a_turned_look_turns_boxes_and_images_together() {
    let registry = registry();
    let looks = looks(Some(Offset {
        sideways: 0,
        down: 0,
        up: 0,
        rotate: true,
        ..SIDEWAYS
    }));
    let origin = ChunkPos::new(0, 0, 0);
    let mut seen = [false; 4];
    for x in 0..32 {
        let mesh = mesh_naive(
            &sample_blocks(origin, &[([x, 0, 0], PANEL)]),
            &registry,
            &looks,
        );
        assert!(mesh.moved.is_empty(), "only turned");
        let turns = looks.moved(PANEL, BlockPos::new(x, 0, 0)).quarter_turns;
        seen[usize::from(turns)] = true;
        // The panel stands near its front, -Z, which goes to -X, +Z then +X.
        let front = [Face::NegZ, Face::NegX, Face::PosZ, Face::PosX][usize::from(turns)];
        let quad = (0..6)
            .find(|quad| mesh.normals[quad * 4] == front.offset().map(|c| c as f32))
            .expect("a face in front");
        let texture = mesh.textures[quad * 4];
        assert_eq!(texture.layer, PANEL.0 * 10 + Face::NegZ as u16);
        assert_eq!(texture.flags.quarter_turns(), 0);
        let (axis, positive) = crate::shape::face_axis(front);
        let plane = mesh.positions[quad * 4][axis] - if axis == 0 { x as f32 } else { 0.0 };
        assert_eq!(plane, if positive { 14.0 } else { 2.0 } / 16.0);
        let top = (0..6)
            .find(|quad| mesh.normals[quad * 4] == [0.0, 1.0, 0.0])
            .expect("a top");
        let texture = mesh.textures[top * 4];
        assert_eq!(texture.layer, PANEL.0 * 10 + Face::PosY as u16);
        // Four turns, each once: no two ways it stands show the same image.
        assert_eq!(texture.flags.quarter_turns() == 0, turns == 0);
    }
    assert_eq!(seen, [true; 4]);
}

/// A foot raised from the floor shows its underside, and one sunk in it does not.
#[test]
fn a_face_drawn_away_from_its_neighbour_is_drawn() {
    let registry = registry();
    let looks = looks(Some(Offset {
        sideways: 0,
        ..SIDEWAYS
    }));
    let mut seen = [false; 2];
    for x in 0..32 {
        let blocks = [([x, 0, 0], STONE), ([x, 1, 0], POST)];
        let mesh = mesh_naive(
            &sample_blocks(ChunkPos::new(0, 0, 0), &blocks),
            &registry,
            &looks,
        );
        let raised = looks.moved(POST, BlockPos::new(x, 1, 0)).by[1] > 0;
        let underside = (0..mesh.positions.len() / 4).any(|quad| {
            mesh.blocks[quad * 4] == POST && mesh.normals[quad * 4] == [0.0, -1.0, 0.0]
        });
        assert_eq!(underside, raised, "at {x}");
        seen[usize::from(raised)] = true;
    }
    assert_eq!(seen, [true; 2]);
}

/// A look turned by less than a quarter turn: its quads keep the positions of the straight one
/// and say which cell they turn in; its underside shows only where it turns out of its cell.
#[test]
fn a_look_turned_finely_says_about_which_cell() {
    let registry = registry();
    let still = looks(None);
    let turned = looks(None).with_turns(vec![0, 0, 1, -2]);
    let origin = ChunkPos::new(-1, 0, 2).block(LocalPos::default());
    let at = |x: i32, y: i32, z: i32| [origin.x + x, origin.y + y, origin.z + z];
    for (block, sixteenths, underside) in [(POST, 1, false), (PANEL, -2, true)] {
        let blocks = [(at(31, 4, 6), STONE), (at(31, 5, 6), block)];
        let padded = sample_blocks(ChunkPos::new(-1, 0, 2), &blocks);
        let mesh = mesh_naive(&padded, &registry, &turned);
        let faces = |mesh: &ChunkMesh| {
            (0..mesh.positions.len() / 4)
                .filter(|quad| mesh.blocks[quad * 4] == block)
                .count()
        };
        // Under the straight one, the stone hides the underside.
        assert_eq!(faces(&mesh_naive(&padded, &registry, &still)), 5);
        assert_eq!(faces(&mesh), 5 + usize::from(underside));
        for (quad, away) in &mesh.moved {
            assert_eq!(mesh.blocks[*quad as usize * 4], block);
            let column = [31, 6];
            assert_eq!(*away, Away::Turned { column, sixteenths });
        }
        assert_eq!(mesh.moved.len(), faces(&mesh));
        let greedy = mesh_greedy(&padded, &registry, &turned);
        assert_eq!(unit_faces(&greedy, &turned), unit_faces(&mesh, &turned));
    }
}

/// Only what is drawn as boxes, hides no neighbour's face and is no branch may stand elsewhere.
#[test]
fn a_block_that_hides_its_neighbours_stays() {
    let registry = shaped_registry(&[
        ("test:stone", OPAQUE, None),
        ("test:glass", BlockFlags::default(), None),
        (
            "test:slab",
            OPAQUE,
            Some(vec![Box16 {
                min: [0; 3],
                max: [16, 8, 16],
            }]),
        ),
        (
            "test:post",
            OPAQUE,
            Some(vec![Box16 {
                min: [4, 0, 4],
                max: [12, 16, 12],
            }]),
        ),
    ]);
    let suits: Vec<bool> = registry
        .ids()
        .map(|id| Offset::suits(&registry, id))
        .collect();
    assert_eq!(suits, [false, false, false, false, true]);
}
