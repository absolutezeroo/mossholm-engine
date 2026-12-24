//! One feature drawn: its program thickened by the pipe model, its cover, and its thick stems,
//! alone and in the world.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockPos, ChunkPos};

use super::{LEAVES, branch, oracle_shapes, terrain, trees};
use crate::features::shapes::{Within, ceil_sqrt, turned};
use crate::features::*;

/// A feature drawn alone: its program's cells turned, each radius from the pipe model (its
/// taper plus its children's areas, rounded-up square root), a sideways cell at most its
/// limb radius and never thicker than its parent; its cover only around thin cells.
#[test]
fn a_feature_is_its_program_thickened_and_covered() {
    let generator = trees(16);
    let features = generator.features.as_ref().unwrap();
    // `test:wide` (kind 3): two up, then four arms of ten. Taper 1: an arm's tip is 1, its
    // base sqrt(10) rounded up, 4; the cell they leave holds 41 (sqrt: 7), the origin 42 (7).
    let wide = Anchor {
        x: 0,
        y: 10,
        z: 0,
        kind: 3,
        class: 0,
        program: 0,
        turns: 1,
        reach: 11,
        hash: 7,
    };
    let raw = features.program_cells(&wide);
    let shape = features.shape(&wide, &raw, |_| None).unwrap();
    let radius: BTreeMap<[i32; 3], u8> = shape.stem.iter().copied().collect();
    assert_eq!(radius.len(), 43);
    assert_eq!(radius[&[0, 10, 0]], 7);
    assert_eq!(radius[&[0, 12, 0]], 7);
    for arm in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        let at = |n: i32| [arm[0] * n, 12, arm[1] * n];
        assert_eq!(radius[&at(1)], 4, "{arm:?}");
        assert_eq!(radius[&at(10)], 1, "{arm:?}");
        // Thinner toward the tip, never thicker than the cell before.
        assert!((1..10).all(|n| radius[&at(n)] >= radius[&at(n + 1)]));
    }
    // Turned a quarter: the first arm (east) now points north.
    assert_eq!(raw[3], [0, 12, -1]);
    // Its cover (around 8: every cell, radius 1, one layer) never above its top stem layer.
    let mut covered = BTreeSet::new();
    features.cells(&shape, Within::ALL, |x, y, z, _, blocks_sky, block| {
        if block == LEAVES {
            assert!(!blocks_sky);
            covered.insert((x, y, z));
        } else {
            assert_eq!(blocks_sky, block == branch(8), "{block:?}");
        }
    });
    assert!(covered.iter().all(|&(_, y, _)| (10..=12).contains(&y)));
    assert!(covered.contains(&(11, 12, 0)) && !covered.contains(&(12, 12, 0)));
    // A higher feature's raw stem beside an arm's fourth cell drops it and what lies beyond.
    let blocked = [0, 12, -4];
    let shape = features
        .shape(&wide, &raw, |at| {
            (at == [1, 12, -4]).then_some((u64::MAX, 0, 0))
        })
        .unwrap();
    let kept: BTreeSet<[i32; 3]> = shape.stem.iter().map(|&(at, _)| at).collect();
    assert!(!kept.contains(&blocked) && !kept.contains(&[0, 12, -10]));
    assert!(kept.contains(&[0, 12, -3]) && kept.contains(&[0, 12, 10]));
    // A lower one changes nothing.
    let shape = features
        .shape(&wide, &raw, |at| (at == [1, 12, -4]).then_some((0, 0, 0)))
        .unwrap();
    assert_eq!(shape.stem.len(), 43);
}

/// A cover stamped by differences along the stem (`Cover::steps`) and clipped to a box writes
/// exactly the cells the whole discs write, each with its key, for every feature of a region,
/// whole and inside each chunk it reaches.
#[test]
fn a_cover_stamped_by_differences_writes_what_the_whole_discs_write() {
    let generator = trees(64);
    let features = generator.features.as_ref().unwrap();
    let shapes = oracle_shapes(&generator, 0, 0, 2);
    assert!(shapes.len() > 20, "{} features", shapes.len());
    for shape in &shapes {
        let mut reference: BTreeMap<(i32, i32, i32), (u64, BlockId)> = BTreeMap::new();
        features.cells_reference(shape, |x, y, z, key, block| {
            let entry = reference.entry((x, y, z)).or_insert((0, BlockId::AIR));
            if key > entry.0 {
                *entry = (key, block);
            }
        });
        let drawn = |within: Within| {
            let mut cells: BTreeMap<(i32, i32, i32), (u64, BlockId)> = BTreeMap::new();
            features.cells(shape, within, |x, y, z, key, _, block| {
                let entry = cells.entry((x, y, z)).or_insert((0, BlockId::AIR));
                if key > entry.0 {
                    *entry = (key, block);
                }
            });
            cells
        };
        assert_eq!(drawn(Within::ALL), reference, "{:?}", shape.anchor);
        let chunks: BTreeSet<ChunkPos> = reference
            .keys()
            .map(|&(x, y, z)| BlockPos::new(x, y, z).chunk())
            .collect();
        for pos in chunks {
            let origin = BlockPos::new(pos.x * 32, pos.y * 32, pos.z * 32);
            let inside: BTreeMap<_, _> = reference
                .iter()
                .filter(|&(&(x, y, z), _)| BlockPos::new(x, y, z).chunk() == pos)
                .map(|(&cell, &value)| (cell, value))
                .collect();
            assert_eq!(
                drawn(Within::chunk(origin.x, origin.y, origin.z)),
                inside,
                "{:?} in {pos:?}",
                shape.anchor
            );
        }
    }
}

