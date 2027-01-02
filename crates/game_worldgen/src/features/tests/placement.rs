//! Where features stand: on their ground, below the ceiling, dithered along a biome border,
//! weighted by the climate, or lifted on roots along the shore.

use game_content::worldgen::{GrowthKit, RootKit, WorldgenSettings};
use game_voxel::{BlockPos, ChunkPos};

use super::{
    KIT, SEED, dense_section, is_stem, library, oracle, oracle_shapes, registry, sample_chunks,
    settings_with, terrain, trees,
};
use crate::WorldGenerator;
use crate::column::Column;
use crate::features::shapes::Within;
use crate::features::*;

/// A feature stands on the placement's ground, at its column's top, on gentle ground, and
/// never on the shore band; its stem starts at its anchor unless it yielded there.
#[test]
fn features_stand_on_their_ground_on_gentle_slopes() {
    let generator = trees(1024);
    let features = generator.features.as_ref().unwrap();
    let (mut seen, mut stems) = (0, 0);
    for (cx, cz) in [
        (0, 0),
        (-1, 0),
        (0, -1),
        (-1, -1),
        (1, 1),
        (2, -2),
        (5, 3),
        (3, -9),
    ] {
        for tree in features.anchors(SEED, cx, cz, &generator).iter() {
            let column = generator.column(tree.x, tree.z);
            assert_eq!(tree.y, column.height + 1);
            assert!(column.height > generator.sea_level + 1, "{tree:?}");
            let block = |y: i32| {
                let (chunk, local) = BlockPos::new(tree.x, y, tree.z).split();
                generator.generate_chunk(chunk).get(local)
            };
            // On the mountains' stone, any slope; on the plains' grass, gentle.
            let (ground, slope) = if column.biome == Biome(2) {
                (BlockId(1), 16)
            } else {
                (BlockId(3), 2)
            };
            assert_eq!(block(tree.y - 1), ground, "{tree:?} stands on its ground");
            stems += usize::from(is_stem(block(tree.y)));
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = generator.column(tree.x + dx, tree.z + dz).height;
                assert!((n - column.height).abs() <= slope, "{tree:?}");
            }
            seen += 1;
        }
    }
    assert!(
        seen > 20 && stems * 2 > seen,
        "{seen} features, {stems} with a stem"
    );
}

/// Settings without placements resolve to no features: the generator is the terrain alone.
#[test]
fn kinds_without_a_placement_place_nothing() {
    let mut settings = settings_with(&dense_section(), 0.0);
    settings.features.placements.clear();
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    assert!(generator.features.is_none());
    for pos in sample_chunks() {
        assert_eq!(generator.generate_chunk(pos), terrain().generate_chunk(pos));
    }
}

/// A feature that would reach past the world's ceiling is refused when the generator is
/// built, where the same terrain without features is accepted.
#[test]
fn features_past_the_ceiling_are_refused() {
    let mut settings = settings_with(&dense_section(), 0.0);
    // The frozen terrain reaches y 146 at most; lift it to 5 below the ceiling, where the
    // tallest feature (anchor + 12) would pass it.
    for point in crate::tests::base_points(&mut settings) {
        point.y += (game_voxel::WORLD_MAX_Y - 5 - 146) as f32;
    }
    let Err(WorldGenError::Invalid(errors)) = WorldGenerator::new(SEED, &settings, &registry())
    else {
        panic!("features past the ceiling were taken");
    };
    assert!(
        matches!(errors[..], [ContentError::LandOutOfWorld { .. }]),
        "{errors:?}"
    );
    settings.features = game_content::worldgen::FeatureSettings::default();
    assert!(WorldGenerator::new(SEED, &settings, &registry()).is_ok());
}

/// A flat world for the rules of placement, read through `Surface`: the frozen file's biome 0 west
/// of x = 0 and biome 1 east of it, the temperature `x / 100`, every column at height 10 on
/// grass, nothing breached.
struct Stripes;

