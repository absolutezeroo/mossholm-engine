//! Connected textures in both meshers (ADR 0022 stage C): the tile each face shows, whatever
//! the chunk border, the image's quarter turns and the shape beside it.

use std::sync::Arc;

use super::fixtures::{OPAQUE, sample_blocks, shaped_registry};
use super::unit_faces::{UnitFace, unit_faces};
use super::*;
use crate::appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture};
use crate::appearance::{MovingLooks, MovingState, texture_axes};
use crate::mesher::{mesh_greedy, mesh_naive};
use crate::registry::BlockFlags;
use crate::tiles::{FULL_TILES, TileMethod};
use crate::tiles::{JoinedSides, Joins, SIDE_STEPS, Tiled};

/// Tiled on every side, see-through.
const PANE: BlockId = BlockId(1);
/// Joins `PANE` as `PANE` joins it, untiled.
const FRAME: BlockId = BlockId(2);
/// Opaque, joins nobody.
const STONE: BlockId = BlockId(3);
/// A half cell with the tiles of `PANE`, joined by it.
const HALF: BlockId = BlockId(4);

/// The layer of `PANE`'s texture and its first tile's.
const LAYER: u16 = 5;
const FIRST: u16 = 300;

fn registry() -> BlockRegistry {
    let cutout = BlockFlags::SOLID.union(BlockFlags::CUTOUT);
    shaped_registry(&[
        ("test:pane", cutout, None),
        ("test:frame", BlockFlags::SOLID, None),
        ("test:stone", OPAQUE, None),
        (
            "test:half",
            BlockFlags::SOLID,
            Some(vec![crate::shape::Box16 {
                min: [0; 3],
                max: [16, 8, 16],
            }]),
        ),
    ])
}

fn looks(method: TileMethod, turns: u8, inner_faces: bool, under_covers: bool) -> BlockAppearances {
    let plain = |layer: u16, turns: u8| BlockAppearance {
        faces: [FaceTexture {
            layer,
            flags: FaceFlags::default().with_quarter_turns(turns),
        }; 6],
        ..BlockAppearance::MISSING
    };
    let joins = Arc::new(Joins::new([PANE, FRAME, HALF], inner_faces, under_covers));
    let mut tiled = vec![None; usize::from(LAYER) + 1];
    tiled[usize::from(LAYER)] = Some(Tiled {
        first: FIRST,
        method,
    });
    BlockAppearances::new(vec![
        BlockAppearance::MISSING,
        plain(LAYER, turns),
        plain(1, 0),
        plain(2, 0),
        plain(LAYER, 0),
    ])
    .with_joins(
        tiled,
        vec![
            None,
            Some(joins.clone()),
            Some(joins.clone()),
            None,
            Some(joins),
        ],
    )
}

/// The faces of `blocks` in the chunk at the origin, the same from both meshers.
fn faces(blocks: &[([i32; 3], BlockId)], looks: &BlockAppearances) -> Vec<UnitFace> {
    let (registry, padded) = (registry(), sample_blocks(ChunkPos::new(0, 0, 0), blocks));
    let naive = unit_faces(&mesh_naive(&padded, &registry, looks), looks);
    let greedy = unit_faces(&mesh_greedy(&padded, &registry, looks), looks);
    assert_eq!(greedy, naive);
    naive
}

/// The tile the face of the block at `cell` looking along `face` shows.
fn tile(faces: &[UnitFace], cell: [i32; 3], face: Face) -> u16 {
    let found: Vec<u16> = faces
        .iter()
        .filter(|one| one.cell == cell && one.normal == face.offset() && one.fragment.is_none())
        .map(|one| one.layer)
        .collect();
    assert_eq!(found.len(), 1, "{cell:?} {face:?}: {found:?}");
    found[0].checked_sub(FIRST).expect("a tile")
}

/// The cells around the south face of (8, 8, 8), as its image has them: right is +x, down -y.
fn around(sides: JoinedSides) -> Vec<([i32; 3], BlockId)> {
    let mut blocks = vec![([8, 8, 8], PANE)];
    for (bit, (right, down)) in SIDE_STEPS.into_iter().enumerate() {
        if sides.0 >> bit & 1 != 0 {
            blocks.push(([8 + right, 8 - down, 8], PANE));
        }
    }
    blocks
}

#[test]
fn a_face_shows_the_tile_of_the_cells_around_it() {
    let looks = looks(TileMethod::Full, 0, true, true);
    for (number, sides) in FULL_TILES.into_iter().enumerate() {
        let faces = faces(&around(sides), &looks);
        let shown = tile(&faces, [8, 8, 8], Face::PosZ);
        assert_eq!(usize::from(shown), number, "{sides:?}");
    }
}

