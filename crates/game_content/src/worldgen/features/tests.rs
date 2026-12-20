use super::*;
use crate::{load_worldgen, parse_worldgen, validate_worldgen};

const CORE_WORLDGEN: &str = include_str!("../../../../../content/mossholm_survival/worldgen.ron");

/// The oak of step W5 on the plains, as the shipped file will write it (T7).
const OAKS: &str = r#"
    features: (
        species: [
            (
                name: "mossholm_survival:oak",
                log: "mossholm_survival:oak_log[axis=y]",
                leaves: "mossholm_survival:oak_leaves",
                trunk: straight(height: (min: 4, max: 6)),
                crown: blob(radius: (min: 2, max: 3), height: (min: 3, max: 4), top: 1, skip: 0.5),
            ),
        ],
        placements: [
            (
                biome: "core:plains",
                salt: "mossholm_survival:plains_oaks",
                cell: 16,
                spread: 4,
                chance: 0.3,
                groves: Some((
                    noise: (salt: "mossholm_survival:oak_groves", period: 96.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
                    low: -0.1,
                    high: 0.4,
                )),
                max_slope: 2,
                soil: ["mossholm_survival:grass_block"],
                species: [(species: "mossholm_survival:oak", weight: 1)],
            ),
        ],
    ),
"#;

fn registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

/// The shipped file with `section` as its `features`.
fn with_section(section: &str) -> String {
    crate::test_support::worldgen_with_features(CORE_WORLDGEN, section)
}

fn oaks() -> crate::WorldgenSettings {
    load_worldgen(&with_section(OAKS), &registry()).unwrap()
}

/// The path of each error, in order.
fn paths(errors: &[ContentError]) -> Vec<String> {
    errors
        .iter()
        .map(|error| match error {
            ContentError::OutOfRange { at, .. }
            | ContentError::InvalidId { at, .. }
            | ContentError::DuplicateId { at, .. }
            | ContentError::UnknownBlock { at, .. }
            | ContentError::UnknownName { at, .. }
            | ContentError::EmptyTable(at) => at.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_file_without_features_has_none_and_an_oak_section_loads() {
    let bare = crate::test_support::worldgen_without_features(CORE_WORLDGEN);
    let plain = load_worldgen(&bare, &registry()).unwrap();
    assert_eq!(plain.features, FeatureSettings::default());

    let settings = oaks();
    let oak = &settings.features.species[0];
    assert_eq!(
        oak.trunk,
        Trunk::Straight {
            height: Span { min: 4, max: 6 }
        }
    );
    // Sideways at most the crown's radius; up to the tallest trunk's last log (offset 5) plus
    // the crown's top; the lowest crown layer of the shortest trunk one cell above the anchor.
    assert_eq!(oak.reach(), 3);
    assert_eq!(oak.top_offset(), 6);
    assert_eq!(oak.crown_bottom_offset(), 1);
    let placement = &settings.features.placements[0];
    assert_eq!(placement.groves.as_ref().unwrap().high, 0.4);
    assert_eq!(placement.species[0].weight, 1);
    // Every block of the section is written canonically already.
    assert_eq!(settings.with_canonical_blocks(&registry()), settings);
}

#[test]
fn feature_blocks_compare_through_the_registry() {
    let short = with_section(&OAKS.replace("oak_log[axis=y]", "oak_log"));
    let short = parse_worldgen(&short).unwrap();
    // `oak_log` names its default state, `axis=y`: the same world settings.
    assert_eq!(short.with_canonical_blocks(&registry()), oaks());
}

#[test]
fn an_unknown_field_of_a_species_is_rejected_with_its_position() {
    let src = with_section(&OAKS.replace("top: 1, skip", "tops: 1, skip"));
    let err = parse_worldgen(&src).unwrap_err();
    assert!(err.message.contains("tops"), "{err}");
    assert!(err.line > 0, "{err}");
}

#[test]
fn every_feature_rule_is_reported_at_once() {
    let mut s = oaks();
    {
        let species = &mut s.features.species[0];
        species.log = "nope".into();
        species.trunk = Trunk::Straight {
            height: Span { min: 5, max: 4 },
        };
        species.crown = Crown::Blob {
            radius: Span { min: 0, max: 2 },
            height: Span { min: 1, max: 17 },
            top: 5,
            skip: f32::NAN,
        };
    }
    {
        let placement = &mut s.features.placements[0];
        placement.biome = "core:swamp".into();
        placement.cell = 12;
        placement.chance = 1.5;
        let groves = placement.groves.as_mut().unwrap();
        groves.noise.octaves = 0;
        groves.low = 0.5;
        placement.max_slope = -1;
        placement.soil[0] = "nope".into();
        placement.species.push(SpeciesWeight {
            species: "mossholm_survival:birch".into(),
            weight: 0,
        });
    }
    let errors = validate_worldgen(&s, &registry());
    assert_eq!(
        paths(&errors),
        [
            "features.species[0].log",
            "features.species[0].trunk.height",
            "features.species[0].crown.radius",
            "features.species[0].crown.height",
            "features.species[0].crown.top",
            "features.species[0].crown.skip",
            "features.placements[0].biome",
            "features.placements[0].cell",
            "features.placements[0].chance",
            "features.placements[0].groves.noise.octaves",
            "features.placements[0].groves",
            "features.placements[0].max_slope",
            "features.placements[0].soil[0]",
            "features.placements[0].species[1].species",
            "features.placements[0].species[1].weight",
        ]
    );
}

#[test]
fn a_tree_too_wide_too_tall_or_sunk_is_refused() {
    let refused = |species: TreeSpecies| {
        let mut s = oaks();
        s.features.species[0] = species;
        // One tree per chunk column: the widest trees stay within the work budget.
        s.features.placements[0].cell = 32;
        s.features.placements[0].spread = 0;
        paths(&validate_worldgen(&s, &registry()))
    };
    let oak = oaks().features.species[0].clone();
    let with = |trunk: Span, radius: Span, height: Span, top: i32| TreeSpecies {
        trunk: Trunk::Straight { height: trunk },
        crown: Crown::Blob {
            radius,
            height,
            top,
            skip: 0.0,
        },
        ..oak.clone()
    };
    let span = |min, max| Span { min, max };
    // The reach: a radius of 32 is the last one a 3×3 draw always sees.
    assert!(refused(with(span(4, 6), span(2, 32), span(3, 4), 1)).is_empty());
    assert_eq!(
        refused(with(span(4, 6), span(2, 33), span(3, 4), 1)),
        ["features.species[0].crown.radius"]
    );
    // The height: offset 31 (a trunk of 28 and a top of 4) is the highest allowed.
    assert!(refused(with(span(28, 28), span(2, 3), span(3, 4), 4)).is_empty());
    assert_eq!(
        refused(with(span(29, 29), span(2, 3), span(3, 4), 4)),
        ["features.species[0].trunk.height"]
    );
    // The crown's lowest layer must stay above the anchor (offset 1 at least).
    assert!(refused(with(span(4, 6), span(2, 3), span(4, 4), 1)).is_empty());
    assert_eq!(
        refused(with(span(4, 6), span(2, 3), span(5, 5), 1)),
        ["features.species[0].crown.height"]
    );
}

#[test]
fn a_grid_keeps_anchors_in_their_cell_and_trunks_apart() {
    let refused = |cell: i32, spread: i32| {
        let mut s = oaks();
        s.features.placements[0].cell = cell;
        s.features.placements[0].spread = spread;
        paths(&validate_worldgen(&s, &registry()))
    };
    for cell in GRID_CELLS {
        assert!(refused(cell, 0).is_empty(), "{cell}");
        // Anchors at most `cell / 2 - 1` from the centre: two of them at least 2 apart.
        assert!(refused(cell, cell / 2 - 1).is_empty(), "{cell}");
        assert_eq!(refused(cell, cell / 2), ["features.placements[0].spread"]);
        assert_eq!(refused(cell, -1), ["features.placements[0].spread"]);
    }
    assert_eq!(refused(64, 0), ["features.placements[0].cell"]);
}

#[test]
fn feature_salts_are_unique_with_every_other_salt() {
    let mut s = oaks();
    s.features.placements[0].salt = "core:erosion".into();
    s.features.placements[0].groves.as_mut().unwrap().noise.salt = "mossholm_survival:oak".into();
    s.features.species[0].name = "not an id".into();
    let errors = validate_worldgen(&s, &registry());
    // The species' name is invalid; the placement's salt is a noise's; the grove noise's salt
    // is the species' (once that name is valid).
    assert_eq!(
        paths(&errors),
        [
            "features.species[0].name",
            "features.placements[0].salt",
            "features.placements[0].species[0].species",
        ]
    );
    assert!(matches!(errors[0], ContentError::InvalidId { .. }));
    assert!(matches!(errors[1], ContentError::DuplicateId { .. }));

    let mut s = oaks();
    s.features.placements[0].groves.as_mut().unwrap().noise.salt = "mossholm_survival:oak".into();
    let errors = validate_worldgen(&s, &registry());
    assert_eq!(paths(&errors), ["features.placements[0].groves.noise.salt"]);
}

#[test]
fn a_placement_names_each_species_once_and_needs_soil_and_species() {
    let mut s = oaks();
    let oak = s.features.placements[0].species[0].clone();
    s.features.placements[0].species.push(oak);
    s.features.placements[0].soil.clear();
    let errors = validate_worldgen(&s, &registry());
    assert_eq!(
        paths(&errors),
        [
            "features.placements[0].soil",
            "features.placements[0].species[1].species",
        ]
    );
    assert!(matches!(errors[0], ContentError::EmptyTable(_)));
    assert!(matches!(errors[1], ContentError::DuplicateId { .. }));

    let mut s = oaks();
    s.features.placements[0].species.clear();
    assert_eq!(
        paths(&validate_worldgen(&s, &registry())),
        ["features.placements[0].species"]
    );
}

/// Each bound at its edge: the last value accepted, the next refused (review of T4).
#[test]
fn every_bound_holds_at_its_edge() {
    let refused = |change: &dyn Fn(&mut crate::WorldgenSettings)| {
        let mut s = oaks();
        change(&mut s);
        paths(&validate_worldgen(&s, &registry()))
    };
    fn species(s: &mut crate::WorldgenSettings) -> &mut TreeSpecies {
        &mut s.features.species[0]
    }
    fn placement(s: &mut crate::WorldgenSettings) -> &mut TreePlacement {
        &mut s.features.placements[0]
    }
    let crown = |skip: f32, top: i32| Crown::Blob {
        radius: Span { min: 2, max: 3 },
        height: Span { min: 3, max: 3 },
        top,
        skip,
    };
    let none: [&str; 0] = [];
    // The chance of a skipped leaf, from 0 to 1.
    assert_eq!(refused(&|s| species(s).crown = crown(1.0, 1)), none);
    assert_eq!(refused(&|s| species(s).crown = crown(0.0, 1)), none);
    for skip in [1.01, -0.01, f32::INFINITY] {
        assert_eq!(
            refused(&|s| species(s).crown = crown(skip, 1)),
            ["features.species[0].crown.skip"]
        );
    }
    // The crown's top, from 0 to 4 (a crown of 3 on a trunk of 4: bottom at offset 1 + top).
    assert_eq!(refused(&|s| species(s).crown = crown(0.0, 0)), none);
    assert_eq!(
        refused(&|s| species(s).crown = crown(0.0, -1)),
        ["features.species[0].crown.top"]
    );
    // A trunk of at least one log.
    assert_eq!(
        refused(&|s| species(s).trunk = Trunk::Straight {
            height: Span { min: 0, max: 6 }
        }),
        ["features.species[0].trunk.height"]
    );
    // Weights from 1 to 1000, slopes from 0 to 16.
    assert_eq!(refused(&|s| placement(s).species[0].weight = 1000), none);
    assert_eq!(
        refused(&|s| placement(s).species[0].weight = 1001),
        ["features.placements[0].species[0].weight"]
    );
    assert_eq!(refused(&|s| placement(s).max_slope = 16), none);
    assert_eq!(
        refused(&|s| placement(s).max_slope = 17),
        ["features.placements[0].max_slope"]
    );
    // Groves need `low < high`: equal bounds would divide by zero.
    assert_eq!(
        refused(&|s| {
            let groves = placement(s).groves.as_mut().unwrap();
            groves.low = groves.high;
        }),
        ["features.placements[0].groves"]
    );
    // Air is no tree's block.
    assert_eq!(
        refused(&|s| species(s).leaves = "mossholm:air".into()),
        ["features.species[0].leaves"]
    );
}

/// The list caps: 16 soil blocks, 16 species per placement, 64 species and placements.
#[test]
fn every_list_is_capped() {
    let refused = |change: &dyn Fn(&mut crate::WorldgenSettings)| {
        let mut s = oaks();
        change(&mut s);
        paths(&validate_worldgen(&s, &registry()))
    };
    let soil = |n: usize| {
        move |s: &mut crate::WorldgenSettings| {
            s.features.placements[0].soil = vec!["mossholm_survival:grass_block".into(); n];
        }
    };
    assert!(refused(&soil(16)).is_empty());
    assert_eq!(refused(&soil(17)), ["features.placements[0].soil"]);
    let species = |n: usize| {
        move |s: &mut crate::WorldgenSettings| {
            let oak = s.features.species[0].clone();
            s.features.species = (0..n)
                .map(|i| TreeSpecies {
                    name: format!("test:oak_{i}"),
                    ..oak.clone()
                })
                .collect();
            s.features.placements[0].species = (0..n.min(17))
                .map(|i| SpeciesWeight {
                    species: format!("test:oak_{i}"),
                    weight: 1,
                })
                .collect();
        }
    };
    assert!(refused(&species(16)).is_empty());
    assert_eq!(refused(&species(17)), ["features.placements[0].species"]);
    let many = refused(&species(65));
    assert!(many.contains(&"features.species".to_owned()), "{many:?}");
    let placements = |n: usize| {
        move |s: &mut crate::WorldgenSettings| {
            let mut one = s.features.placements[0].clone();
            one.chance = 0.0;
            // Sparse cells, so the work budget holds whatever the count.
            one.cell = 32;
            one.spread = 0;
            s.features.placements = (0..n)
                .map(|i| TreePlacement {
                    salt: format!("test:grid_{i}"),
                    groves: None,
                    ..one.clone()
                })
                .collect();
        }
    };
    assert!(refused(&placements(64)).is_empty());
    assert_eq!(refused(&placements(65)), ["features.placements"]);
}

/// The work a biome's placements may cause per chunk column is bounded: a dense grid of the
/// widest trees is refused, the shipped density is far below it.
#[test]
fn the_work_per_chunk_column_is_bounded() {
    let oak = oaks().features.species[0].clone();
    // A trunk of 6 and 4 layers of 7 × 7.
    assert_eq!(oak.cells_bound(), 6 + 4 * 49);
    let mut s = oaks();
    s.features.species[0].crown = Crown::Blob {
        radius: Span { min: 2, max: 12 },
        height: Span { min: 3, max: 4 },
        top: 1,
        skip: 0.0,
    };
    // Cell 16: 4 trees per chunk column of at most 6 + 4 × 625 cells: within the budget.
    assert!(validate_worldgen(&s, &registry()).is_empty());
    // Cell 4: 64 of them, 160,384 cells.
    s.features.placements[0].cell = 4;
    s.features.placements[0].spread = 1;
    assert_eq!(
        paths(&validate_worldgen(&s, &registry())),
        ["features.placements (biome core:plains)"]
    );
}

/// `soil` and `leaves` compare through the registry like the log.
#[test]
fn soil_and_leaves_compare_through_the_registry() {
    let mut s = oaks();
    s.features.placements[0].soil[0] = "mossholm_survival:oak_log".into();
    s.features.species[0].leaves = "mossholm_survival:oak_log".into();
    let canonical = s.with_canonical_blocks(&registry());
    assert_eq!(
        canonical.features.placements[0].soil[0],
        "mossholm_survival:oak_log[axis=y]"
    );
    assert_eq!(
        canonical.features.species[0].leaves,
        "mossholm_survival:oak_log[axis=y]"
    );
}
