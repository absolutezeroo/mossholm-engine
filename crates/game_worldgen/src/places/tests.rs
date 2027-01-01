//! Places on the frozen land: where their field says, within the regions they name, the same for
//! whoever asks.

use game_content::worldgen::{
    BiomeClimate, BiomePlace, BiomeSettings, FieldNode, GroundLayer, WorldgenSettings,
};
use game_voxel::{BlockPos, far::TileKey};

use crate::tests::{registry, settings};
use crate::{TilePath, WorldGenerator};

const SEED: u64 = 42;

/// A noise above 0 in spots some hundred blocks wide.
fn spots(salt: &str) -> FieldNode {
    FieldNode::Noise {
        salt: Some(salt.to_owned()),
        period: 200.0,
        octaves: 1,
        gain: 0.5,
        lacunarity: 2.0,
        fractal: game_content::worldgen::Fractal::default(),
        basis: game_content::worldgen::NoiseBasis::default(),
        warp: None,
    }
}

/// The place `name`, all stone over sand, where `t:<mask>` is above 0.
fn place(name: &str, within: &[&str], mask: &str, priority: i32) -> BiomeSettings {
    BiomeSettings {
        name: name.to_owned(),
        climate: BiomeClimate::NOWHERE,
        place: Some(BiomePlace {
            within: within.iter().map(|&name| name.to_owned()).collect(),
            mask: format!("t:{mask}"),
            priority,
        }),
        top: "mossholm_survival:stone".to_owned(),
        layers: vec![GroundLayer {
            block: "mossholm_survival:sand".to_owned(),
            thick: 6,
        }],
        ..settings().biomes[0].clone()
    }
}

/// The frozen land with `places`, two fields of spots for them.
fn with(places: Vec<BiomeSettings>) -> WorldgenSettings {
    let mut settings = settings();
    for name in ["t:one", "t:two"] {
        settings.fields.insert(name.to_owned(), spots(name));
    }
    settings.biomes.extend(places);
    settings
}

fn generator(places: Vec<BiomeSettings>) -> WorldGenerator {
    WorldGenerator::new(SEED, &with(places), &registry()).unwrap()
}

/// Block columns all over the world.
fn places_to_look_at() -> impl Iterator<Item = (i32, i32)> {
    (0..4000).map(|i| (i * 37 % 20_000 - 10_000, i * 91 % 20_000 - 10_000))
}

#[test]
fn a_place_stands_where_its_field_says() {
    let plain = generator(Vec::new());
    let placed = generator(vec![place("t:spot", &["core:plains"], "one", 0)]);
    let field = crate::FieldSampler::new(SEED, &with(Vec::new()), "t:one");
    let field = field.unwrap().unwrap();
    let mut seen = [0; 3];
    for (x, z) in places_to_look_at() {
        let (before, after) = (plain.column(x, z), placed.column(x, z));
        assert_eq!(
            (before.height, before.climate),
            (after.height, after.climate)
        );
        let region = plain.biome_name(before.biome).unwrap();
        let expected = match (region, field.at(x, z) > 0.0) {
            ("core:plains", true) => "t:spot",
            _ => region,
        };
        assert_eq!(placed.biome_name(after.biome), Some(expected), "({x}, {z})");
        seen[match (region, expected) {
            (_, "t:spot") => 0,
            ("core:plains", _) => 1,
            _ => 2,
        }] += 1;
    }
    assert!(seen.iter().all(|&n| n > 100), "{seen:?}");
}

#[test]
fn the_highest_priority_wins_then_the_name() {
    let all = ["core:plains", "core:desert", "core:mountains"];
    let (a, b) = (place("t:a", &all, "one", 0), place("t:b", &all, "two", 0));
    let c = place("t:c", &all, "two", 1);
    let world = |places: &[&BiomeSettings]| {
        let generator = generator(places.iter().map(|&place| place.clone()).collect());
        let name = |(x, z)| {
            let biome = generator.estimate(x, z).biome;
            generator.biome_name(biome).unwrap().to_owned()
        };
        places_to_look_at().map(name).collect::<Vec<String>>()
    };
    let both = world(&[&a, &b]);
    assert_eq!(world(&[&b, &a]), both);
    // Where both hold, the first name has it: as where the first is alone.
    for (both, alone) in both.iter().zip(world(&[&a])) {
        assert_eq!(both == "t:a", alone == "t:a");
    }
    for (all, alone) in world(&[&a, &b, &c]).iter().zip(world(&[&c])) {
        assert_eq!(all == "t:c", alone == "t:c");
        assert_ne!(all, "t:b", "`t:c` is there wherever it would be");
    }
}

/// Asked of some biomes only, the answer is the same as by the biome there: for a region, for a place, for one
/// that is not there, and for both.
#[test]
fn a_column_is_of_the_biomes_it_has() {
    let placed = generator(vec![
        place("t:one", &["core:plains"], "one", 0),
        place("t:two", &["core:plains", "core:desert"], "two", 1),
    ]);
    let count = with(Vec::new()).biomes.len() + 2;
    let mut seen = [0; 2];
    for (x, z) in places_to_look_at() {
        let own = usize::from(placed.sampler.land_biome(x, z).0);
        for asked in 0..count {
            let both = [asked, (asked + 1) % count];
            let biomes: Vec<bool> = (0..count).map(|biome| both.contains(&biome)).collect();
            let found = placed.sampler.land_is_of(x, z, &biomes);
            assert_eq!(found, both.contains(&own), "({x}, {z}): {own} in {both:?}");
        }
        seen[usize::from(own + 2 >= count)] += 1;
    }
    assert!(seen.iter().all(|&n| n > 100), "{seen:?}");
}

/// Its own ground, written by the chunks, and the same answer in a chunk, for a column alone, in an
/// estimate and in a far tile.
#[test]
fn a_place_has_all_that_a_biome_has() {
    let placed = generator(vec![place("t:spot", &["core:plains"], "one", 0)]);
    let id = |name: &str| {
        registry()
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap()
    };
    let mut written = 0;
    for (x, z) in places_to_look_at().take(1500) {
        let column = placed.column(x, z);
        assert_eq!(placed.sampler.exact_column(x, z), column, "({x}, {z})");
        assert_eq!(placed.sampler.land_biome(x, z), column.biome);
        assert_eq!(placed.estimate(x, z).biome, column.biome);
        if placed.biome_name(column.biome) != Some("t:spot") || column.height < 3 || written > 20 {
            continue;
        }
        written += 1;
        let block = |depth: i32| {
            let (chunk, local) = BlockPos::new(x, column.height - depth, z).split();
            placed.generate_chunk(chunk).get(local)
        };
        assert_eq!(
            (block(0), block(1), block(6)),
            (id("stone"), id("sand"), id("sand"))
        );
    }
    assert!(written > 20, "{written}");
    let key = TileKey::new(4, 0, 0).unwrap();
    let tile = placed.surface_tile(key, TilePath::Estimated);
    for (sx, sz) in (0..32).flat_map(|sz| (0..32).map(move |sx| (sx, sz))) {
        let (x, z) = key.sample_column(sx, sz);
        let estimate = placed.estimate(x, z);
        if placed.biome_name(estimate.biome) == Some("t:spot") && estimate.surface > 2 {
            assert_eq!(tile.get(sx, sz).block, id("stone"), "({x}, {z})");
        }
    }
}
