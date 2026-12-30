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

/// The exact path is the generated world's surface: each sample's highest non-air block (a thin
/// stem as its cover) and its height, found by scanning the generated chunks down from the world's top.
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
                let block = generator.features.as_ref().unwrap().as_shown(block);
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

/// What the exact path tells under a top is what the generated chunks hold there: a run of blocks,
/// then air, and the ground lower down; and where it tells nothing, no air lies between the top and the ground.
#[test]
fn an_exact_tile_tells_the_ground_under_what_hangs() {
    let generator = generator();
    let scan = WorldGenerator::new(SEED, &settings(), &registry()).unwrap();
    let mut chunks = BTreeMap::new();
    let (mut hanging, mut standing) = (0, 0);
    for (x, z) in [(0, 0), (-3, 2), (3, 0), (0, -3)] {
        let key = TileKey::new(1, x, z).unwrap();
        let tile = generator.surface_tile(key, TilePath::Exact);
        for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
            let (x, z) = key.sample_column(sx, sz);
            let mut block = |y: i32| {
                let (chunk, local) = BlockPos::new(x, y, z).split();
                let generated = || scan.generate_chunk(chunk);
                chunks.entry(chunk).or_insert_with(generated).get(local)
            };
            let top = tile.get(sx, sz);
            let high = i32::from(top.height);
            let Some((lowest, ground)) = tile.under(sx, sz).ground(top) else {
                let terrain = scan.column(x, z).height;
                if !scan.breached(x, z) {
                    assert!(
                        (terrain..=high).all(|y| block(y) != BlockId::AIR),
                        "({x}, {z})"
                    );
                }
                standing += i32::from(high > terrain);
                continue;
            };
            let floor = i32::from(ground.height);
            assert_eq!(floor, scan.column(x, z).height, "({x}, {z})");
            assert!(
                (lowest..=high).all(|y| block(y) != BlockId::AIR),
                "({x}, {z})"
            );
            assert_eq!(block(lowest - 1), BlockId::AIR, "({x}, {z})");
            assert_eq!(block(floor), ground.block, "({x}, {z})");
            hanging += 1;
        }
    }
    println!("{hanging} hanging, {standing} standing");
    assert!(hanging > 100, "a tile with trees: {hanging}");
}

