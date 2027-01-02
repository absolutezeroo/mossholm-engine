//! The rules of the `veins` section, one broken at a time.

use super::*;
use crate::parse_ron;
use crate::worldgen::{PoolSurfaces, load_worldgen, parse_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");

const PLAIN: &str = r#"(
    salt: "test:veins",
    block: "mossholm_survival:iron_ore",
    cell: 32,
    chance: 0.5,
    heights: level([(at: -200, share: 0.0), (at: -40, share: 1.0)]),
    length: (min: 4, max: 12),
    radius: (min: 1.0, max: 2.5),
)"#;

fn registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

fn plain() -> VeinSettings {
    parse_ron(PLAIN).unwrap()
}

/// The shipped land with `veins` alone.
fn land(veins: Vec<VeinSettings>) -> WorldgenSettings {
    let mut settings = load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap();
    settings.veins = veins;
    settings
}

/// The path of each error of one kind changed by `change`.
fn refused(change: impl FnOnce(&mut VeinSettings)) -> Vec<String> {
    let mut vein = plain();
    change(&mut vein);
    paths(&land(vec![vein]))
}

fn paths(settings: &WorldgenSettings) -> Vec<String> {
    validate_worldgen(settings, &registry())
        .into_iter()
        .map(|error| match error {
            ContentError::OutOfRange { at, .. }
            | ContentError::InvalidId { at, .. }
            | ContentError::DuplicateId { at, .. }
            | ContentError::UnknownBlock { at, .. }
            | ContentError::UnknownName { at, .. }
            | ContentError::NotGround { at, .. } => at,
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn what_is_left_out_has_its_default() {
    let vein = plain();
    assert!(vein.into.is_empty() && vein.biomes.is_empty() && vein.region.is_none());
    assert_eq!(
        (vein.taper, vein.rise, vein.y_scale, vein.fill),
        (0.6, 1.0, 1.0, 1.0)
    );
    // Half of 12 and 2.5, rounded up.
    assert_eq!(vein.reach(), 9);
    assert_eq!(paths(&land(vec![vein])), [""; 0]);
}

/// A flat section reaches no farther; a tall one does, up and down.
#[test]
fn the_reach_follows_the_section() {
    let mut vein = plain();
    vein.y_scale = 4.0;
    assert_eq!(vein.reach(), 9);
    vein.y_scale = 0.25;
    assert_eq!(vein.reach(), 16);
}

#[test]
fn an_unknown_field_is_refused() {
    let wrong = PLAIN.replace("cell: 32", "cells: 32");
    assert!(parse_ron::<VeinSettings>(&wrong).is_err());
}

#[test]
fn each_rule_names_its_field() {
    let nan = f32::NAN;
    let cases: Vec<(&str, Vec<String>)> = vec![
        ("cell", refused(|v| v.cell = 0)),
        ("cell", refused(|v| v.cell = 24)),
        ("chance", refused(|v| v.chance = 1.5)),
        ("chance", refused(|v| v.chance = nan)),
        (
            "heights",
            refused(|v| v.heights = VeinHeights::Level(vec![])),
        ),
        (
            "heights",
            refused(|v| v.heights = heights(&[(5, 1.0), (5, 0.5)])),
        ),
        ("heights", refused(|v| v.heights = heights(&[(-513, 1.0)]))),
        ("heights", refused(|v| v.heights = heights(&[(0, nan)]))),
        (
            "heights",
            refused(|v| {
                v.heights = VeinHeights::Depth(vec![VeinShare { at: -1, share: 1.0 }]);
            }),
        ),
        ("length", refused(|v| v.length = Span { min: 5, max: 4 })),
        ("length", refused(|v| v.length = Span { min: 0, max: 65 })),
        // Within each bound, but too long and too thick together.
        ("length", refused(|v| v.length = Span { min: 0, max: 60 })),
        ("radius", refused(|v| v.radius.min = 0.0)),
        ("radius", refused(|v| v.radius.max = nan)),
        ("taper", refused(|v| v.taper = -0.1)),
        ("rise", refused(|v| v.rise = 9.0)),
        ("y_scale", refused(|v| v.y_scale = 0.0)),
        ("fill", refused(|v| v.fill = 0.0)),
        (
            "region.threshold",
            refused(|v| {
                v.region = Some(VeinRegion {
                    noise: noise("test:region"),
                    threshold: 1.5,
                });
            }),
        ),
        ("block", refused(|v| v.block = "test:none".into())),
        // It falls or holds nothing up: no part of the land.
        (
            "block",
            refused(|v| v.block = "mossholm_survival:torch".into()),
        ),
        ("into[0]", refused(|v| v.into = vec!["mossholm:air".into()])),
        (
            "biomes[0]",
            refused(|v| v.biomes = vec!["test:none".into()]),
        ),
        ("where", refused(|v| v.mask = Some("test:none".into()))),
        (
            "shells[0].block",
            refused(|v| v.shells = shells(&[("test:none", 1.0)])),
        ),
        (
            "shells[1].block",
            refused(|v| v.shells = shells(&[(CRUST, 0.5), ("mossholm_survival:torch", 0.5)])),
        ),
        ("shells", refused(|v| v.shells = shells(&[(CRUST, 0.4)]))),
        ("shells", refused(|v| v.shells = shells(&[(CRUST, 0.5); 5]))),
        // Nothing would be left for the block: 2.5 at the most.
        (
            "radius",
            refused(|v| v.shells = shells(&[(CRUST, 1.5), (CRUST, 1.0)])),
        ),
        ("hollow.lining", refused(|v| v.hollow = hollow(nan, None))),
        (
            "fill",
            refused(|v| {
                v.hollow = hollow(1.0, None);
                v.fill = 0.9;
            }),
        ),
        (
            "radius",
            refused(|v| {
                v.shells = shells(&[(CRUST, 1.5)]);
                v.hollow = hollow(1.0, None);
            }),
        ),
        (
            "hollow.floor.block",
            refused(|v| v.hollow = hollow(1.0, Some(("test:none", 0.5)))),
        ),
        (
            "hollow.floor.chance",
            refused(|v| v.hollow = hollow(1.0, Some((CRUST, 0.0)))),
        ),
        // What a wall of ore does not hold: it grows in soil, it leans on a side, it runs.
        (
            "hollow.floor.block",
            refused(|v| v.hollow = hollow(1.0, Some(("mossholm_survival:daisy", 0.5)))),
        ),
        (
            "hollow.floor.block",
            refused(|v| v.hollow = hollow(1.0, Some((LEANING, 0.5)))),
        ),
        (
            "hollow.floor.block",
            refused(|v| {
                let water = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";
                v.hollow = hollow(1.0, Some((water, 0.5)));
            }),
        ),
        // It waits for where the fluid goes, which the rock does not.
        (
            "where",
            refused(|v| v.mask = Some("mossholm_survival:is_delta".into())),
        ),
    ];
    for (field, found) in cases {
        assert_eq!(found, [format!("veins[0].{field}")]);
    }
}

const CRUST: &str = "mossholm_survival:calcite";
const LEANING: &str = "mossholm_survival:lever[facing=north,mount=behind,pressed=false]";

fn shells(all: &[(&str, f32)]) -> Vec<VeinShell> {
    let shell = |&(block, thick): &(&str, f32)| VeinShell {
        block: block.into(),
        thick,
    };
    all.iter().map(shell).collect()
}

fn hollow(lining: f32, floor: Option<(&str, f32)>) -> Option<VeinHollow> {
    let floor = floor.map(|(block, chance)| VeinFloor {
        block: block.into(),
        chance,
    });
    Some(VeinHollow { lining, floor })
}

/// Shells, a wall, and what stands inside, in the words of a pack.
#[test]
fn a_hollow_vein_loads() {
    let text = r#"(
        salt: "test:hollows",
        block: "mossholm_survival:amethyst_block",
        cell: 32,
        chance: 0.5,
        heights: level([(at: 0, share: 1.0)]),
        length: (min: 0, max: 4),
        radius: (min: 3.0, max: 5.0),
        shells: [(block: "mossholm_survival:calcite", thick: 1.0)],
        hollow: Some((lining: 1.2, floor: Some((block: "mossholm_survival:crystal_bud[stage=3]", chance: 0.3)))),
    )"#;
    let vein: VeinSettings = parse_ron(text).unwrap();
    assert_eq!(
        vein.hollow,
        hollow(1.2, Some(("mossholm_survival:crystal_bud[stage=3]", 0.3)))
    );
    assert_eq!(paths(&land(vec![vein])), [""; 0]);
}

fn heights(points: &[(i32, f32)]) -> VeinHeights {
    let points = points.iter().map(|&(at, share)| VeinShare { at, share });
    VeinHeights::Level(points.collect())
}

fn noise(salt: &str) -> NoiseSettings {
    NoiseSettings {
        salt: salt.into(),
        period: 512.0,
        octaves: 1,
        gain: 0.5,
        lacunarity: 2.0,
    }
}

#[test]
fn salts_are_unique_among_the_whole_file() {
    assert_eq!(paths(&land(vec![plain(), plain()])), ["veins[1].salt"]);
    let mut vein = plain();
    vein.region = Some(VeinRegion {
        noise: noise("test:veins"),
        threshold: 0.0,
    });
    assert_eq!(paths(&land(vec![vein])), ["veins[0].region.noise.salt"]);
}

/// Each within its bounds, together more than a chunk may look at.
#[test]
fn the_work_of_every_kind_together_is_bounded() {
    let mut vein = plain();
    vein.cell = 16;
    vein.chance = 1.0;
    vein.length = Span { min: 0, max: 32 };
    vein.radius.max = 16.0;
    assert_eq!(paths(&land(vec![vein])), ["veins"]);
}

/// What is asked of the noises counts too: of the field of a `where` for every cube, and of the caves' pools for every
/// block column of a hollow one.
#[test]
fn the_noise_behind_every_kind_is_bounded() {
    let small = |mask: Option<&str>| {
        let veins = (0..MAX_VEINS).map(|i| VeinSettings {
            salt: format!("test:veins_{i}"),
            cell: 16,
            chance: 1.0,
            length: Span { min: 0, max: 0 },
            radius: VeinRadius { min: 0.5, max: 0.5 },
            mask: mask.map(Into::into),
            ..plain()
        });
        let mut settings = land(veins.collect());
        // 30 noises of 8 octaves.
        let noise =
            |i: i32| format!("noise(salt: Some(\"test:deep_{i}\"), period: 4000.0, octaves: 8)");
        let noises: Vec<String> = (0..30).map(noise).collect();
        let deep = parse_ron(&format!("sum([{}])", noises.join(", "))).unwrap();
        settings.fields.insert("test:deep".into(), deep);
        settings
    };
    assert_eq!(paths(&small(None)), [""; 0]);
    assert_eq!(paths(&small(Some("test:deep"))), ["veins"]);

    let mut large = land(vec![VeinSettings {
        chance: 1.0,
        length: Span { min: 0, max: 0 },
        radius: VeinRadius {
            min: 12.0,
            max: 12.0,
        },
        hollow: hollow(1.0, None),
        ..plain()
    }]);
    assert_eq!(paths(&large), [""; 0]);
    let pools = &mut large.caves.as_mut().unwrap().pools;
    let one = pools[0].clone();
    *pools = (0..8)
        .map(|i| {
            let mut pools = one.clone();
            pools.noise.salt = format!("test:pools_{i}");
            (pools.noise.octaves, pools.noise.period) = (12, 65_536.0);
            (pools.depth, pools.bed) = (8, 2);
            pools.surfaces = PoolSurfaces {
                lowest: -400,
                highest: 0,
                every: 16,
            };
            pools
        })
        .collect();
    assert_eq!(paths(&large), ["veins"]);
}

#[test]
fn too_many_kinds_are_refused_at_once() {
    let veins = (0..=MAX_VEINS).map(|i| {
        let mut vein = plain();
        vein.salt = format!("test:veins_{i}");
        vein.block = "test:none".into();
        vein
    });
    assert_eq!(paths(&land(veins.collect())), ["veins"]);
}

/// A world made before veins existed reads as it did.
#[test]
fn a_file_without_the_section_has_none() {
    let bare = crate::test_support::worldgen_without_features(SHIPPED_WORLDGEN);
    assert_eq!(parse_worldgen(&bare).unwrap().veins, []);
}

/// Every block the survival pack calls an ore is somewhere in the land: without one, a player
/// never gets what it gives.
#[test]
fn the_shipped_land_holds_every_ore() {
    let settings = load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap();
    // By itself, or as what a vein is in some rock.
    let rocks = settings.geology.iter().flat_map(|all| &all.rocks);
    let looks = rocks.flat_map(|rock| &rock.veins);
    let looks = looks.filter(|(block, _)| settings.veins.iter().any(|vein| vein.block == **block));
    let laid = settings.veins.iter().map(|vein| vein.block.as_str());
    let laid: Vec<&str> = laid.chain(looks.map(|(_, look)| look.as_str())).collect();
    let ores = &crate::test_support::GAME_BLOCK_FILES;
    let ores = ores
        .iter()
        .filter(|(_, text)| text.contains("\"mossholm_survival:ores\""))
        .map(|(file, _)| format!("mossholm_survival:{}", file.trim_end_matches(".ron")));
    let mut count = 0;
    for ore in ores {
        assert!(laid.contains(&ore.as_str()), "no vein of `{ore}`");
        count += 1;
    }
    assert!(count >= 18, "{count} ores");
}