/// On every face, the cell past the image's top is the one its tile joins.
#[test]
fn every_face_reads_its_own_plane() {
    let looks = looks(TileMethod::Full, 0, true, true);
    let up = TileMethod::Full.tile(JoinedSides(JoinedSides::UP));
    let right = TileMethod::Full.tile(JoinedSides(JoinedSides::RIGHT));
    for face in Face::ALL {
        let (right_of, below) = texture_axes(face);
        let (u, v) = (right_of.offset(), below.offset());
        let at = [8, 8, 8];
        let above = faces(&[(at, PANE), (add(at, scale(v, -1)), PANE)], &looks);
        assert_eq!(tile(&above, at, face), up, "{face:?}");
        let beside = faces(&[(at, PANE), (add(at, u), PANE)], &looks);
        assert_eq!(tile(&beside, at, face), right, "{face:?}");
    }
}

/// An image turned clockwise by a quarter shows its top on the face's right: the cell there is
/// the one above, for the image.
#[test]
fn a_turned_image_joins_the_cells_it_is_drawn_against() {
    let steps = [
        JoinedSides::UP,
        JoinedSides::RIGHT,
        JoinedSides::DOWN,
        JoinedSides::LEFT,
    ];
    for turns in 0..4_u8 {
        let looks = looks(TileMethod::Full, turns, true, true);
        for image in 0..4_usize {
            let on_face = steps[(image + usize::from(turns)) % 4];
            let faces = faces(&around(JoinedSides(on_face)), &looks);
            assert_eq!(
                tile(&faces, [8, 8, 8], Face::PosZ),
                TileMethod::Full.tile(JoinedSides(steps[image])),
                "{turns} turns"
            );
        }
    }
}

/// A wall over a chunk's corner: the cells of the next chunks join, corners included.
#[test]
fn faces_join_across_chunk_borders() {
    let looks = looks(TileMethod::Full, 0, true, true);
    let wall: Vec<_> = (30..34)
        .flat_map(|x| (30..34).map(move |y| ([x, y, 4], PANE)))
        .collect();
    let faces = faces(&wall, &looks);
    let whole = TileMethod::Full.tile(JoinedSides(u8::MAX));
    assert_eq!(tile(&faces, [31, 31, 4], Face::PosZ), whole);
    assert_eq!(
        tile(&faces, [30, 31, 4], Face::PosZ),
        TileMethod::Full.tile(JoinedSides(!JoinedSides::LEFT))
    );
}

/// Another block of the set joins without tiles of its own; one outside does not; a tiled
/// block of another shape joins and is tiled too.
#[test]
fn who_joins_is_the_blocks_choice() {
    let looks = looks(TileMethod::Horizontal, 0, true, true);
    let beside = |block| {
        let faces = faces(&[([8, 8, 8], PANE), ([9, 8, 8], block)], &looks);
        tile(&faces, [8, 8, 8], Face::PosZ)
    };
    let joined = TileMethod::Horizontal.tile(JoinedSides(JoinedSides::RIGHT));
    let alone = TileMethod::Horizontal.tile(JoinedSides(0));
    assert_eq!(beside(FRAME), joined);
    assert_eq!(beside(HALF), joined);
    assert_eq!(beside(STONE), alone);
    assert_eq!(beside(BlockId::AIR), alone);
    let half = faces(&[([8, 8, 8], HALF), ([9, 8, 8], PANE)], &looks);
    let south: Vec<_> = half
        .iter()
        .filter(|one| one.fragment.is_some() && one.normal == Face::PosZ.offset())
        .map(|one| one.layer)
        .collect();
    assert_eq!(south, [FIRST + joined]);
}

/// `under_covers: false`: a neighbour whose face is hidden by the cell in front of it no longer
/// joins, so the edge of what is seen is drawn.
#[test]
fn a_covered_neighbour_may_stop_joining() {
    let blocks = [([8, 8, 8], PANE), ([9, 8, 8], PANE), ([9, 8, 9], STONE)];
    let shown = |under_covers| {
        let looks = looks(TileMethod::Horizontal, 0, true, under_covers);
        tile(&faces(&blocks, &looks), [8, 8, 8], Face::PosZ)
    };
    assert_eq!(shown(true), 0, "joined on its right");
    assert_eq!(shown(false), 3, "alone");
}

