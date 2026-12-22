//! The `features` section (forests stage G2): programs, kinds and placements, every rule at its
//! path, the exact bounds measured from the programs, the work bound, salts and canonical blocks.

use super::*;
use crate::{load_worldgen, parse_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/worldgen.ron");

/// A small library (a stem of three with a cell beside its top, and a stem of four), a kind
/// drawing it with oak branches and leaves, and oaks on the plains.
const OAKS: &str = r#"
    features: (
        programs: {
            "test:small": [["uu[e]u", "uuu"]],
        },
        kinds: [
            (
                name: "test:oak",
                programs: "test:small",
                stem: "mossholm_survival:oak_branch",
                taper: 1,
                limb_radius: 7,
                cover: Some((
                    block: "mossholm_survival:oak_leaves[placed=false]",
                    around: 2,
                    radius: 2,
                    height: 1,
                    skip: 0.3,
                )),
            ),
        ],
        placements: [
            (
                biome: "core:plains",
                salt: "test:plains_oaks",
                cell: 16,
                spread: 4,
                chance: 0.3,
                groves: Some((
                    noise: (salt: "test:oak_groves", period: 96.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
                    low: -0.1,
                    high: 0.4,
                )),
                max_slope: 2,
                ground: ["mossholm_survival:grass_block"],
                kinds: [(kind: "test:oak", weight: 1)],
            ),
        ],
    ),
"#;

fn registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

/// The shipped file with `section` as its `features`.
fn with_section(section: &str) -> String {
    crate::test_support::worldgen_with_features(SHIPPED_WORLDGEN, section)
}

fn oaks() -> crate::WorldgenSettings {
    load_worldgen(&with_section(OAKS), &registry()).unwrap()
}

/// The errors of the section `section`, by path.
fn errors_of(section: &str) -> Vec<String> {
    let settings = parse_worldgen(&with_section(section)).unwrap();
    paths(&validate_worldgen(&settings, &registry()))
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
            | ContentError::InvalidProgram { at, .. }
            | ContentError::EmptyTable(at) => at.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_file_without_features_has_none_and_the_shipped_section_loads() {
    let bare = crate::test_support::worldgen_without_features(SHIPPED_WORLDGEN);
    let plain = load_worldgen(&bare, &registry()).unwrap();
    assert_eq!(plain.features, FeatureSettings::default());
    // The shipped file loads with its oaks and their library.
    let shipped = load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap();
    assert_eq!(shipped.features.kinds.len(), 12);
    assert!(
        shipped.features.programs["mossholm_survival:oak"]
            .iter()
            .all(|class| class.len() == 8)
    );

    let mut settings = oaks();
    // Written short: not canonical.
    settings.sea = None;
    let oak = &settings.features.kinds[0];
    // Measured from the programs: the stem one cell sideways, the cover two more; the top a
    // stem cell three up plus a cover layer; the most cells one feature draws.
    let bounds = oak.bounds(&settings.features.programs);
    assert_eq!((bounds.stem_reach, bounds.reach, bounds.top), (1, 3, 4));
    assert!(bounds.cells > 4, "{bounds:?}");
    // Every block of the section is written canonically already.
    assert_eq!(settings.with_canonical_blocks(&registry()), settings);
    assert_eq!(
        stem_states(&registry(), "mossholm_survival:oak_branch").map(|ids| ids.len()),
        Some(8)
    );
}

#[test]
fn feature_blocks_compare_through_the_registry() {
    // A cover named by its type, `oak_log`, is its default state `axis=y`; the stem stays the
    // type it names.
    let by_type = OAKS.replace(
        "block: \"mossholm_survival:oak_leaves\"",
        "block: \"mossholm_survival:oak_log\"",
    );
    let by_state = OAKS.replace(
        "block: \"mossholm_survival:oak_leaves\"",
        "block: \"mossholm_survival:oak_log[axis=y]\"",
    );
    let short = parse_worldgen(&with_section(&by_type)).unwrap();
    let full = load_worldgen(&with_section(&by_state), &registry()).unwrap();
    let canonical = short.with_canonical_blocks(&registry());
    assert_eq!(canonical.features, full.features);
    assert_eq!(
        canonical.features.kinds[0].stem,
        "mossholm_survival:oak_branch"
    );
}

#[test]
fn an_unknown_field_of_a_kind_is_rejected_with_its_position() {
    let src = with_section(&OAKS.replace("taper: 1,", "tapers: 1,"));
    let err = parse_worldgen(&src).unwrap_err();
    assert!(err.message.contains("tapers"), "{err}");
    assert!(err.line > 0, "{err}");
}

#[test]
fn every_feature_rule_is_reported_at_once() {
    let bad = OAKS
        .replace("\"uuu\"", "\"uux\", \"ud\", \"d\"")
        .replace(
            "stem: \"mossholm_survival:oak_branch\"",
            "stem: \"mossholm_survival:oak_log\"",
        )
        .replace("taper: 1,", "taper: 0,")
        .replace("limb_radius: 7,", "limb_radius: 8,")
        .replace("around: 2,", "around: 9,")
        .replace(
            "radius: 2,\n                    height: 1,",
            "radius: 5,\n                    height: 4,",
        )
        .replace("skip: 0.3,", "skip: 1.5,")
        .replace("cell: 16,", "cell: 12,")
        .replace("chance: 0.3,", "chance: 2.0,")
        .replace("max_slope: 2,", "max_slope: 17,")
        .replace("\"mossholm_survival:grass_block\"", "\"test:nothing\"")
        .replace(
            "(kind: \"test:oak\", weight: 1)",
            "(kind: \"test:oak\", weight: 0), (kind: \"test:pine\", weight: 1)",
        );
    let found = errors_of(&bad);
    for expected in [
        "features.programs[\"test:small\"][0][1]",
        "features.programs[\"test:small\"][0][2]",
        "features.kinds[0].programs",
        "features.kinds[0].stem",
        "features.kinds[0].taper",
        "features.kinds[0].limb_radius",
        "features.kinds[0].cover.around",
        "features.kinds[0].cover.radius",
        "features.kinds[0].cover.height",
        "features.kinds[0].cover.skip",
        "features.placements[0].cell",
        "features.placements[0].chance",
        "features.placements[0].max_slope",
        "features.placements[0].ground[0]",
        "features.placements[0].kinds[0].weight",
        "features.placements[0].kinds[1].kind",
    ] {
        assert!(
            found.contains(&expected.to_owned()),
            "{expected} not in {found:#?}"
        );
    }
}

/// A program decodes or is refused at its path; an empty class and an unknown library too.
#[test]
fn programs_are_checked_at_their_path() {
    let found = errors_of(&OAKS.replace("[[\"uu[e]u\", \"uuu\"]]", "[[\"u[e\"], [], [\"ued\"]]"));
    assert!(
        found.contains(&"features.programs[\"test:small\"][0][0]".to_owned()),
        "{found:?}"
    );
    assert!(
        found.contains(&"features.programs[\"test:small\"][1]".to_owned()),
        "{found:?}"
    );
    assert!(
        found.contains(&"features.programs[\"test:small\"][2][0]".to_owned()),
        "{found:?}"
    );
    let found = errors_of(&OAKS.replace("programs: \"test:small\"", "programs: \"test:other\""));
    assert!(
        found.contains(&"features.kinds[0].programs".to_owned()),
        "{found:?}"
    );
    let found = errors_of(&OAKS.replace("[[\"uu[e]u\", \"uuu\"]]", "[]"));
    assert!(
        found.contains(&"features.programs[\"test:small\"]".to_owned()),
        "{found:?}"
    );
}

/// A stem past 10 blocks sideways (features could not yield exactly), a feature past 32 blocks
/// sideways or tall: refused; at the edge: kept.
#[test]
fn a_feature_too_wide_or_too_tall_is_refused() {
    let with_program = |program: &str, radius: i32| {
        errors_of(
            &OAKS
                .replace("[[\"uu[e]u\", \"uuu\"]]", &format!("[[{program:?}]]"))
                .replace(
                    "radius: 2,\n                    height: 1,",
                    &format!("radius: {radius},\n                    height: 1,"),
                ),
        )
    };
    let east = |n: usize| format!("u{}", "e".repeat(n));
    assert!(
        with_program(&east(10), 4).is_empty(),
        "{:?}",
        with_program(&east(10), 4)
    );
    assert!(with_program(&east(11), 4).contains(&"features.kinds[0].programs".to_owned()));
    let tall = |n: usize| "u".repeat(n);
    // The top stem cell at 30 plus a cover layer: 31, kept; one more: 32, refused.
    assert!(with_program(&tall(30), 2).is_empty());
    assert!(with_program(&tall(31), 2).contains(&"features.kinds[0].programs".to_owned()));
}

#[test]
fn a_grid_keeps_anchors_in_their_cell() {
    for cell in GRID_CELLS {
        let spread = |spread: i32| {
            errors_of(&OAKS.replace(
                "cell: 16,\n                spread: 4,",
                &format!("cell: {cell},\n                spread: {spread},"),
            ))
        };
        assert!(spread(cell / 2 - 1).is_empty(), "cell {cell}");
        assert!(
            spread(cell / 2).contains(&"features.placements[0].spread".to_owned()),
            "cell {cell}"
        );
    }
}

#[test]
fn feature_salts_are_unique_with_every_other_salt() {
    let found = errors_of(&OAKS.replace("salt: \"test:plains_oaks\"", "salt: \"test:oak\""));
    assert!(
        found
            .iter()
            .any(|path| path.contains("features.placements[0].salt")
                || path.contains("features.kinds[0].name")),
        "{found:?}"
    );
}

#[test]
fn a_placement_names_each_kind_once_and_needs_ground_and_kinds() {
    let found = errors_of(&OAKS.replace(
        "(kind: \"test:oak\", weight: 1)",
        "(kind: \"test:oak\", weight: 1), (kind: \"test:oak\", weight: 2)",
    ));
    assert_eq!(found, ["features.placements[0].kinds[1].kind"]);
    let found = errors_of(
        &OAKS
            .replace("[\"mossholm_survival:grass_block\"]", "[]")
            .replace("[(kind: \"test:oak\", weight: 1)]", "[]"),
    );
    assert_eq!(
        found,
        [
            "features.placements[0].ground",
            "features.placements[0].kinds"
        ]
    );
}

/// The work per chunk column is bounded: a dense grid of large features is refused.
#[test]
fn the_work_per_chunk_column_is_bounded() {
    // A broad program: a stem of 8 and a ring of limbs, its cover 4 wide.
    let broad = "uuuuuuuu[eeee][wwww][nnnn][ssss]";
    let dense = OAKS
        .replace("[[\"uu[e]u\", \"uuu\"]]", &format!("[[{broad:?}]]"))
        .replace(
            "radius: 2,\n                    height: 1,",
            "radius: 4,\n                    height: 3,",
        )
        .replace(
            "cell: 16,\n                spread: 4,",
            "cell: 4,\n                spread: 1,",
        );
    let found = errors_of(&dense);
    assert!(
        found.contains(&"features.placements (biome core:plains)".to_owned()),
        "{found:?}"
    );
    assert!(errors_of(OAKS).is_empty());
}

#[test]
fn every_list_is_capped() {
    let many_kinds = (0..=MAX_KINDS)
        .map(|i| {
            format!(
                "(name: \"test:k{i}\", programs: \"test:small\", stem: \"mossholm_survival:oak_branch\", taper: 1, limb_radius: 7, cover: None)"
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let section = OAKS.replacen("kinds: [\n", &format!("kinds: [\n{many_kinds},\n"), 1);
    assert!(errors_of(&section).contains(&"features.kinds".to_owned()));
    let many_programs = ["\"u\""; MAX_CLASS_PROGRAMS + 1].join(", ");
    let section = OAKS.replace("[[\"uu[e]u\", \"uuu\"]]", &format!("[[{many_programs}]]"));
    assert!(errors_of(&section).contains(&"features.programs[\"test:small\"][0]".to_owned()));
    let many_classes = ["[\"u\"]"; MAX_SIZE_CLASSES + 1].join(", ");
    let section = OAKS.replace("[[\"uu[e]u\", \"uuu\"]]", &format!("[{many_classes}]"));
    assert!(errors_of(&section).contains(&"features.programs[\"test:small\"]".to_owned()));
}

/// The cover's offsets: a round slab, its rim the outer ring and the top and bottom layers.
#[test]
fn a_cover_is_a_round_slab_with_its_rim() {
    let offsets = cover_offsets(1, 0);
    assert_eq!(offsets.len(), 9, "radius 1: a 3 × 3 square");
    assert!(offsets.iter().any(|&(o, rim)| o == [0, 0, 0] && !rim));
    assert!(offsets.iter().all(|&(o, rim)| o == [0, 0, 0] || rim));
    let offsets = cover_offsets(2, 1);
    // Radius 2: 21 cells a layer (5 × 5 without its corners), three layers.
    assert_eq!(offsets.len(), 63);
    assert!(
        offsets
            .iter()
            .filter(|(o, _)| o[1] != 0)
            .all(|&(_, rim)| rim)
    );
    assert!(cover_offsets(0, 0) == vec![([0, 0, 0], false)]);
}

/// Forests stage F6: climate weights, density and dithering are optional (the shipped tests'
/// sections leave them out and load), read when given, and refused at their path when out of
/// bounds; a bump is 1 at its centre and 0 from its half width on.
#[test]
fn climate_fits_and_dithering_are_read_and_bounded() {
    assert!(oaks().features.placements[0].density.is_none());
    assert_eq!(oaks().features.placements[0].dither, 0);
    let fitted = OAKS
        .replace(
            "(kind: \"test:oak\", weight: 1)",
            "(kind: \"test:oak\", weight: 1, climate: Some((temperature: Some((center: 0.2, half_width: 0.5)))))",
        )
        .replace(
            "max_slope: 2,",
            "max_slope: 2,\n                density: Some((humidity: Some((center: -0.1, half_width: 1.0)))),\n                dither: 6,",
        );
    let settings = load_worldgen(&with_section(&fitted), &registry()).unwrap();
    let placement = &settings.features.placements[0];
    assert_eq!(placement.dither, 6);
    let density = placement.density.unwrap();
    assert_eq!(density.at(0.9, -0.1), 1.0);
    assert_eq!(density.at(0.0, 0.9), 0.0);
    let fit = placement.kinds[0].climate.unwrap();
    assert_eq!(
        fit.at(0.2, 5.0),
        1.0,
        "no humidity bump: humidity counts for 1"
    );
    assert_eq!(fit.at(0.7, 0.0), 0.0);
    let half = fit.at(0.45, 0.0);
    assert!((half - 0.5625).abs() < 1e-6, "(1 - 0.25)² = {half}");

    let bad = OAKS
        .replace(
            "(kind: \"test:oak\", weight: 1)",
            "(kind: \"test:oak\", weight: 1, climate: Some((temperature: Some((center: 3.0, half_width: 0.0)))))",
        )
        .replace(
            "max_slope: 2,",
            "max_slope: 2,\n                density: Some(()),\n                dither: 17,",
        );
    let found = errors_of(&bad);
    for expected in [
        "features.placements[0].kinds[0].climate.temperature.center",
        "features.placements[0].kinds[0].climate.temperature.half_width",
        "features.placements[0].density.temperature",
        "features.placements[0].dither",
    ] {
        assert!(
            found.contains(&expected.to_owned()),
            "{expected} not in {found:#?}"
        );
    }
}

/// ADR 0015, step W10d: a program below its origin needs a `lift`, a `lift` a placement with an
/// `above_sea`, and each stays in its range.
#[test]
fn a_lifted_kind_stands_on_roots_in_its_band() {
    let rooted = OAKS
        .replace("[[\"uu[e]u\", \"uuu\"]]", "[[\"[edd]uu\"]]")
        .replace("limb_radius: 7,", "limb_radius: 7, lift: 3,")
        .replace(
            "max_slope: 2,",
            "max_slope: 2, above_sea: Some((min: -3, max: 1)),",
        );
    assert_eq!(errors_of(&rooted), [""; 0]);
    let kind = ["features.kinds[0].programs"];
    assert_eq!(errors_of(&rooted.replace("lift: 3,", "")), kind);
    let deep = format!("[e{}]uu", "d".repeat(25));
    assert_eq!(errors_of(&rooted.replace("[edd]uu", &deep)), kind);
    assert_eq!(
        errors_of(&rooted.replace("lift: 3,", "lift: 9,")),
        ["features.kinds[0].lift"]
    );
    assert_eq!(
        errors_of(&rooted.replace("above_sea: Some((min: -3, max: 1)),", "")),
        ["features.placements[0].kinds[0].kind"]
    );
    for band in ["min: 2, max: 1", "min: -17, max: 1", "min: 0, max: 65"] {
        assert_eq!(
            errors_of(&rooted.replace("min: -3, max: 1", band)),
            ["features.placements[0].above_sea"],
            "{band}"
        );
    }
}
