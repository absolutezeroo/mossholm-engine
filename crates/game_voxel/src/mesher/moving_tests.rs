//! Looks with moving parts (ADR 0059): what both meshers say of them.

use super::fixtures::{OPAQUE, sample_blocks, shaped_registry};
use super::unit_faces::unit_faces;
use super::*;
use crate::appearance::{BlockAppearance, BlockAppearances, FaceTexture};
use crate::appearance::{MovingBox, MovingLooks, MovingRender, MovingState};
use crate::registry::BlockFlags;
use crate::shape::Box16;

const STONE: BlockId = BlockId(1);
/// A panel with a moving part beside its shape.
const PANEL: BlockId = BlockId(2);
/// A whole opaque cube with a moving part.
const ENGINE: BlockId = BlockId(3);
/// A panel that is nothing but its moving part.
const LEAF: BlockId = BlockId(4);
/// A see-through whole cube that is nothing but its moving part.
const CASE: BlockId = BlockId(5);

fn registry() -> BlockRegistry {
    let panel = || {
        Some(vec![Box16 {
            min: [0, 0, 0],
            max: [16, 16, 3],
        }])
    };
    shaped_registry(&[
        ("test:stone", OPAQUE, None),
        ("test:panel", BlockFlags::default(), panel()),
        ("test:engine", OPAQUE, None),
        ("test:leaf", BlockFlags::default(), panel()),
        ("test:case", BlockFlags::default(), None),
    ])
}

fn looks() -> BlockAppearances {
    looks_reaching(14)
}

/// The looks, each moving part never farther than `reach` from the middle of its cell.
fn looks_reaching(reach: u16) -> BlockAppearances {
    let state = |alone| MovingState {
        boxes: vec![MovingBox {
            min: [0; 3],
            max: [256, 256, 48],
            painted: [0; 3],
            tint: [255; 3],
            faces: [FaceTexture::default(); 6],
            shown: crate::shape::ALL_FACES,
            on: None,
            render: MovingRender::Opaque,
            part: 0,
            pose: 0,
            shaded: true,
            reach,
        }],
        alone,
    };
    BlockAppearances::new(vec![BlockAppearance::MISSING; 6]).with_moving(MovingLooks::new(
        Vec::new(),
        vec![
            MovingState::default(),
            MovingState::default(),
            state(false),
            state(false),
            state(true),
            state(true),
        ]
        .into_iter()
        .map(Some)
        .collect(),
    ))
}

/// Each of the moving blocks here and there among stones, in a chunk far from the origin, and
/// some in the chunks beside it.
fn yard() -> PaddedChunk {
    let chunk = ChunkPos::new(-3, 1, 7);
    let origin = chunk.block(LocalPos::default());
    let kinds = [STONE, PANEL, ENGINE, LEAF, CASE];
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

/// What is drawn of `padded` when the blocks in `without` are not there at all.
fn drawn_without(padded: &PaddedChunk, without: &[BlockId]) -> ChunkMesh {
    let mut bare = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |_| BlockId::AIR);
    bare.blocks.clone_from(&padded.blocks);
    for block in &mut bare.blocks {
        if without.contains(block) {
            *block = BlockId::AIR;
        }
    }
    mesh_naive(&bare, &registry(), &looks())
}

#[test]
fn both_meshers_list_the_same_cells() {
    let padded = yard();
    let (registry, looks) = (registry(), looks());
    let naive = mesh_naive(&padded, &registry, &looks);
    let greedy = mesh_greedy(&padded, &registry, &looks);
    assert_eq!(greedy.moving, naive.moving);
    assert!(unit_faces(&greedy, &looks) == unit_faces(&naive, &looks));
    let expected: Vec<(LocalPos, BlockId)> = LocalPos::all()
        .map(|local| {
            let p = [local.x(), local.y(), local.z()].map(i32::from);
            (local, padded.get(p))
        })
        .filter(|(_, block)| [PANEL, ENGINE, LEAF, CASE].contains(block))
        .collect();
    assert!(expected.len() > 100);
    let listed: Vec<_> = naive.moving.iter().map(|of| (of.cell, of.block)).collect();
    assert_eq!(listed, expected, "the chunk's own cells, in their order");
}

/// Nothing is drawn of the shape of a look that is its moving parts alone, and its neighbours'
/// faces stay.
#[test]
fn a_shape_gives_way_to_its_moving_parts() {
    let padded = yard();
    let mesh = mesh_naive(&padded, &registry(), &looks());
    assert!(!mesh.blocks.iter().any(|block| [LEAF, CASE].contains(block)));
    assert!(mesh.blocks.contains(&PANEL) && mesh.blocks.contains(&ENGINE));
    let without = drawn_without(&padded, &[LEAF, CASE]);
    assert_eq!(mesh.positions, without.positions);
}

