//! Surface rules in the world: the same answer in a chunk, for a column alone and in a far tile,
//! across chunk borders, and nothing changed where no rule applies.

use game_content::worldgen::{FragmentSource, SurfaceRule, WorldgenSettings, merge_worldgen};
use game_voxel::{BlockPos, ChunkPos, TILE_SAMPLES, far::TileKey};

use crate::column::NearestCourses;
use crate::tests::{registry, settings};
use crate::{TilePath, WorldGenerator};

const SEED: u64 = 42;

/// A rule covering everything with sand, but for what `change` narrows.
fn rule(name: &str, change: impl FnOnce(&mut SurfaceRule)) -> SurfaceRule {
    let mut rule = SurfaceRule {
        name: name.to_owned(),
        priority: 0,
        biomes: Vec::new(),
        height: None,
        offset: None,
        slope: None,
        course: None,
        mask: None,
        top: settings().biomes[1].top.clone(),
        filler: None,
        layers: Vec::new(),
    };
    change(&mut rule);
    rule
}

fn generator(rules: Vec<SurfaceRule>) -> WorldGenerator {
    let settings = WorldgenSettings {
        surface: rules,
        ..settings()
    };
    WorldGenerator::new(SEED, &settings, &registry()).unwrap()
}

/// The slope from the heights the generator itself announces, floored to blocks: within one of
/// the rule's own, which reads them unfloored.
fn slope(generator: &WorldGenerator, x: i32, z: i32) -> i32 {
    let at = |x: i32, z: i32| generator.estimate(x, z).surface;
    let (across, along) = (at(x + 1, z) - at(x - 1, z), at(x, z + 1) - at(x, z - 1));
    across.abs().max(along.abs())
}

/// Two chunk columns side by side, steep and flat, over a wide area.
fn steep_rules() -> Vec<SurfaceRule> {
    vec![
        rule("t:steep", |r| r.slope = Some((1.0, 1024.0))),
        rule("t:wavering", |r| {
            r.height = Some((20, 60));
            r.offset = Some("core:detail".to_owned());
            r.mask = Some("core:erosion".to_owned());
        }),
    ]
}

#[test]
fn a_column_alone_is_its_chunks_even_at_the_border() {
    let chunks = generator(steep_rules());
    let mut picked = [0_usize; 3];
    for (cx, cz) in [(0, 0), (-7, 3), (40, -25), (-120, 90), (200, 200)] {
        for lz in 0..32 {
            for lx in 0..32 {
                let (x, z) = (cx * 32 + lx, cz * 32 + lz);
                let column = chunks.column(x, z);
                assert_eq!(chunks.sampler.exact_column(x, z), column, "({x}, {z})");
                picked[column.rule.map_or(0, |rule| usize::from(rule) + 1)] += 1;
            }
        }
    }
    assert!(
        picked.iter().all(|&n| n > 0),
        "{picked:?}: a case is never met"
    );
}

/// The beds and the banks take their rules, the same in a chunk and for a column alone.
#[test]
fn a_course_rule_covers_its_bed_and_its_banks_alone() {
    let (land, middles) = crate::courses::tests::wide();
    let settings = WorldgenSettings {
        surface: vec![
            rule("t:bed", |r| r.course = Some((-32.0, 0.0))),
            rule("t:bank", |r| r.course = Some((0.0, 3.0))),
        ],
        ..land
    };
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    let asked: Vec<_> = game_content::worldgen::surface_order(&settings.surface)
        .into_iter()
        .collect();
    let mut picked = [0_usize; 3];
    for &(x, z) in middles.iter().take(20) {
        let mut near = NearestCourses::new(&generator.sampler, 0.0);
        for (x, z) in (x - 20..x + 20).flat_map(|x| (z - 20..z + 20).map(move |z| (x, z))) {
            let column = generator.column(x, z);
            let alone = generator.sampler.covered(
                (x, z),
                column.height,
                column.biome,
                column.climate,
                near.around(x, z),
                None,
            );
            assert_eq!(alone.rule, column.rule, "({x}, {z})");
            let rule = column
                .rule
                .map(|rule| asked[usize::from(rule)].name.as_str());
            let edge = near.around(x, z).map(|l| l.land(x, z, 0.0, 0.0).edge);
            let expected = match edge {
                Some(edge) if edge < 0.0 => Some("t:bed"),
                Some(edge) if edge <= 3.0 => Some("t:bank"),
                _ => None,
            };
            assert_eq!(rule, expected, "({x}, {z}) {edge:?}");
            // Where a course is shown wider than it is, its bed is too, and it is as high.
            let shown = generator.sampler.covered(
                (x, z),
                column.height,
                column.biome,
                column.climate,
                near.around(x, z),
                Some(77),
            );
            let bed = shown
                .rule
                .map(|rule| asked[usize::from(rule)].name.as_str());
            assert_eq!((bed, shown.level), (Some("t:bed"), 77), "({x}, {z})");
            assert!(!column.course || rule == Some("t:bed"), "({x}, {z})");
            picked[column.rule.map_or(0, |rule| usize::from(rule) + 1)] += 1;
        }
    }
    assert!(picked.iter().all(|&n| n > 100), "{picked:?}");
}