impl Surface for Stripes {
    fn land_biome(&self, x: i32, _: i32) -> Biome {
        Biome(u8::from(x >= 0))
    }

    fn biome(&self, x: i32, z: i32) -> Biome {
        self.land_biome(x, z)
    }

    fn climate(&self, x: i32, _: i32) -> crate::climate::Climate {
        crate::climate::Climate {
            erosion: 0.0,
            temperature: x as f32 / 100.0,
            humidity: 0.0,
        }
    }

    fn column(&self, x: i32, z: i32) -> Column {
        Column {
            height: 10,
            biome: self.biome(x, z),
            climate: self.climate(x, z),
            rule: None,
            level: 0,
            course: false,
        }
    }

    fn surface_block(&self, _: &Column, _: i32, _: i32) -> BlockId {
        BlockId(3)
    }

    fn breached(&self, _: i32, _: i32) -> bool {
        false
    }
}

/// Features from a one-placement section on the frozen file's second biome (east of x = 0 in
/// [`Stripes`]): two kinds of one small program, with `extra` written into the placement and
/// `kinds` as its kinds.
fn striped(kinds: &str, extra: &str) -> Features {
    let settings = striped_settings(kinds, extra);
    Features::new(
        SEED,
        &settings.features,
        &settings.biomes,
        true,
        &[],
        &registry(),
    )
    .unwrap()
    .unwrap()
}

fn striped_settings(kinds: &str, extra: &str) -> WorldgenSettings {
    let settings = settings_with(
        &format!(
            r#"
    features: (
        programs: {{ "test:stub": [["u"]] }},
        kinds: [
            (name: "test:east", programs: "test:stub", stem: "test:branch", taper: 1, limb_radius: 7),
            (name: "test:west", programs: "test:stub", stem: "test:branch", taper: 1, limb_radius: 7),
        ],
        placements: [
            (
                biome: "core:desert",
                salt: "test:striped",
                cell: 4,
                spread: 1,
                chance: 1.0,
                groves: None,
                max_slope: 16,
                ground: ["mossholm_survival:grass_block"],
                kinds: [{kinds}],
                {extra}
            ),
        ],
    ),
"#
        ),
        0.0,
    );
    assert_eq!(settings.biomes[1].name, "core:desert");
    settings
}

