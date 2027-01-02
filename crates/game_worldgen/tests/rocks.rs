//! The shipped rocks (`docs/specs/geography.md`, delivery 3): the countries lie under the whole land whatever grows
//! over them, and every world begins over rock that a tool is made of.

use std::collections::{BTreeMap, BTreeSet};

use game_content::worldgen::WorldgenSettings;
use game_voxel::{BlockPos, BlockRegistry};
use game_worldgen::WorldGenerator;

/// What breaks into what a tool is made of (`#mossholm_survival:tool_rock`).
const ROCKS: [&str; 6] = ["stone", "granite", "diorite", "andesite", "calcite", "tuff"];

#[expect(clippy::unwrap_used, reason = "test helper: the shipped pack loads")]
fn shipped() -> (BlockRegistry, WorldgenSettings) {
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    );
    (registry, settings.unwrap())
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper: the shipped pack generates"
)]
fn generator(seed: u64, registry: &BlockRegistry, settings: &WorldgenSettings) -> WorldGenerator {
    let fluids = game_content::test_support::shipped_fluids();
    WorldGenerator::with_fluids(seed, settings, registry, &fluids).unwrap()
}

/// No country is rare, and none is the business of one biome.
#[test]
fn a_province_lies_under_three_biomes() {
    let (registry, settings) = shipped();
    for seed in [1, 42] {
        let generator = generator(seed, &registry, &settings);
        let mut over: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
        let line = || (-20_000..=20_000).step_by(320);
        for (x, z) in line().flat_map(|z| line().map(move |x| (x, z))) {
            let at = generator.estimate(x, z);
            if at.surface <= settings.sea_level {
                continue;
            }
            let province = generator.province(x, z).unwrap();
            let biome = generator.biome_name(at.biome).unwrap();
            *over.entry(province).or_default().entry(biome).or_default() += 1;
        }
        let provinces = &settings.geology.as_ref().unwrap().provinces;
        assert_eq!(over.len(), provinces.len(), "seed {seed}: {over:?}");
        let all: usize = over.values().flat_map(BTreeMap::values).sum();
        for (province, biomes) in &over {
            let own: usize = biomes.values().sum();
            assert!(own * 12 > all, "seed {seed}, {province}: {own} of {all}");
            let common = biomes.values().filter(|&&cells| cells * 20 > own);
            assert!(common.count() >= 3, "seed {seed}, {province}: {biomes:?}");
        }
    }
}

/// Where a world begins one digs to a rock for the first tools, and there is one country around.
#[test]
fn every_start_finds_tool_rock() {
    let (registry, settings) = shipped();
    for seed in 0..10 {
        let generator = generator(seed, &registry, &settings);
        for (x, z) in [(0, 0), (150, -150), (-300, 200)] {
            let around = generator.province(x, z);
            assert_eq!(around, Some("mossholm_survival:old_basin"), "seed {seed}");
        }
        let top = generator.column(5, 5).height;
        let found: BTreeSet<&str> = (top - 30..=top)
            .filter_map(|y| {
                let (chunk, local) = BlockPos::new(5, y, 5).split();
                registry.name(generator.generate_chunk(chunk).get(local))
            })
            .filter_map(|name| name.strip_prefix("mossholm_survival:"))
            .collect();
        let any = ROCKS.iter().any(|rock| found.contains(rock));
        assert!(any, "seed {seed}: {found:?}");
    }
}
