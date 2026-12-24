//! Features across chunks: every chunk equals the slow oracle, whatever the order and the
//! caches, no two features touch, and the tops and early exits agree with what is generated.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{BlockPos, ChunkPos, ChunkStorage, LocalPos};

use super::{
    LEAVES, branch, is_stem, lifted_terrain, lifted_trees, oracle, oracle_shapes, sample_chunks,
    trees,
};
use crate::features::shapes::NEIGHBOURS;
use crate::features::*;

/// The heart of the design: every chunk equals the slow oracle (features drawn from the 5×5
/// chunk columns around, each yielding against the raw stems of the 7×7), on stems crossing
/// borders, features yielding to each other, covers meeting mountain slopes, and (the terrain
/// lifted so the plains' tops sit just under a chunk border) features rising into chunks above
/// every terrain top: the 3×3 draw, the pruning, the merge, the paste into air only and the
/// early exits, exact together.
#[test]
fn every_chunk_holds_exactly_the_features_that_reach_it() {
    // The plains' surface is near y 2 to 8: lifted by 22, their features rise past y 32.
    for lift in [0.0, 22.0] {
        let (generator, terrain) = (lifted_trees(lift), lifted_terrain(lift));
        let (mut stems, mut leaves) = (0, 0);
        // The oracle's features, drawn once per chunk column.
        let mut shapes: BTreeMap<(i32, i32), Vec<Shape>> = BTreeMap::new();
        for pos in sample_chunks() {
            let chunk = generator.generate_chunk(pos);
            let around = shapes
                .entry((pos.x, pos.z))
                .or_insert_with(|| oracle_shapes(&generator, pos.x, pos.z, 2));
            assert_eq!(
                chunk,
                oracle(&generator, &terrain, pos, around),
                "{pos:?} lifted {lift}"
            );
            for local in LocalPos::all() {
                match chunk.get(local) {
                    block if is_stem(block) => stems += 1,
                    LEAVES => leaves += 1,
                    _ => {}
                }
            }
        }
        assert!(
            stems > 100 && leaves > 1000,
            "{stems} stem cells, {leaves} leaves"
        );
    }
}

/// Features yield to each other: no stem cell of one touches or takes a stem cell of another
/// (the topology invariant between features), across chunk borders, while some did yield.
#[test]
fn no_two_features_touch() {
    let generator = trees(1024);
    let shapes = oracle_shapes(&generator, 0, -4, 3);
    let mut owner: BTreeMap<[i32; 3], (u64, i32, i32)> = BTreeMap::new();
    for shape in &shapes {
        for &(at, _) in shape.stem.iter() {
            // A 2×2 column may fall on a cell of its own stem: one feature, never two.
            let previous = owner.insert(at, shape.anchor.priority());
            assert!(
                previous.is_none_or(|p| p == shape.anchor.priority()),
                "{at:?} taken twice"
            );
        }
    }
    let mut pruned = 0;
    for shape in &shapes {
        let features = generator.features.as_ref().unwrap();
        let kept: BTreeSet<[i32; 3]> = shape.stem.iter().map(|&(at, _)| at).collect();
        pruned += features
            .program_cells(&shape.anchor)
            .iter()
            .filter(|at| !kept.contains(*at))
            .count();
        for &(at, _) in shape.stem.iter() {
            for d in NEIGHBOURS {
                let next = [at[0] + d[0], at[1] + d[1], at[2] + d[2]];
                if let Some(&other) = owner.get(&next) {
                    assert_eq!(
                        other,
                        shape.anchor.priority(),
                        "{at:?} touches another feature"
                    );
                }
            }
        }
    }
    assert!(pruned > 0, "no feature yielded");
}

/// Some sampled feature rises into a chunk above every terrain top of its chunk column, which
/// only the view's own top lets the early exit see.
#[test]
fn a_feature_rises_into_a_chunk_above_the_terrain() {
    let generator = lifted_trees(22.0);
    let above = sample_chunks().into_iter().any(|pos| {
        let columns = generator.column_data(pos);
        let y_min = pos.block(LocalPos::default()).y;
        y_min > columns.highest
            && !matches!(
                generator.generate_chunk(pos),
                ChunkStorage::Uniform(BlockId::AIR)
            )
    });
    assert!(above);
}

/// The bytes never depend on the order chunks are generated in, nor on the caches: one
/// generator walks the chunks in order with large caches, another backwards with caches of a
/// single chunk column (every anchor and view recomputed).
#[test]
fn generation_order_and_caches_never_change_a_chunk() {
    let chunks = sample_chunks();
    let forward = trees(1024);
    let expected: Vec<_> = chunks
        .iter()
        .map(|&pos| forward.generate_chunk(pos))
        .collect();
    let backward = trees(1);
    for (pos, expected) in chunks.iter().zip(&expected).rev() {
        assert_eq!(&backward.generate_chunk(*pos), expected, "{pos:?}");
    }
}