/// `inner_faces: false`: nothing is drawn between two joined cubes, everything still is
/// against another shape or a block outside the set.
#[test]
fn joined_cubes_may_hide_the_faces_between_them() {
    let count = |other, inner_faces| {
        let looks = looks(TileMethod::Full, 0, inner_faces, true);
        faces(&[([8, 8, 8], PANE), ([9, 8, 8], other)], &looks)
            .iter()
            .filter(|one| one.cell == [8, 8, 8] && one.normal == [1, 0, 0])
            .count()
    };
    assert_eq!(count(PANE, true), 1);
    assert_eq!(count(PANE, false), 0);
    assert_eq!(count(FRAME, false), 0);
    assert_eq!(count(HALF, false), 1, "half the face is open");
    assert_eq!(count(BlockId::AIR, false), 1);
}

/// The same between blocks drawn as boxes: a face is hidden when the joined block in front
/// touches all of it, and only then.
#[test]
fn joined_boxes_may_hide_the_faces_between_them() {
    let between = |left, right, inner_faces| {
        let looks = looks(TileMethod::Full, 0, inner_faces, true);
        let blocks = [([8, 8, 8], left), ([9, 8, 8], right)];
        let padded = sample_blocks(ChunkPos::new(0, 0, 0), &blocks);
        let [naive, greedy] = [mesh_naive, mesh_greedy].map(|mesher| {
            let mesh = mesher(&padded, &registry(), &looks);
            // The way each quad on the plane between the two faces along x.
            let mut faces: Vec<i32> = (0..mesh.indices.len() / 6)
                .filter(|quad| {
                    mesh.positions[quad * 4..quad * 4 + 4]
                        .iter()
                        .all(|p| p[0] == 9.0)
                })
                .map(|quad| mesh.normals[quad * 4][0] as i32)
                .collect();
            faces.sort_unstable();
            faces
        });
        assert_eq!(naive, greedy);
        naive
    };
    assert_eq!(between(HALF, HALF, true), [-1, 1]);
    assert!(between(HALF, HALF, false).is_empty());
    // The half cell's side is covered; half of the cube's stays open.
    assert_eq!(between(HALF, PANE, false), [-1]);
    assert_eq!(between(PANE, HALF, false), [1]);
    assert_eq!(between(HALF, BlockId::AIR, false), [1]);
}

/// What is seen whole keeps its face behind what is seen through, even joined to it; the other way
/// round nothing is seen of the face.
#[test]
fn a_look_seen_through_closes_no_other() {
    let looks = looks(TileMethod::Full, 0, false, true)
        .with_translucent(vec![false, true, false, false, true]);
    let drawn = |left, right| {
        let faces = faces(&[([8, 8, 8], left), ([9, 8, 8], right)], &looks);
        faces.len()
    };
    // Five sides of each, and the one of the block seen whole.
    assert_eq!(drawn(FRAME, PANE), 11);
    assert_eq!(drawn(PANE, FRAME), 11);
    assert_eq!(drawn(PANE, PANE), 10);
    assert_eq!(drawn(FRAME, FRAME), 10);
}

/// A block that is its moving parts alone hides nothing, joined or not: its shape is not drawn.
#[test]
fn a_look_without_its_shape_closes_no_other() {
    let alone = |block| {
        (block == FRAME).then(|| MovingState {
            boxes: Vec::new(),
            alone: true,
        })
    };
    let states = [BlockId::AIR, PANE, FRAME, STONE, HALF].map(alone).to_vec();
    let looks =
        looks(TileMethod::Full, 0, false, true).with_moving(MovingLooks::new(Vec::new(), states));
    let drawn = |left, right| faces(&[([8, 8, 8], left), ([9, 8, 8], right)], &looks).len();
    assert_eq!(drawn(PANE, PANE), 10);
    assert_eq!(drawn(PANE, FRAME), 6);
    assert_eq!(drawn(FRAME, FRAME), 0);
}

/// Faces of one tile still merge: the middle of a wall is one quad.
#[test]
fn faces_of_one_tile_merge() {
    let looks = looks(TileMethod::Full, 0, true, true);
    let wall: Vec<_> = (4..12)
        .flat_map(|x| (4..12).map(move |y| ([x, y, 8], PANE)))
        .collect();
    let mesh = mesh_greedy(
        &sample_blocks(ChunkPos::new(0, 0, 0), &wall),
        &registry(),
        &looks,
    );
    let whole = FIRST + TileMethod::Full.tile(JoinedSides(u8::MAX));
    let quads = mesh
        .textures
        .iter()
        .filter(|texture| texture.layer == whole)
        .count()
        / 4;
    assert_eq!(quads, 2, "one a side");
}
