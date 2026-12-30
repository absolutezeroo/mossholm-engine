use super::super::CaveSettings;
use super::*;
use crate::test_support::shipped_registry;
use crate::worldgen::{WorldgenSettings, load_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../../content/mossholm_survival/world/worldgen.ron");

/// The shipped file's caves, with entrances (the shipped packs' own or these).
fn with_entrances() -> WorldgenSettings {
    let mut settings = load_worldgen(SHIPPED_WORLDGEN, &shipped_registry()).unwrap();
    caves(&mut settings).entrances = Some(CaveEntrances {
        cell: 64,
        chance: 0.5,
        mouth: CaveLength { min: 2, max: 4 },
        throat: CaveLength { min: 1, max: 3 },
        slope: 0.8,
        min_run: 6,
        depth: CaveLength { min: 0, max: 32 },
        search: 48,
        above_sea: 2,
        max_slope: 3,
        salt: "test:entrances".into(),
    });
    settings
}

fn caves(settings: &mut WorldgenSettings) -> &mut CaveSettings {
    settings.caves.as_mut().unwrap()
}

fn paths(settings: &WorldgenSettings) -> Vec<String> {
    validate_worldgen(settings, &shipped_registry())
        .iter()
        .map(|error| match error {
            ContentError::OutOfRange { at, .. } | ContentError::DuplicateId { at, .. } => {
                at.clone()
            }
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn entrances_at_their_bounds_load() {
    assert!(paths(&with_entrances()).is_empty());
    for cell in ENTRANCE_CELLS {
        let mut s = with_entrances();
        caves(&mut s).entrances.as_mut().unwrap().cell = cell;
        assert!(paths(&s).is_empty(), "{cell}");
    }
}

/// Every rule of the entrances at once, each at its path, just past its bound.
#[test]
fn every_entrance_rule_is_reported_at_once() {
    let mut s = with_entrances();
    {
        let e = caves(&mut s).entrances.as_mut().unwrap();
        e.cell = 48;
        e.chance = f32::NAN;
        e.mouth = CaveLength {
            min: 1,
            max: MAX_ENTRANCE_RADIUS + 1,
        };
        e.throat = CaveLength { min: 0, max: 2 };
        e.slope = 0.2;
        e.min_run = 17;
        e.depth = CaveLength {
            min: 0,
            max: MAX_ENTRANCE_DEPTH + 1,
        };
        e.search = MAX_ENTRANCE_SEARCH + 1;
        e.above_sea = 257;
        e.max_slope = 17;
    }
    assert_eq!(
        paths(&s),
        [
            "caves.entrances.cell",
            "caves.entrances.chance",
            "caves.entrances.mouth",
            "caves.entrances.throat",
            "caves.entrances.slope",
            "caves.entrances.min_run",
            "caves.entrances.depth",
            "caves.entrances.search",
            "caves.entrances.above_sea",
            "caves.entrances.max_slope",
        ]
    );
    let mut s = with_entrances();
    {
        let e = caves(&mut s).entrances.as_mut().unwrap();
        e.mouth = CaveLength { min: 3, max: 2 };
        e.slope = 2.5;
        e.min_run = -1;
        e.depth = CaveLength { min: -1, max: 4 };
        e.above_sea = -257;
        e.max_slope = -1;
        e.chance = 1.5;
        e.search = 0;
    }
    assert_eq!(
        paths(&s),
        [
            "caves.entrances.chance",
            "caves.entrances.mouth",
            "caves.entrances.slope",
            "caves.entrances.min_run",
            "caves.entrances.depth",
            "caves.entrances.search",
            "caves.entrances.above_sea",
            "caves.entrances.max_slope",
        ]
    );
}

#[test]
fn the_entrances_salt_is_unique_with_every_other_salt() {
    let mut s = with_entrances();
    let taken = caves(&mut s).terms[0].noises()[0].1.salt.clone();
    caves(&mut s).entrances.as_mut().unwrap().salt = taken;
    assert_eq!(paths(&s), ["caves.entrances.salt"]);
}

/// Caves without `entrances` stay sealed and are valid (every older snapshot parses so: the
/// field defaults to none).
#[test]
fn caves_without_entrances_have_none() {
    let mut settings = with_entrances();
    caves(&mut settings).entrances = None;
    assert!(paths(&settings).is_empty());
    let sealed = crate::worldgen::parse_worldgen(include_str!(
        "../../../../../game_worldgen/tests/data/worldgen_caves.ron"
    ))
    .unwrap();
    assert_eq!(sealed.caves.unwrap().entrances, None);
}