/// Every anchor `features` draws in chunk columns x -3 to 2, z -2 to 2, with its kind's name.
fn striped_anchors(features: &Features) -> Vec<(i32, &'static str)> {
    let names: [&'static str; 2] = ["test:east", "test:west"];
    (-3..=2)
        .flat_map(|cx| {
            (-2..=2).flat_map(move |cz| features.anchors(SEED, cx, cz, &Stripes).into_vec())
        })
        .map(|anchor| (anchor.x, names[usize::from(anchor.kind)]))
        .collect()
}

/// Dithering: without it, features stop at the border (x = 0); with it they cross
/// it by at most the dither, both ways, and no farther.
#[test]
fn dithered_features_interleave_along_a_border_and_no_farther() {
    let plain = striped_anchors(&striped("(kind: \"test:east\", weight: 1)", ""));
    assert!(plain.iter().all(|&(x, _)| x >= 0));
    assert!(plain.len() > 50, "{} anchors", plain.len());
    let dithered = striped_anchors(&striped("(kind: \"test:east\", weight: 1)", "dither: 8,"));
    assert!(dithered.iter().all(|&(x, _)| x >= -8), "{dithered:?}");
    assert!(dithered.iter().any(|&(x, _)| x < 0), "some cross west");
    assert!(
        (0..8).any(|x| !dithered.iter().any(|&(at, _)| at == x))
            || dithered
                .iter()
                .filter(|&&(x, _)| (0..8).contains(&x))
                .count()
                < plain.iter().filter(|&&(x, _)| (0..8).contains(&x)).count(),
        "some near the border read the west and stay away"
    );
    // Deep inside, dithering changes nothing.
    let deep = |anchors: &[(i32, &str)]| -> Vec<(i32, String)> {
        anchors
            .iter()
            .filter(|&&(x, _)| x >= 16)
            .map(|&(x, kind)| (x, kind.to_owned()))
            .collect()
    };
    assert_eq!(deep(&plain), deep(&dithered));
}

/// Climate weights: a kind whose fit is 0 is never drawn there, and each kind takes
/// the side of the climate it suits; density by climate thins features to nothing where its
/// fit is 0.
#[test]
fn climate_fits_choose_kinds_and_thin_features() {
    // `test:east` suits warm (temperature from 0.6), `test:west` cool (to 0.3); in between both.
    let anchors = striped_anchors(&striped(
        "(kind: \"test:east\", weight: 1, climate: Some((temperature: Some((center: 0.64, half_width: 0.2))))), \
         (kind: \"test:west\", weight: 1, climate: Some((temperature: Some((center: 0.0, half_width: 0.3)))))",
        "",
    ));
    for &(x, kind) in &anchors {
        let t = x as f32 / 100.0;
        match kind {
            "test:east" => assert!(t > 0.44, "{kind} at {x}"),
            _ => assert!(t < 0.3, "{kind} at {x}"),
        }
    }
    // Between 0.3 and 0.44 neither suits: nothing grows there.
    assert!(
        !anchors.iter().any(|&(x, _)| (30..=44).contains(&x)),
        "{anchors:?}"
    );
    assert!(anchors.iter().any(|&(_, kind)| kind == "test:east"));
    assert!(anchors.iter().any(|&(_, kind)| kind == "test:west"));
    // Density: a fit that is 0 from x = 30 on leaves only the near part.
    let thinned = striped_anchors(&striped(
        "(kind: \"test:east\", weight: 1)",
        "density: Some((temperature: Some((center: 0.0, half_width: 0.3)))),",
    ));
    assert!(thinned.iter().all(|&(x, _)| x < 30), "{thinned:?}");
    assert!(!thinned.is_empty());
}

/// A lifted kind on roots along the shore, ground 4 under the sea level to 2 above it.
fn rooted_section() -> String {
    let kit = GrowthKit {
        roots: Some(RootKit {
            count: (3, 4),
            spread: (1, 3),
            depth: 12,
        }),
        ..KIT
    };
    format!(
        r#"
    features: (
        programs: {{ "test:rooted": {} }},
        kinds: [
            (name: "test:rooted", programs: "test:rooted", stem: "test:branch", taper: 1, limb_radius: 5,
             cover: Some((block: "test:leaves", around: 2, radius: 2, height: 1, skip: 0.3)), lift: 3),
        ],
        placements: [
            (
                biome: "core:plains",
                salt: "test:shore",
                cell: 8,
                spread: 3,
                chance: 1.0,
                groves: None,
                max_slope: 2,
                ground: ["mossholm_survival:sand"],
                above_sea: Some((min: -4, max: 2)),
                kinds: [(kind: "test:rooted", weight: 1)],
            ),
        ],
    ),
"#,
        library(kit, 3, 6)
    )
}

/// ADR 0015: a lifted kind stands in its band over the sea level, its roots end on the
/// ground of the column they meet, never under it, bare or covered as the kind says, and every
/// chunk is what the slow oracle gives.
#[test]
fn a_lifted_feature_stands_on_its_roots_along_the_shore() {
    for covered in [false, true] {
        lifted_features_stand(covered);
    }
}

fn lifted_features_stand(covered: bool) {
    let mut settings = settings_with(&rooted_section(), 0.0);
    for cover in settings
        .features
        .kinds
        .iter_mut()
        .filter_map(|k| k.cover.as_mut())
    {
        cover.roots = covered;
    }
    let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
    let terrain = terrain();
    let features = generator.features.as_ref().unwrap();
    let sea = generator.sea_level;
    let (mut anchored, mut compared, mut wet, mut under) = (0, 0, 0, 0);
    for (cx, cz) in (-14..14).flat_map(|cz| (-14..14).map(move |cx| (cx, cz))) {
        let anchors = features.anchors(SEED, cx, cz, &generator);
        for anchor in anchors.iter() {
            let ground = generator.column(anchor.x, anchor.z).height;
            assert!((sea - 4..=sea + 2).contains(&ground), "{anchor:?}");
            assert_eq!(anchor.y, ground.max(sea) + 4, "{anchor:?}");
            wet += usize::from(ground < sea);
        }
        anchored += anchors.len();
        if anchors.len() < 4 || compared >= 6 {
            continue;
        }
        compared += 1;
        let shapes = oracle_shapes(&generator, cx, cz, 1);
        for shape in shapes.iter().filter(|shape| {
            shape.anchor.x.div_euclid(CHUNK_SIZE) == cx
                && shape.anchor.z.div_euclid(CHUNK_SIZE) == cz
        }) {
            // Not a feature another one pruned: some root meets its column's ground.
            let stands = shape
                .stem
                .iter()
                .any(|(at, _)| at[1] == generator.column(at[0], at[2]).height + 1);
            assert!(
                stands || shape.stem.len() < features.program_cells(&shape.anchor).len(),
                "{:?} hangs in the air",
                shape.anchor
            );
            // Bare roots: no cover under the lowest its stem's own could reach.
            features.cells(shape, Within::ALL, |_, y, _, _, _, block| {
                under += usize::from(!is_stem(block) && y < shape.anchor.y - 1);
            });
        }
        for cy in -1..=1 {
            let pos = ChunkPos::new(cx, cy, cz);
            assert_eq!(
                generator.generate_chunk(pos),
                oracle(&generator, &terrain, pos, &shapes),
                "{pos:?}"
            );
        }
    }
    assert!(
        anchored > 100 && wet > 20,
        "{anchored} anchors, {wet} in the sea"
    );
    assert_eq!(compared, 6);
    assert_eq!(under > 100, covered, "{under} covered root cells");
    assert!(covered || under == 0, "{under} covered root cells");
}

/// A biome's own shore covers its band near the sea level only, and no other biome's.
#[test]
fn a_biomes_own_shore_replaces_the_shore_block_in_its_band() {
    let mut settings = settings_with("", 0.0);
    assert_eq!(settings.biomes[0].name, "core:plains");
    settings.biomes[0].shore = Some(game_content::worldgen::BiomeShore {
        block: "mossholm_survival:dirt".into(),
        depth: 3,
    });
    let registry = registry();
    let generator = WorldGenerator::new(SEED, &settings, &registry).unwrap();
    let id = |name: &str| {
        registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap()
    };
    let sea = generator.sea_level;
    let at = |biome: u8, height: i32| {
        generator.layers(&Column {
            height,
            biome: Biome(biome),
            climate: generator.estimate(0, 0).climate,
            rule: None,
            level: sea,
            course: false,
        })
    };
    let (own, shore) = ((id("dirt"), id("dirt")), (id("sand"), id("sand")));
    assert_eq!(at(0, sea + 2).0, id("grass_block"));
    assert_eq!([at(0, sea + 1), at(0, sea - 3)], [own; 2]);
    assert_eq!([at(0, sea - 4), at(2, sea)], [shore; 2]);
}

/// The land's biome 1 everywhere, a biome of the sea over it west of x = 0.
struct Coast {
    sea: Biome,
}

impl Surface for Coast {
    fn land_biome(&self, _: i32, _: i32) -> Biome {
        Biome(1)
    }

    fn biome(&self, x: i32, _: i32) -> Biome {
        if x < 0 { self.sea } else { Biome(1) }
    }

    fn climate(&self, x: i32, z: i32) -> crate::climate::Climate {
        Stripes.climate(x, z)
    }

    fn column(&self, x: i32, z: i32) -> Column {
        Column {
            biome: self.biome(x, z),
            ..Stripes.column(x, z)
        }
    }

    fn surface_block(&self, column: &Column, x: i32, z: i32) -> BlockId {
        Stripes.surface_block(column, x, z)
    }

    fn breached(&self, _: i32, _: i32) -> bool {
        false
    }
}

/// A placement by a tag grows what it grows by name, in every biome of the tag.
#[test]
fn a_tag_plants_what_its_names_plant() {
    let plant = |biome: &str, tagged: &[usize]| {
        let mut settings = settings_with(&dense_section(), 0.0);
        for &i in tagged {
            settings.biomes[i].tags = vec!["t:open".to_owned()];
        }
        settings.features.placements.truncate(1);
        settings.features.placements[0].biome = biome.to_owned();
        // Any ground, any slope: the biome alone decides.
        settings.features.placements[0].max_slope = 16;
        settings.features.placements[0].ground = ["grass_block", "stone", "sand"]
            .map(|block| format!("mossholm_survival:{block}"))
            .into();
        let generator = WorldGenerator::new(SEED, &settings, &registry()).unwrap();
        let features = generator.features.as_ref().unwrap();
        let mut found = Vec::new();
        for (cx, cz) in (-4..4).flat_map(|cz| (-4..4).map(move |cx| (cx * 5, cz * 5))) {
            for anchor in features.anchors(SEED, cx, cz, &generator).iter() {
                let biome = generator.column(anchor.x, anchor.z).biome;
                found.push((anchor.x, anchor.y, anchor.z, biome.0));
            }
        }
        found
    };
    let names: Vec<String> = settings_with("", 0.0)
        .biomes
        .iter()
        .map(|biome| biome.name.clone())
        .collect();
    let alone: Vec<Vec<_>> = names.iter().map(|name| plant(name, &[])).collect();
    assert!(
        alone.iter().filter(|found| !found.is_empty()).count() >= 2,
        "too few biomes around: the test proves nothing"
    );
    for (i, found) in alone.iter().enumerate() {
        assert_eq!(&plant("#t:open", &[i]), found, "{}", names[i]);
    }
    let mut all = alone.concat();
    let mut together = plant("#t:open", &(0..names.len()).collect::<Vec<_>>());
    all.sort_unstable();
    together.sort_unstable();
    assert_eq!(together, all);
}

/// Under the sea, only what a biome of the sea places grows, and only there: the land's climate
/// goes on under it, not its features. Dithered, neither crosses the shore.
#[test]
fn features_of_the_land_stay_out_of_the_sea_and_the_seas_out_of_the_land() {
    let settings = settings_with(&dense_section(), 0.0);
    let mut biomes = settings.biomes.clone();
    let sea = biomes.len();
    biomes.push(game_content::worldgen::BiomeSettings {
        name: "test:sea".to_owned(),
        depth: Some(game_content::worldgen::Span { min: 1, max: 40 }),
        ..biomes[1].clone()
    });
    let coast = Coast {
        sea: Biome(sea as u8),
    };
    for extra in ["", "dither: 8,"] {
        for (biome, west) in [("core:desert", false), ("test:sea", true)] {
            let mut features = striped_settings("(kind: \"test:east\", weight: 1)", extra).features;
            features.placements[0].biome = biome.to_owned();
            let features = Features::new(SEED, &features, &biomes, true, &[], &registry())
                .unwrap()
                .unwrap();
            let anchors: Vec<i32> = (-3..=2)
                .flat_map(|cx| features.anchors(SEED, cx, 0, &coast).into_vec())
                .map(|anchor| anchor.x)
                .collect();
            assert!(anchors.len() > 20, "{biome}: {}", anchors.len());
            assert!(
                anchors.iter().all(|&x| (x < 0) == west),
                "{biome} {extra}: {anchors:?}"
            );
        }
    }
}
