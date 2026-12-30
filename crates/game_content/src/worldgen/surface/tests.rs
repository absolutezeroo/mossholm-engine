//! Surface rules: their order, and every mistake refused at its path.

use super::*;
use crate::worldgen::{WorldgenSettings, load_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");

fn registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

fn rule(text: &str) -> SurfaceRule {
    crate::parse_ron(text).unwrap()
}

fn with(rules: &[&str]) -> WorldgenSettings {
    let mut settings = load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap();
    settings.surface = rules.iter().map(|text| rule(text)).collect();
    settings
}

fn errors(rules: &[&str]) -> Vec<String> {
    validate_worldgen(&with(rules), &registry())
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_rule_reads_its_conditions() {
    let full = r#"(name: "t:cap", priority: 5, biomes: ["core:mountains"], height: Some((90, 300)),
        offset: Some("mossholm_survival:detail"), slope: Some((0, 1.5)), course: Some((-2, 3.5)),
        where: Some("mossholm_survival:erosion"), top: "mossholm_survival:snow_block",
        filler: Some("mossholm_survival:dirt"))"#;
    let read = rule(full);
    assert_eq!(read.height, Some((90, 300)));
    assert_eq!(read.course, Some((-2.0, 3.5)));
    assert_eq!(read.mask.as_deref(), Some("mossholm_survival:erosion"));
    assert_eq!(errors(&[full]), [""; 0]);
    // A misspelt condition would silently cover everything.
    let misspelt = r#"(name: "t:cap", heigth: Some((90, 300)), top: "t:b")"#;
    assert!(crate::parse_ron::<SurfaceRule>(misspelt).is_err());
}

#[test]
fn the_highest_priority_is_asked_first_then_the_first_name() {
    let rules = [
        rule(r#"(name: "b:late", top: "t:b")"#),
        rule(r#"(name: "a:low", priority: -1, top: "t:b")"#),
        rule(r#"(name: "z:high", priority: 2, top: "t:b")"#),
        rule(r#"(name: "a:early", top: "t:b")"#),
    ];
    let names = |rules: &[SurfaceRule]| -> Vec<String> {
        surface_order(rules)
            .iter()
            .map(|rule| rule.name.clone())
            .collect()
    };
    assert_eq!(names(&rules), ["z:high", "a:early", "b:late", "a:low"]);
    let mut reversed = rules.clone();
    reversed.reverse();
    assert_eq!(names(&reversed), names(&rules));
}

#[test]
fn every_mistake_is_refused_at_its_path() {
    let found = errors(&[
        r#"(name: "nope", priority: 1001, biomes: ["core:nowhere"], height: Some((10, 5)),
            slope: Some((2, 1)), where: Some("t:nothing"), top: "t:gone",
            filler: Some("t:gone_too"))"#,
        r#"(name: "t:twice", offset: Some("mossholm_survival:detail"),
            top: "mossholm_survival:dirt")"#,
        r#"(name: "t:twice", height: Some((0, 512)), course: Some((3, 65)),
            top: "mossholm_survival:dirt")"#,
    ]);
    for expected in [
        "surface[0].name",
        "surface[0].priority",
        "surface[0].biomes[0]",
        "surface[0].height",
        "surface[0].slope",
        "surface[0].where",
        "surface[0].top",
        "surface[0].filler",
        "surface[1].offset",
        "surface[2].name",
        "surface[2].height",
        "surface[2].course",
    ] {
        assert!(
            found.iter().any(|error| error.contains(expected)),
            "no `{expected}` in {found:#?}"
        );
    }
    assert_eq!(found.len(), 12, "{found:#?}");
}

/// A rule's blocks are the land's like a biome's. Failed before: a rule covered the
/// land with air or with a block that has holes.
#[test]
fn a_rule_covers_the_land_with_full_solid_cubes() {
    let found = errors(&[
        r#"(name: "t:hollow", top: "mossholm:air")"#,
        r#"(name: "t:holes", top: "mossholm_survival:dirt",
            filler: Some("mossholm_survival:glass"))"#,
    ]);
    assert_eq!(
        found,
        [
            "surface[0].top: the land cannot be made of `mossholm:air`: expected a solid, full, \
             opaque cube that needs no support",
            "surface[1].filler: the land cannot be made of `mossholm_survival:glass`: expected a \
             solid, full, opaque cube that needs no support",
        ]
    );
}

/// The rules' own fields are bounded: each is computed for each column its rule reaches.
#[test]
fn the_work_of_the_rules_is_bounded() {
    let rules: Vec<String> = (0..10)
        .map(|i| {
            format!(
                r#"(name: "t:r{i}", where: Some("mossholm_survival:continentalness"),
                    top: "mossholm_survival:dirt")"#
            )
        })
        .collect();
    let rules: Vec<&str> = rules.iter().map(String::as_str).collect();
    // Five octaves each.
    assert_eq!(errors(&rules[..9]), [""; 0]);
    assert!(errors(&rules)[0].contains("at most 48 noise octaves"));
}
