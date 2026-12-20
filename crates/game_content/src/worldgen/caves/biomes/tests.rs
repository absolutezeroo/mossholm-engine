use super::super::{CaveSettings, CaveTerm};
use super::*;
use crate::test_support::shipped_registry;
use crate::{WorldgenSettings, load_worldgen, validate_worldgen};

const CORE_WORLDGEN: &str =
    include_str!("../../../../../../content/mossholm_survival/worldgen.ron");

/// One term and two biomes: a mossy one with patches and a glowing scatter, a stony one.
const CAVES: &str = r#"
    caves: Some((
        band: (bottom: -200, clearance: 8),
        region: None,
        terms: [
            tunnels(
                a: (salt: "test:tunnel_a", period: 96.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
                b: (salt: "test:tunnel_b", period: 96.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
                y_scale: 2.0,
                width: 0.07,
            ),
        ],
        biomes: [
            (
                name: "test:mossy",
                climate: (temperature: 0.0, humidity: 0.5),
                depth: (min: 16, max: 160),
                floor: Some((
                    block: "mossholm_survival:grass_block",
                    patches: Some((
                        noise: (salt: "test:moss_patches", period: 24.0, octaves: 1, gain: 0.5, lacunarity: 2.0),
                        threshold: 0.0,
                    )),
                )),
                scatter: [
                    (block: "mossholm_survival:amber_lamp", on: ceiling, chance: 0.01, salt: "test:glow"),
                ],
            ),
            (
                name: "test:stony",
                climate: (temperature: 0.5, humidity: -0.5),
                depth: (min: 0, max: 1024),
                ceiling: Some((block: "mossholm_survival:cobblestone")),
            ),
        ],
    )),
"#;

fn with_caves() -> WorldgenSettings {
    let src = crate::test_support::worldgen_without_features(CORE_WORLDGEN);
    let end = src.rfind(')').unwrap();
    load_worldgen(
        &format!("{}{CAVES}{}", &src[..end], &src[end..]),
        &shipped_registry(),
    )
    .unwrap()
}

fn caves(settings: &mut WorldgenSettings) -> &mut CaveSettings {
    settings.caves.as_mut().unwrap()
}

fn paths(settings: &WorldgenSettings) -> Vec<String> {
    validate_worldgen(settings, &shipped_registry())
        .iter()
        .map(|error| match error {
            ContentError::OutOfRange { at, .. }
            | ContentError::InvalidId { at, .. }
            | ContentError::DuplicateId { at, .. }
            | ContentError::UnknownBlock { at, .. }
            | ContentError::EmptyTable(at) => at.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_section_with_biomes_loads() {
    let mut settings = with_caves();
    let biomes = &caves(&mut settings).biomes;
    assert_eq!(biomes.len(), 2);
    assert_eq!(biomes[0].depth, CaveDepth { min: 16, max: 160 });
    assert_eq!(biomes[0].scatter[0].on, CaveSurface::Ceiling);
    assert_eq!(biomes[1].floor, None);
    // Every block name is canonical already.
    assert_eq!(
        settings.with_canonical_blocks(&shipped_registry()),
        settings
    );
}

#[test]
fn every_biome_rule_is_reported_at_once() {
    let mut s = with_caves();
    {
        let biomes = &mut caves(&mut s).biomes;
        biomes[1].name = "test:mossy".into();
        biomes[0].climate.humidity = f32::NAN;
        biomes[0].depth = CaveDepth { min: 20, max: 10 };
        let floor = biomes[0].floor.as_mut().unwrap();
        // Leaves are no opaque cube.
        floor.block = "mossholm_survival:oak_leaves".into();
        floor.patches.as_mut().unwrap().threshold = 2.0;
        biomes[0].scatter[0].chance = 0.5;
        biomes[1].ceiling.as_mut().unwrap().block = "nope".into();
    }
    assert_eq!(
        paths(&s),
        [
            "caves.biomes[0].climate",
            "caves.biomes[0].depth",
            "caves.biomes[0].floor.block",
            "caves.biomes[0].floor.patches.threshold",
            "caves.biomes[0].scatter[0].chance",
            "caves.biomes[1].name",
            "caves.biomes[1].ceiling.block",
        ]
    );
}

/// A glowing scatter stays sparse (the client's light engine pays per glowing cell): 0.02 is
/// accepted, more refused; a block that does not glow may go up to 1.
#[test]
fn glow_stays_sparse() {
    let at = |block: &str, chance: f32| {
        let mut s = with_caves();
        let scatter = &mut caves(&mut s).biomes[0].scatter[0];
        scatter.block = block.into();
        scatter.chance = chance;
        paths(&s)
    };
    assert!(at("mossholm_survival:amber_lamp", MAX_GLOW_CHANCE).is_empty());
    assert_eq!(
        at("mossholm_survival:amber_lamp", 0.03),
        ["caves.biomes[0].scatter[0].chance"]
    );
    assert!(at("mossholm_survival:stone", 1.0).is_empty());
}

#[test]
fn biome_salts_are_unique_with_every_other_salt() {
    let mut s = with_caves();
    caves(&mut s).biomes[0].scatter[0].salt = "test:tunnel_a".into();
    assert_eq!(paths(&s), ["caves.biomes[0].scatter[0].salt"]);
}

#[test]
fn biomes_and_scatters_are_capped() {
    let mut s = with_caves();
    let biome = caves(&mut s).biomes[1].clone();
    caves(&mut s).biomes = (0..17)
        .map(|i| CaveBiome {
            name: format!("test:biome_{i}"),
            ..biome.clone()
        })
        .collect();
    assert_eq!(paths(&s), ["caves.biomes"]);
    let mut s = with_caves();
    let scatter = caves(&mut s).biomes[0].scatter[0].clone();
    caves(&mut s).biomes[0].scatter = (0..9)
        .map(|i| CaveScatter {
            salt: format!("test:glow_{i}"),
            ..scatter.clone()
        })
        .collect();
    assert_eq!(paths(&s), ["caves.biomes[0].scatter"]);
    // Terms are untouched by biomes.
    assert!(matches!(caves(&mut s).terms[0], CaveTerm::Tunnels { .. }));
}
