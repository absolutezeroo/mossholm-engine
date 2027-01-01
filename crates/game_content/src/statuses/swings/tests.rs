use ron::extensions::Extensions;

use super::*;
use crate::gauges::{GaugeSource, load_gauges};
use crate::pack::parse_manifest;
use crate::parse_ron_with;

fn notes(gauges: &[(&str, &str)], statuses: &[(&str, &str)]) -> Vec<String> {
    notes_with(gauges, statuses, &[])
}

fn notes_with(
    gauges: &[(&str, &str)],
    statuses: &[(&str, &str)],
    harms: &[(&str, &str)],
) -> Vec<String> {
    let manifest = parse_manifest(r#"(id: "m", version: "0.1.0", api_version: 1)"#).unwrap();
    let source = GaugeSource {
        dir: "content/m",
        manifest: &manifest,
        files: gauges,
        changes: &[],
    };
    let gauges = load_gauges(&[source]).unwrap().gauges;
    let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
    let statuses = (statuses.iter())
        .map(|(name, text)| ((*name).to_owned(), parse_ron_with(&options, text).unwrap()))
        .collect();
    let harms = (harms.iter())
        .map(|(name, text)| ((*name).to_owned(), parse_ron_with(&options, text).unwrap()))
        .collect();
    PackStatuses(statuses).swing_notes(&gauges, &PackHarms(harms))
}

/// It falls by 1 a second, and its status gives 2 back under 6.
fn fed(until: &str) -> Vec<String> {
    let food = format!(
        r#"(max: 20, changes: [(each_s: -1)], gives: [
            (status: "m:weak", when: gauge(name: "m:food", under: 6){until}),
        ])"#
    );
    notes(
        &[("food.ron", &food)],
        &[("m:weak", r#"(gauges: [(gauge: "m:food", each_s: 2)])"#)],
    )
}

#[test]
fn a_status_that_pushes_its_gauge_out_of_its_mark_is_told() {
    assert_eq!(
        fed(""),
        [
            "status `m:weak`, which the gauge `m:food` gives, goes on and off 900 times in a minute: given with \
             `m:food` at 5.999, ended with it at 6.032; its `until` may say a value further off"
        ]
    );
}

#[test]
fn one_that_ends_far_enough_from_where_it_starts_is_not() {
    let far = r#", until: gauge(name: "m:food", at_least: 18)"#;
    assert_eq!(fed(far), Vec::<String>::new());
    let near = r#", until: gauge(name: "m:food", at_least: 7)"#;
    assert_eq!(fed(near).len(), 1);
}

#[test]
fn what_keeps_its_player_from_what_empties_the_gauge_swings_too() {
    let stamina = r#"(max: 10, changes: [
            (each_s: -2, when: sprinting),
            (each_s: 1, when: not(sprinting)),
        ], gives: [(status: "m:tired", when: gauge(name: "m:stamina", under: 1))])"#;
    let gauges = [("stamina.ron", stamina)];
    let told = notes(&gauges, &[("m:tired", "(cannot: [sprint])")]);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("while `sprinting`"), "{told:?}");
    let told = notes(&gauges, &[("m:tired", "(body: (walk: -10))")]);
    assert_eq!(told, Vec::<String>::new(), "it slows, and the gauge stays");
}

#[test]
fn what_it_gives_at_once_counts() {
    let falls = r#"(max: 20, changes: [(each_s: -1)],
        gives: [(status: "m:s", when: gauge(name: "m:a", under: 6))])"#;
    let once = r#"(gauges: [(gauge: "m:a", once: 5)])"#;
    assert_eq!(notes(&[("a.ron", falls)], &[("m:s", once)]).len(), 1);
}

/// It passes its mark once: what heals until it is over is what most of them do.
#[test]
fn one_that_heals_past_its_mark_and_stays_there_is_not_told() {
    let life = r#"(max: 20, at_min: die, gives: [
        (status: "m:hurt", when: gauge(name: "m:life", under: 6)),
    ])"#;
    let hurt = r#"(gauges: [(gauge: "m:life", each_s: 1)])"#;
    let told = notes(&[("life.ron", life)], &[("m:hurt", hurt)]);
    assert_eq!(told, Vec::<String>::new());
}

/// It loses what both take, and only what walking does once it may not sprint.
#[test]
fn who_sprints_walks_too() {
    let stamina = r#"(max: 10, changes: [
            (each_s: 1.5),
            (each_s: -1, when: walking),
            (each_s: -1, when: sprinting),
        ], gives: [(status: "m:tired", when: gauge(name: "m:stamina", under: 1))])"#;
    let told = notes(
        &[("stamina.ron", stamina)],
        &[("m:tired", "(cannot: [sprint])")],
    );
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("while `sprinting`"), "{told:?}");
}

#[test]
fn what_resists_a_harm_resists_its_kinds() {
    let life = r#"(max: 20, changes: [(each_s: 1), (each_s: -2, harm: "m:lava")],
        gives: [(status: "m:proof", when: gauge(name: "m:life", under: 6))])"#;
    let (gauges, proof) = (
        [("life.ron", life)],
        [("m:proof", r#"(resists: {"m:burn": 100})"#)],
    );
    let burn = ("m:burn", r#"(takes_from: "m:life")"#);
    let alone = ("m:lava", r#"(takes_from: "m:life")"#);
    let kind = ("m:lava", r#"(takes_from: "m:life", kind_of: "m:burn")"#);
    let none = Vec::<String>::new();
    assert_eq!(notes_with(&gauges, &proof, &[burn, alone]), none);
    assert_eq!(notes_with(&gauges, &proof, &[burn, kind]).len(), 1);
}