#[test]
fn a_moving_part_takes_the_light_of_its_cell() {
    let chunk = ChunkPos::new(0, 0, 0);
    let sample = |block| {
        sample_blocks(chunk, &[([4, 4, 4], block)]).with_light(chunk, |p| match [p.x, p.y, p.z] {
            // A cell filled by an opaque cube is dark.
            [4, 4, 4] if block == ENGINE => [0; 4],
            [4, 4, 4] => [2, 3, 0, 1],
            [5, 4, 4] => [9, 0, 0, 4],
            [4, 5, 4] => [1, 6, 0, 0],
            _ => [0; 4],
        })
    };
    let light = |block| {
        let mesh = mesh_greedy(&sample(block), &registry(), &looks());
        assert_eq!(mesh.moving.len(), 1);
        mesh.moving[0].light
    };
    assert_eq!(light(PANEL), [2 * 17, 3 * 17, 0, 17]);
    assert_eq!(light(ENGINE), [9 * 17, 6 * 17, 0, 4 * 17]);
}

/// The two parts of a mixed cell are drawn as they stand.
#[test]
fn a_mixed_cell_has_no_moving_part() {
    let chunk = ChunkPos::new(0, 0, 0);
    let mut padded = sample_blocks(chunk, &[([4, 4, 4], LEAF)]);
    padded = padded.showing(
        chunk,
        &[ShownCell {
            pos: BlockPos::new(4, 4, 4),
            cell: Cell {
                first: LEAF,
                second: PANEL,
            },
            fluid: BlockId::AIR,
            light: [MAX_LIGHT_LEVEL; 4],
        }],
    );
    let (registry, looks) = (registry(), looks());
    let naive = mesh_naive(&padded, &registry, &looks);
    assert!(naive.moving.is_empty());
    assert!(naive.blocks.contains(&LEAF));
    let greedy = mesh_greedy(&padded, &registry, &looks);
    assert!(greedy.moving.is_empty());
    assert!(unit_faces(&greedy, &looks) == unit_faces(&naive, &looks));
}

/// A part that never leaves its cell but through a face is not drawn once walled in; one that
/// may stick out between the walls still is.
#[test]
fn a_walled_in_part_is_not_drawn() {
    let walls = [
        [3, 4, 4],
        [5, 4, 4],
        [4, 3, 4],
        [4, 5, 4],
        [4, 4, 3],
        [4, 4, 5],
    ];
    let sample = |walls: &[[i32; 3]], block| {
        let mut blocks: Vec<_> = walls.iter().map(|&at| (at, STONE)).collect();
        blocks.push(([4, 4, 4], block));
        sample_blocks(ChunkPos::new(0, 0, 0), &blocks)
    };
    for block in [LEAF, ENGINE] {
        for (walls, reach, drawn) in [
            (&walls[..], 11, 0),
            (&walls[..], 12, 1),
            (&walls[1..], 11, 1),
        ] {
            let looks = looks_reaching(reach);
            let padded = sample(walls, block);
            let naive = mesh_naive(&padded, &registry(), &looks);
            assert_eq!(naive.moving.len(), drawn, "{block:?} {reach}");
            let greedy = mesh_greedy(&padded, &registry(), &looks);
            assert_eq!(greedy.moving, naive.moving);
        }
    }
}

/// Every share of a scattered clip is some block's, always the same for one place.
#[test]
fn the_blocks_share_out_a_scattered_clip() {
    let blocks: Vec<_> = (0..16)
        .flat_map(|x| (0..16).map(move |z| ([x, 0, z], LEAF)))
        .collect();
    let padded = sample_blocks(ChunkPos::new(0, 0, 0), &blocks);
    let mesh = mesh_greedy(&padded, &registry(), &looks());
    let mut seen = [0; crate::appearance::MOVING_PHASES as usize];
    for of in &mesh.moving {
        seen[usize::from(of.phase)] += 1;
    }
    assert!(seen.iter().all(|&blocks| blocks > 4), "{seen:?}");
    // Meshed apart from its chunk, it keeps its share.
    let one = mesh.moving.iter().find(|of| of.cell.x() == 7).unwrap();
    let origin = BlockPos::new(
        i32::from(one.cell.x()) - 1,
        i32::from(one.cell.y()) - 1,
        i32::from(one.cell.z()) - 1,
    );
    let apart = sample_blocks(ChunkPos::new(0, 0, 0), &[([1, 1, 1], LEAF)]).standing_at(origin);
    let apart = mesh_greedy(&apart, &registry(), &looks());
    assert_eq!(apart.moving[0].phase, one.phase);
}

#[test]
fn the_buckets_carry_the_list_apart() {
    let (registry, looks) = (registry(), looks());
    let mesh = mesh_greedy(&yard(), &registry, &looks);
    let moving = mesh.moving.clone();
    let buckets = mesh.split_buckets(&registry, &looks);
    assert_eq!(buckets.moving, moving);
    assert!(buckets.opaque.moving.is_empty());
    // A chunk of nothing else has no quad, and still its list.
    let alone = sample_blocks(ChunkPos::new(0, 0, 0), &[([4, 4, 4], LEAF)]);
    let buckets = mesh_greedy(&alone, &registry, &looks).split_buckets(&registry, &looks);
    assert!(buckets.opaque.is_empty());
    assert_eq!(buckets.moving.len(), 1);
}
