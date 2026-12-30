use super::super::{CaveSettings, CaveTerm};
use super::*;
use crate::test_support::shipped_registry;
use crate::worldgen::{WorldgenSettings, load_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../../content/mossholm_survival/world/worldgen.ron");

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
                    (block: "mossholm_survival:amber_lamp[lit=true]", on: ceiling, chance: 0.01, salt: "test:glow"),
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
    let src = crate::test_support::worldgen_without_features(SHIPPED_WORLDGEN);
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
        floor.block = "mossholm_survival:oak_leaves[placed=false]".into();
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
    assert!(at("mossholm_survival:amber_lamp[lit=true]", MAX_GLOW_CHANCE).is_empty());
    assert_eq!(
        at("mossholm_survival:amber_lamp[lit=true]", 0.03),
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

/// The shipped blocks with two more: a glowing speleothem and a plain block with `half`.
fn registry_with_test_blocks() -> game_voxel::BlockRegistry {
    let mut files: Vec<(&str, &str)> = crate::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "glow_spike.ron",
        "(color: (1, 1, 1), opaque: false, components: [half, connects(group: \
         \"mossholm_survival:speleothems\"), tapered(base: [(2, 0, 2, 14, 16, 14)], middle: \
         [(4, 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)]), light(level: 9)])",
    ));
    files.push(("half_post.ron", "(color: (1, 1, 1), components: [half])"));
    crate::test_support::shipped_with(&files).unwrap().registry
}

fn paths_with(settings: &WorldgenSettings, registry: &game_voxel::BlockRegistry) -> Vec<String> {
    validate_worldgen(settings, registry)
        .iter()
        .map(|error| match error {
            ContentError::OutOfRange { at, .. } | ContentError::UnknownBlock { at, .. } => {
                at.clone()
            }
            other => format!("{other:?}"),
        })
        .collect()
}

fn column(block: &str, chance: f32) -> CaveColumn {
    CaveColumn {
        block: block.into(),
        from: CaveSurface::Ceiling,
        length: CaveLength { min: 1, max: 4 },
        chance,
        salt: format!(
            "test:column_{}",
            block.len() * 1000 + (chance * 1000.0) as usize
        ),
    }
}

/// A column names a `tapered` type with both halves, a length of 1 to 8 and a chance; a
/// glowing one stays as sparse as a glowing scatter (review of C6 to C8); every rule at once.
#[test]
fn every_column_rule_is_reported_at_once() {
    let registry = registry_with_test_blocks();
    let mut s = with_caves();
    let mut long = column("mossholm_survival:dripstone_spike", 0.5);
    long.length = CaveLength { min: 2, max: 9 };
    caves(&mut s).biomes[0].columns = vec![
        column("mossholm_survival:dripstone_spike", 0.5),
        column("mossholm_survival:stone", 0.1),
        column("mossholm_survival:half_post", 0.1),
        column("mossholm_survival:glow_spike", 0.03),
        column("mossholm_survival:glow_spike", MAX_GLOW_CHANCE),
        long,
    ];
    caves(&mut s).biomes[0].columns[5].salt = "test:long".into();
    assert_eq!(
        paths_with(&s, &registry),
        [
            "caves.biomes[0].columns[1].block",
            "caves.biomes[0].columns[1].block",
            "caves.biomes[0].columns[2].block",
            "caves.biomes[0].columns[3].chance",
            "caves.biomes[0].columns[5].length",
        ]
    );
    let mut s = with_caves();
    caves(&mut s).biomes[0].columns = (0..9)
        .map(|i| column("mossholm_survival:dripstone_spike", i as f32 / 100.0))
        .collect();
    assert_eq!(paths(&s), ["caves.biomes[0].columns"]);
}

fn formation(block: &str, radius: i32, chance: f32) -> CaveFormation {
    CaveFormation {
        block: block.into(),
        from: CaveSurface::Floor,
        radius: CaveLength {
            min: 1,
            max: radius,
        },
        height: CaveLength { min: 2, max: 8 },
        tiers: default_tiers(),
        sunk: 2,
        chance,
        salt: format!(
            "test:formation_{}",
            block.len() * 100_000 + radius as usize * 1000 + (chance * 1000.0) as usize
        ),
    }
}

