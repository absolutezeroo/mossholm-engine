use std::collections::BTreeMap;

use game_content::worldgen::WorldgenSettings;
use game_voxel::{BlockFlags, BlockId, BlockRegistry, WORLD_MAX_Y, registry::BlockDef};

use super::*;

const SEED: u64 = 42;

/// The third frozen file: terrain, trees and every cave kind.
fn settings() -> WorldgenSettings {
    game_content::worldgen::parse_worldgen(include_str!("../../tests/data/worldgen_caves.ron"))
        .unwrap()
}

fn registry() -> BlockRegistry {
    let defs = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        "mossholm_survival:oak_log",
        "mossholm_survival:oak_leaves",
        "mossholm_survival:test_spike[half=bottom]",
        "mossholm_survival:test_spike[half=top]",
        "mossholm_survival:oak_branch[radius=1]",
        "mossholm_survival:oak_branch[radius=2]",
        "mossholm_survival:oak_branch[radius=3]",
        "mossholm_survival:oak_branch[radius=4]",
        "mossholm_survival:oak_branch[radius=5]",
        "mossholm_survival:oak_branch[radius=6]",
        "mossholm_survival:oak_branch[radius=7]",
        "mossholm_survival:oak_branch[radius=8]",
    ]
    .iter()
    .map(|name| BlockDef {
        name: (*name).to_owned(),
        flags: if *name == "mossholm:air" {
            BlockFlags::default()
        } else {
            BlockFlags::SOLID.union(BlockFlags::OPAQUE)
        },
        color: [0; 3],
    })
    .collect();
    BlockRegistry::new(defs).unwrap()
}

fn generator() -> WorldGenerator {
    WorldGenerator::new(SEED, &settings(), &registry()).unwrap()
}

/// The exact path is the generated world's surface: each sample's highest non-air block and
/// its height, found by scanning the generated chunks down from the world's top.
#[test]
fn the_exact_tile_is_the_generated_worlds_surface() {
    let generator = generator();
    let scan = WorldGenerator::new(SEED, &settings(), &registry()).unwrap();
    let mut chunks = BTreeMap::new();
    for key in [TileKey::new(1, 0, 0), TileKey::new(1, -3, 2)] {
        let key = key.unwrap();
        let tile = generator.surface_tile(key, TilePath::Exact);
        for sz in 0..TILE_SAMPLES {
            for sx in 0..TILE_SAMPLES {
                let (x, z) = key.sample_column(sx, sz);
                let found = (game_voxel::WORLD_MIN_Y..WORLD_MAX_Y).rev().find_map(|y| {
                    let (chunk, local) = BlockPos::new(x, y, z).split();
                    let block = chunks
                        .entry(chunk)
                        .or_insert_with(|| scan.generate_chunk(chunk))
                        .get(local);
                    (block != BlockId::AIR).then_some((y, block))
                });
                let (y, block) = found.unwrap();
                assert_eq!(
                    tile.get(sx, sz),
                    Top {
                        height: i16::try_from(y).unwrap(),
                        block
                    },
                    "{key:?} sample {sx}, {sz}"
                );
            }
        }
    }
}

/// The estimated path stays near the terrain's real top (`Column::height`, features left out)
/// at every level, and reads no chunk column.
#[test]
fn the_estimated_tile_stays_near_the_terrain_and_samples_no_column() {
    let generator = generator();
    let terrain = WorldGenerator::new(SEED, &settings(), &registry()).unwrap();
    for level in 1..=4 {
        let key = TileKey::new(level, -1, 1).unwrap();
        let before = generator.work();
        let tile = generator.surface_tile(key, TilePath::Estimated);
        let after = generator.work();
        assert_eq!(after.column_samples, before.column_samples, "level {level}");
        assert_eq!(after.tile_estimates - before.tile_estimates, 1024);
        let mut total = 0;
        let mut worst = 0;
        for sz in 0..TILE_SAMPLES {
            for sx in 0..TILE_SAMPLES {
                let (x, z) = key.sample_column(sx, sz);
                let error =
                    (i32::from(tile.get(sx, sz).height) - terrain.column(x, z).height).abs();
                total += error;
                worst = worst.max(error);
                assert_ne!(tile.get(sx, sz).block, BlockId::AIR);
            }
        }
        let mean = f64::from(total) / 1024.0;
        assert!(mean <= 2.0, "level {level}: mean error {mean}");
        assert!(worst <= 32, "level {level}: worst error {worst}");
    }
}

/// A tile is the same whatever was built before it: no cache changes a sample.
#[test]
fn tiles_do_not_depend_on_what_was_built_before() {
    let key = TileKey::new(2, 1, -1).unwrap();
    let fresh = generator();
    let warm = generator();
    let _ = warm.surface_tile(TileKey::new(2, 0, 0).unwrap(), TilePath::Exact);
    let _ = warm.generate_chunk(ChunkPos::new(4, 0, -4));
    for path in [TilePath::Exact, TilePath::Estimated] {
        assert_eq!(
            fresh.surface_tile(key, path),
            warm.surface_tile(key, path),
            "{path:?}"
        );
    }
}

/// A tile of 16 blocks per sample widens the courses it reads: a narrow one would blink.
#[test]
fn an_estimated_tile_widens_the_courses() {
    let (settings, middles) = crate::courses::tests::wide();
    let generator = WorldGenerator::new(SEED, &settings, &crate::tests::registry()).unwrap();
    let mut widened = 0;
    for &(x, z) in middles.iter().take(12) {
        let side = 16 * TILE_SAMPLES as i32;
        let key = TileKey::new(4, x.div_euclid(side), z.div_euclid(side)).unwrap();
        let tile = generator.surface_tile(key, TilePath::Estimated);
        for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
            let (x, z) = key.sample_column(sx, sz);
            let shown = generator.sampler.estimate_shown(x, z, 8.0);
            assert_eq!(
                i32::from(tile.get(sx, sz).height),
                shown.surface,
                "({x}, {z})"
            );
            widened += usize::from(shown.course_level != generator.estimate(x, z).course_level);
        }
    }
    assert!(widened > 20, "{widened}");
}