/// The merge is a maximum: pasting the features in reverse order gives the same chunk.
#[test]
fn the_order_features_are_pasted_in_never_matters() {
    let generator = trees(1024);
    let features = generator.features.as_ref().unwrap();
    let mut crowded = 0;
    for pos in sample_chunks() {
        let view = generator.feature_view(pos).unwrap();
        let origin = pos.block(LocalPos::default());
        let paste = |shapes: Box<[Shape]>| {
            let view = FeatureView {
                shapes,
                stacks: Box::default(),
                ground: view.ground.clone(),
                filled: view.filled.clone(),
                tops: view.tops.clone(),
                sky_tops: view.sky_tops.clone(),
                lowest: view.lowest,
                highest: view.highest,
            };
            let mut blocks = vec![BlockId::AIR; game_voxel::CHUNK_VOLUME];
            features.paste(&view, origin.x, origin.y, origin.z, &mut blocks);
            blocks
        };
        let reversed: Box<[Shape]> = view.shapes.iter().rev().cloned().collect();
        assert_eq!(paste(view.shapes.clone()), paste(reversed), "{pos:?}");
        crowded += usize::from(view.shapes.len() > 4);
    }
    assert!(crowded > 0, "no chunk column with overlapping features");
}

/// The tops the server's sky reads: in each column, the highest generated sky blocker (the
/// terrain or a stem cell of radius 8; thinner stems and covers let the sky through), and the
/// highest block of any kind.
#[test]
fn tops_are_the_highest_generated_blocker_and_block() {
    let generator = trees(1024);
    let mut raised = 0;
    // Each chunk generated once: a block column reads some twenty cells of the same.
    let mut chunks = BTreeMap::new();
    for (cx, cz) in [(0, 0), (-1, -1), (2, -2)] {
        let sky = generator.column_tops(cx, cz);
        let all = generator.feature_tops(cx, cz);
        for lz in 0..32 {
            for lx in 0..32 {
                let (x, z) = (cx * 32 + lx, cz * 32 + lz);
                let mut block = |y: i32| {
                    let (chunk, local) = BlockPos::new(x, y, z).split();
                    chunks
                        .entry(chunk)
                        .or_insert_with(|| generator.generate_chunk(chunk))
                        .get(local)
                };
                let i = (lx + 32 * lz) as usize;
                let terrain = generator.column(x, z).height;
                assert!(sky[i] >= terrain && all[i] >= sky[i], "({x}, {z})");
                // Every block above `all` is air; `all` itself is not.
                assert_ne!(block(all[i]), BlockId::AIR, "({x}, {z})");
                assert!((all[i] + 1..all[i] + 20).all(|y| block(y) == BlockId::AIR));
                // Between the sky top and the top, nothing that blocks the sky.
                assert!(
                    (sky[i] + 1..=all[i])
                        .all(|y| block(y) != branch(8) && !matches!(block(y), BlockId(1..=5))),
                    "({x}, {z})"
                );
                if sky[i] > terrain {
                    assert_eq!(block(sky[i]), branch(8), "({x}, {z})");
                    raised += 1;
                }
            }
        }
    }
    assert!(raised > 10, "{raised} columns raised by full stems");
}

/// The early exits never drop a feature: every uniform chunk they return is the full fill.
#[test]
fn early_exits_keep_every_feature() {
    let generator = trees(1024);
    for (cx, cz) in [(0, 0), (-1, -1), (2, -2)] {
        let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
        let view = generator.feature_view(ChunkPos::new(cx, 0, cz));
        for cy in -6..6 {
            let pos = ChunkPos::new(cx, cy, cz);
            assert_eq!(
                generator.generate_chunk(pos),
                generator
                    .fill_chunk(pos, &columns, view.as_deref(), None)
                    .blocks,
                "{pos:?}"
            );
        }
    }
}

/// Review of T5: a feature anchored on a high neighbouring chunk column reaches over this one
/// far above this one's own terrain. The per-column air exit must see it (the 3×3 tops, not
/// this column's alone): on mountain cliffs, every chunk equals its full fill.
#[test]
fn a_feature_from_a_higher_neighbour_column_is_never_cut() {
    let generator = trees(1024);
    for (cx, cz) in [
        (-15, -40),
        (-27, -39),
        (-26, -38),
        (17, -40),
        (3, -9),
        (3, -8),
    ] {
        let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
        let view = generator.feature_view(ChunkPos::new(cx, 0, cz));
        for cy in -1..=5 {
            let pos = ChunkPos::new(cx, cy, cz);
            assert_eq!(
                generator.generate_chunk(pos),
                generator
                    .fill_chunk(pos, &columns, view.as_deref(), None)
                    .blocks,
                "{pos:?}"
            );
        }
    }
}