/// A formation is a full opaque cube, a radius of 1 to 3 (1 when it glows: a cluster, never a
/// cone of hundreds of emitters), a height of 1 to 8 and a chance; every rule at once.
#[test]
fn every_formation_rule_is_reported_at_once() {
    let mut s = with_caves();
    let mut tall = formation("mossholm_survival:stone", 2, 0.1);
    tall.height = CaveLength { min: 0, max: 8 };
    caves(&mut s).biomes[0].formations = vec![
        formation("mossholm_survival:oak_leaves[placed=false]", 1, 0.01),
        formation("mossholm_survival:stone", 4, 0.01),
        formation("mossholm_survival:glow_crystal", 2, 0.01),
        formation("mossholm_survival:glow_crystal", 1, 0.03),
    ];
    assert_eq!(
        paths(&s),
        [
            "caves.biomes[0].formations[0].block",
            "caves.biomes[0].formations[1].radius",
            "caves.biomes[0].formations[2].radius",
            "caves.biomes[0].formations[3].chance",
        ]
    );
    let mut s = with_caves();
    caves(&mut s).biomes[0].formations = vec![
        formation("mossholm_survival:dripstone_block", 3, 0.01),
        tall,
    ];
    assert_eq!(paths(&s), ["caves.biomes[0].formations[1].height"]);
    let mut s = with_caves();
    caves(&mut s).biomes[0].formations = (0..5)
        .map(|i| formation("mossholm_survival:stone", 1, i as f32 / 100.0))
        .collect();
    assert_eq!(paths(&s), ["caves.biomes[0].formations"]);
}

/// A formation's outline: shares of its height that grow, widths it may lose, a foundation the
/// chunks read far enough for.
#[test]
fn a_formations_outline_is_bounded() {
    let found = |change: fn(&mut CaveFormation)| {
        let mut s = with_caves();
        let mut cone = formation("mossholm_survival:stone", 2, 0.01);
        change(&mut cone);
        caves(&mut s).biomes[0].formations = vec![cone];
        paths(&s)
    };
    let tiers = ["caves.biomes[0].formations[0].tiers"];
    assert_eq!(found(|f| f.tiers = vec![(0.5, 0), (0.5, 1)]), tiers);
    assert_eq!(found(|f| f.tiers = vec![(1.5, 0)]), tiers);
    assert_eq!(found(|f| f.tiers = vec![(f32::NAN, 0)]), tiers);
    assert_eq!(found(|f| f.tiers = vec![(0.5, 4)]), tiers);
    assert_eq!(found(|f| f.tiers = vec![(0.5, -1)]), tiers);
    assert_eq!(
        found(|f| f.tiers = (0..9).map(|i| (i as f32 / 9.0, 0)).collect()),
        tiers
    );
    let sunk = ["caves.biomes[0].formations[0].sunk"];
    assert_eq!(found(|f| f.sunk = 3), sunk);
    assert_eq!(found(|f| f.sunk = -1), sunk);
    assert_eq!(found(|f| f.tiers = vec![(1.0, 0)]), [""; 0]);
    assert_eq!(found(|f| (f.tiers, f.sunk) = (Vec::new(), 0)), [""; 0]);
}

/// Columns' and formations' salts are checked with every other salt of the file.
#[test]
fn decoration_salts_are_unique_with_every_other_salt() {
    let mut s = with_caves();
    let mut deco = column("mossholm_survival:dripstone_spike", 0.1);
    deco.salt = "test:moss_patches".into();
    caves(&mut s).biomes[0].columns = vec![deco];
    let mut cone = formation("mossholm_survival:stone", 1, 0.1);
    cone.salt = "test:tunnel_b".into();
    caves(&mut s).biomes[1].formations = vec![cone];
    assert_eq!(
        paths(&s),
        [
            "caves.biomes[0].columns[0].salt",
            "caves.biomes[1].formations[0].salt",
        ]
    );
}