#[test]
fn a_slope_rule_covers_the_steep_land_alone() {
    let steep = generator(vec![rule("t:steep", |r| r.slope = Some((2.0, 1024.0)))]);
    let (mut covered, mut bare) = (0, 0);
    for i in 0..4000 {
        let (x, z) = (i * 37 - 60_000 / 2, i * -23 + 11_000);
        let rise = slope(&steep, x, z);
        match steep.column(x, z).rule {
            Some(_) => {
                covered += 1;
                assert!(rise >= 3, "({x}, {z}) rises {rise} over two blocks");
            }
            None => {
                bare += 1;
                assert!(rise <= 5, "({x}, {z}) rises {rise} over two blocks");
            }
        }
    }
    assert!(covered > 20 && bare > 20, "{covered} covered, {bare} bare");
}

/// The first rule that applies wins, its blocks are written, and the filler it leaves out is
/// the biome's.
#[test]
fn a_rule_writes_its_blocks_over_the_biomes() {
    let filler = settings().default_block;
    let id = |name: &str| registry().id_of(name).unwrap();
    let plain = generator(Vec::new());
    let ruled = generator(vec![
        rule("t:high", |r| r.height = Some((30, 511))),
        rule("t:highest", |r| {
            r.priority = 1;
            r.height = Some((60, 511));
            r.filler = Some(filler.clone());
        }),
    ]);
    let sand = id(&settings().biomes[1].top);
    let mut seen = [false; 3];
    for i in 0..3000 {
        // Inside the world.
        let (x, z) = (i * 19 - 29_000, i * 21 - 31_000);
        let (before, after) = (plain.column(x, z), ruled.column(x, z));
        assert_eq!(before.height, after.height);
        let expected = match after.height {
            60.. => (0, sand, id(&filler)),
            30.. => (1, sand, plain.layers(&before).1),
            _ => {
                assert_eq!(
                    (after.rule, ruled.layers(&after)),
                    (None, plain.layers(&before))
                );
                seen[2] = true;
                continue;
            }
        };
        seen[usize::from(expected.0 == 1)] = true;
        assert_eq!(after.rule, Some(expected.0));
        assert_eq!(ruled.layers(&after), (expected.1, expected.2));
        // And in the world.
        let (chunk, local) = BlockPos::new(x, after.height, z).split();
        if i % 100 == 0 {
            assert_eq!(ruled.generate_chunk(chunk).get(local), sand);
        }
    }
    assert_eq!(seen, [true; 3]);
}

/// Two packs' rules over the same land: the same world whatever their load order.
#[test]
fn two_packs_cover_the_land_alike_in_either_order() {
    let cap = r#"(surface: [
        (name: "peaks:cap", priority: 5, height: Some((40, 511)), slope: Some((0, 1.5)),
         top: "mossholm_survival:sand", filler: Some("mossholm_survival:dirt")),
    ])"#;
    let cliffs = r#"(surface: [
        (name: "cliffs:bare", priority: 5, slope: Some((1, 1024)),
         top: "mossholm_survival:stone", filler: Some("mossholm_survival:stone")),
    ])"#;
    let source = |pack, file, text| FragmentSource { pack, file, text };
    let peaks = source("peaks", "peaks/world/worldgen/cap.ron", cap);
    let bare = source("cliffs", "cliffs/world/worldgen/bare.ron", cliffs);
    let world = |fragments: &[FragmentSource<'_>]| {
        let merged = merge_worldgen(&settings(), fragments, &registry()).unwrap();
        WorldGenerator::new(SEED, &merged, &registry()).unwrap()
    };
    let (one, other) = (world(&[peaks, bare]), world(&[bare, peaks]));
    let mut ruled = [false; 2];
    for chunk in (-6..6).flat_map(|x| (-6..6).map(move |z| (x * 37, z * 41))) {
        let columns = one.sampler.chunk_column(chunk.0, chunk.1);
        for rule in columns.columns.iter().filter_map(|column| column.rule) {
            ruled[usize::from(rule)] = true;
        }
        let top = columns.columns[0].height.div_euclid(32);
        let pos = ChunkPos::new(chunk.0, top, chunk.1);
        assert_eq!(
            one.generate_chunk(pos),
            other.generate_chunk(pos),
            "{pos:?}"
        );
    }
    assert_eq!(ruled, [true; 2], "each pack's rule covers something");
}

/// The far view draws the line where the land has it.
#[test]
fn a_far_tile_shows_the_rules() {
    let ruled = generator(vec![rule("t:high", |r| r.height = Some((30, 511)))]);
    let sand = registry().id_of(&settings().biomes[1].top).unwrap();
    let mut high = 0;
    for tile in [(0, 0), (3, -2), (-5, 4)] {
        let key = TileKey::new(3, tile.0, tile.1).unwrap();
        let tops = ruled.surface_tile(key, TilePath::Estimated);
        for (sx, sz) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
            let top = tops.get(sx, sz);
            if top.height >= 30 {
                high += 1;
                assert_eq!(top.block, sand);
            }
        }
    }
    assert!(high > 0);
}