/// The estimated path's ground stays near the terrain's real top (`Column::height`) at every
/// level, and reads no chunk column: in a world where nothing stands.
#[test]
fn the_estimated_tile_stays_near_the_terrain_and_samples_no_column() {
    let mut bare = settings();
    bare.features = game_content::worldgen::FeatureSettings::default();
    let generator = WorldGenerator::new(SEED, &bare, &registry()).unwrap();
    let terrain = WorldGenerator::new(SEED, &bare, &registry()).unwrap();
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

/// Made in parts, a tile is the same, and its features are all drawn before its end.
#[test]
fn a_tile_prepared_in_parts_is_the_same() {
    let key = TileKey::new(1, 1, -1).unwrap();
    let (whole, parts) = (generator(), generator());
    let count = (0..).take_while(|&part| parts.prepare_exact_tile(key, part));
    // The chunk columns the features reach it from, then its own.
    assert_eq!(count.count(), 16 + 4);
    let before = parts.work();
    let tile = parts.surface_tile(key, TilePath::Exact);
    assert_eq!(tile, whole.surface_tile(key, TilePath::Exact));
    let after = parts.work();
    assert!(before.feature_views > 0);
    assert_eq!(before.feature_views, after.feature_views);
    assert_eq!(before.feature_anchor_draws, after.feature_anchor_draws);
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

/// The estimated path shows the features the world has: about as many samples of a tile stand under
/// one, mostly the same ones, as high as the exact path has them; it reads no chunk column for it.
#[test]
fn an_estimated_tile_shows_the_features_of_the_exact_one() {
    let generator = generator();
    let registry = registry();
    let feature = |top: Top| {
        let name = registry.name(top.block).unwrap_or_default();
        name.contains("oak_leaves") || name.contains("oak_branch")
    };
    let (mut exact_under, mut far_under, mut both, mut apart) = (0, 0, 0, 0);
    for (x, z) in (-4..4).flat_map(|z| (-4..4).map(move |x| (3 * x, 3 * z))) {
        let key = TileKey::new(1, x, z).unwrap();
        let before = generator.work();
        let far = generator.surface_tile(key, TilePath::Estimated);
        assert_eq!(generator.work().column_samples, before.column_samples);
        let exact = generator.surface_tile(key, TilePath::Exact);
        for (near, far) in exact.tops().iter().zip(far.tops()) {
            exact_under += i32::from(feature(*near));
            far_under += i32::from(feature(*far));
            if feature(*near) && feature(*far) {
                both += 1;
                apart += (i32::from(near.height) - i32::from(far.height)).abs();
            }
        }
    }
    println!("{exact_under} exact, {far_under} estimated, {both} both, {apart} blocks apart");
    assert!(exact_under > 1_000, "a tile with trees: {exact_under}");
    assert!((far_under - exact_under).abs() * 10 < exact_under);
    assert!(both * 10 > exact_under * 8);
    assert!(apart < 2 * both);
}

/// A block column shows the same whatever the level that samples it, so nothing moves where two
/// levels meet nor when one takes the other's place.
#[test]
fn levels_agree_on_the_columns_they_share() {
    let generator = generator();
    let fine = generator.surface_tile(TileKey::new(2, 0, 0).unwrap(), TilePath::Estimated);
    for level in [3_u8, 4] {
        let coarse =
            generator.surface_tile(TileKey::new(level, 0, 0).unwrap(), TilePath::Estimated);
        let step = 1 << (level - 2);
        for (sx, sz) in
            (0..TILE_SAMPLES / step).flat_map(|z| (0..TILE_SAMPLES / step).map(move |x| (x, z)))
        {
            assert_eq!(
                coarse.get(sx, sz),
                fine.get(sx * step, sz * step),
                "level {level}: {sx}, {sz}"
            );
        }
    }
}

/// The exact path reads features and fluids without the chunks they are in: the tile is the one the
/// generated chunks give, over trees, seas, courses, shores and cave entrances.
#[test]
fn reading_no_chunk_gives_the_same_tile() {
    let shipped = {
        let registry = game_content::test_support::shipped_registry();
        let settings = game_content::worldgen::load_worldgen(
            include_str!("../../../../content/mossholm_survival/world/worldgen.ron"),
            &registry,
        )
        .unwrap();
        let fluids = game_content::test_support::shipped_fluids();
        WorldGenerator::with_fluids(SEED, &settings, &registry, &fluids).unwrap()
    };
    let (wide, middles) = crate::courses::tests::wide();
    let wide = WorldGenerator::new(SEED, &wide, &crate::tests::registry()).unwrap();
    let side = 2 * TILE_SAMPLES as i32;
    let spread = |step: i32| -> Vec<(i32, i32)> {
        let line = move || (-3..=3).map(move |i| i * step);
        line().flat_map(|z| line().map(move |x| (x, z))).collect()
    };
    let beside: Vec<_> = middles
        .iter()
        .take(12)
        .map(|&(x, z)| (x.div_euclid(side), z.div_euclid(side)))
        .collect();
    let (mut wet, mut hanging, mut breached, mut flowing) = (0, 0, 0, 0);
    for (name, generator, tiles) in [
        ("frozen", &generator(), spread(3)),
        ("courses", &wide, beside),
        // Far apart: its seas, its rivers and its mountains.
        ("shipped", &shipped, spread(131)),
        ("shipped, near", &shipped, spread(1)),
    ] {
        for (x, z) in tiles {
            let key = TileKey::new(1, x, z).unwrap();
            let tile = generator.exact_tile_from(key, false);
            let scanned = generator.exact_tile_from(key, true);
            for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
                let (x, z) = key.sample_column(sx, sz);
                let (top, under) = (tile.get(sx, sz), tile.under(sx, sz));
                assert_eq!(
                    (top, under),
                    (scanned.get(sx, sz), scanned.under(sx, sz)),
                    "{name}: ({x}, {z})"
                );
                let column = generator.column(x, z);
                hanging += usize::from(under.ground(top).is_some());
                breached += usize::from(generator.breached(x, z));
                let held = generator.holds_fluid(column.course) && column.height < column.level;
                wet += usize::from(held && !column.course);
                flowing += usize::from(held && column.course);
            }
        }
    }
    println!("{wet} in a sea, {flowing} on a course, {hanging} hanging, {breached} breached");
    assert!(wet > 0 && flowing > 0 && hanging > 0 && breached > 0);
}