#[test]
fn a_unit_is_below_one_and_a_root_rounds_up() {
    assert_eq!(unit(0), 0.0);
    assert!(unit(u64::MAX) < 1.0);
    assert_eq!(
        (0..=10).map(ceil_sqrt).collect::<Vec<_>>(),
        [0, 1, 2, 2, 2, 3, 3, 3, 3, 3, 4]
    );
    assert_eq!(
        ceil_sqrt(u64::from(u32::MAX) * u64::from(u32::MAX)),
        u64::from(u32::MAX)
    );
    // A quarter turn counter-clockwise from above: north to west, west to south.
    assert_eq!(turned([0, 3, -1], 1), [-1, 3, 0]);
    assert_eq!(turned([-1, 3, 0], 1), [0, 3, 1]);
    assert_eq!(turned([2, 1, 5], 4), [2, 1, 5]);
}

/// A thick stem (forests stage F3): its cells of area `widen` or more take the 2×2 column they
/// start, at radius 8, unless a higher feature's raw stem would touch it; a lower one changes
/// nothing.
#[test]
fn a_thick_stem_takes_its_two_by_two_column() {
    let generator = trees(16);
    let features = generator.features.as_ref().unwrap();
    let thick = Anchor {
        x: 0,
        y: 10,
        z: 0,
        kind: 4,
        class: 0,
        program: 0,
        turns: 0,
        reach: 14,
        hash: 7,
    };
    let cells = features.program_cells(&thick);
    let drawn = |higher: &dyn Fn([i32; 3]) -> Option<(u64, i32, i32)>| {
        let shape = features.shape(&thick, &cells, higher).unwrap();
        shape
            .stem
            .iter()
            .copied()
            .collect::<BTreeMap<[i32; 3], u8>>()
    };
    let free = drawn(&|_| None);
    for at in [[0, 10, 0], [1, 10, 0], [0, 10, 1], [1, 10, 1]] {
        assert_eq!(free.get(&at), Some(&8), "{at:?}");
    }
    // A higher stem beside the column's south-east cell: the base stays one wide.
    let blocked = drawn(&|at| (at == [2, 10, 1]).then_some((u64::MAX, 0, 0)));
    assert!(!blocked.contains_key(&[1, 10, 1]) && blocked.contains_key(&[0, 10, 0]));
    // The raw stem holds the column wherever the unpruned stem could widen.
    let raw: BTreeSet<[i32; 3]> = features.raw_stem(&thick).into_iter().collect();
    assert!(raw.contains(&[1, 10, 1]));
}

/// Every 2×2 column of a region is whole in the generated world, each of its four cells a full
/// stem whatever chunk holds it, unless the terrain holds it (a feature writes only into air). (The grid keeps every anchor a block from its cell's sides,
/// so a stem's base never sits at x or z 31 of a chunk: its column stays in its chunk column.)
#[test]
fn every_thick_stem_is_whole_in_the_world() {
    let (generator, bare) = (trees(1024), terrain());
    let shapes = oracle_shapes(&generator, 0, 0, 2);
    let mut columns = 0;
    for shape in &shapes {
        let full: BTreeSet<[i32; 3]> = shape
            .stem
            .iter()
            .filter(|&&(_, r)| r == 8)
            .map(|&(at, _)| at)
            .collect();
        for at in &full {
            let column = [
                *at,
                [at[0] + 1, at[1], at[2]],
                [at[0], at[1], at[2] + 1],
                [at[0] + 1, at[1], at[2] + 1],
            ];
            if !column.iter().all(|cell| full.contains(cell)) {
                continue;
            }
            columns += 1;
            for cell in column {
                let (chunk, local) = BlockPos::new(cell[0], cell[1], cell[2]).split();
                // A feature writes only into air: on a slope a column's cell may stay ground.
                if bare.generate_chunk(chunk).get(local) != BlockId::AIR {
                    continue;
                }
                assert_eq!(
                    generator.generate_chunk(chunk).get(local),
                    branch(8),
                    "{cell:?}"
                );
            }
        }
    }
    assert!(columns > 0, "no 2×2 column in the region");
}
