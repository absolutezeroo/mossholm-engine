//! `reservoir`, `draws` and `drains`: what the server is given of them, and every way they are refused.

use super::*;
use crate::blocks::{
    LoadedPacks, PackSource, PourRule, ReservoirSideRule, load_packs, load_reservoirs,
};

const FLOWS: &str = r#"(color: (1, 1, 9), solid: false, opaque: false, placeable: false, components: [
    fluid(spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4),
          motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5,
                   sink: 0.5, current: 1.4),
          contact: (breathable: false, damage: 0, resets_fall: true))])"#;

fn packs(files: &[(&str, &str)]) -> Result<LoadedPacks, Vec<String>> {
    let mut blocks = vec![("air.ron", AIR), ("oil.ron", FLOWS)];
    blocks.extend(files);
    blocks.sort_unstable();
    let loaded = load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &blocks,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }]);
    loaded.map_err(texts)
}

fn texts(error: LoadError) -> Vec<String> {
    match error {
        LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("{other:?}"),
    }
}

/// A block of these components, and `on` for its permutations.
fn keeping(components: &str, permutations: &str) -> String {
    format!(
        r#"(color: (1, 1, 1), properties: {{ "level": int(0, 4), "on": bool }}, components: [
            push(reaction: stays), {components}], permutations: [{permutations}])"#
    )
}

/// What refuses a block of these components.
fn refused(components: &str) -> Vec<String> {
    let text = keeping(components, "");
    packs(&[("tank.ron", &text)]).expect_err("refused")
}

#[test]
fn what_a_block_keeps_and_moves_is_read_per_state() {
    let text = keeping(
        r#"reservoir(holds: 8000, shows: "level", sides: [
               (from: [up, front], may: [put]), (from: [down], may: [take, put])]),
           draws(from: [up])"#,
        r#"(when: { "on": true }, components: [
            drains(to: [down, left], sources: true, amount: 100, every_s: 1.5)])"#,
    );
    let loaded = packs(&[("tank.ron", &text)]).unwrap();
    let rule = &loaded.rules.reservoirs["mossholm:tank"];
    assert_eq!((rule.holds, &rule.accepts), (8_000, &None));
    let sides = [
        ReservoirSideRule {
            from: vec![LocalFace::Up, LocalFace::Front],
            put: true,
            take: false,
        },
        ReservoirSideRule {
            from: vec![LocalFace::Down],
            put: true,
            take: true,
        },
    ];
    assert_eq!(rule.sides, sides);
    let states = 10;
    assert_eq!(rule.turns.len(), states);
    let draws = PourRule {
        sides: vec![LocalFace::Up],
        sources: false,
        amount: 250,
        every_ms: 400,
    };
    assert_eq!(rule.draws, vec![Some(draws); states]);
    let drains = PourRule {
        sides: vec![LocalFace::Down, LocalFace::Left],
        sources: true,
        amount: 100,
        every_ms: 1_500,
    };
    let on: Vec<&PourRule> = rule.drains.iter().flatten().collect();
    assert_eq!(on, [&drains; 5], "in half of them");
    let shown = rule.shown.as_ref().unwrap();
    assert_eq!(shown.level.len(), states);
    assert!(shown.shows.iter().all(|steps| steps.len() == 5));
}

#[test]
fn the_fluids_a_block_takes_are_fluids() {
    let takes = |only: &str| keeping(&format!("reservoir(holds: 1, accepts: [{only}])"), "");
    let loaded = packs(&[
        ("all.ron", &takes("")),
        ("one.ron", &takes(r#""mossholm:oil""#)),
    ])
    .unwrap();
    let reservoirs = load_reservoirs(&loaded).unwrap();
    assert_eq!(reservoirs["mossholm:all"].accepts, None, "none named: any");
    let one = reservoirs["mossholm:one"].accepts.as_ref().unwrap();
    assert!(one.iter().eq(["mossholm:oil"]));

    let loaded = packs(&[
        ("one.ron", &takes(r#""mossholm:one""#)),
        (
            "two.ron",
            &takes(r##""mossholm:nothing", "#mossholm:nothing""##),
        ),
    ])
    .unwrap();
    let errors = texts(load_reservoirs(&loaded).unwrap_err());
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert_has(&errors, "has the fluid `mossholm:one`");
    assert_has(&errors, "has the fluid `mossholm:nothing`");
    assert_has(&errors, "has the tag `mossholm:nothing` of blocks");
}

#[test]
fn a_reservoir_that_makes_no_sense_is_refused() {
    for (components, expected) in [
        ("reservoir(holds: 0)", "`holds: 0` is not from 1 to"),
        (
            "reservoir(holds: 1000000001)",
            "`holds: 1000000001` is not from 1 to",
        ),
        (
            r#"reservoir(holds: 1, shows: "none")"#,
            "`shows` names `none`",
        ),
        (
            "reservoir(holds: 1, sides: [(from: [], may: [put])])",
            "`from` names no side",
        ),
        (
            "reservoir(holds: 1, sides: [(from: [up], may: [])])",
            "`may` is empty",
        ),
        (
            "reservoir(holds: 1, sides: [(from: [up, up], may: [put])])",
            "`from` names `up` twice",
        ),
        (
            r#"reservoir(holds: 1, shows: "on"), interact(property: "on", action: toggle)"#,
            "never writes it",
        ),
        ("draws(from: [up])", "its root list has none"),
        ("drains(to: [up])", "its root list has none"),
        (
            "reservoir(holds: 1), draws(from: [])",
            "`from` names no side: it moves nothing",
        ),
        (
            "reservoir(holds: 1), drains(to: [up, up])",
            "`to` names `up` twice",
        ),
        (
            "reservoir(holds: 1), drains(to: [up], amount: 0)",
            "`amount: 0` is not from 1 to",
        ),
        (
            "reservoir(holds: 999), draws(from: [up], sources: true)",
            "holds 999, less than 1000",
        ),
    ] {
        assert_has(&refused(components), expected);
    }
    let sides = "(from: [up], may: [put]), ".repeat(17);
    let many = refused(&format!("reservoir(holds: 1, sides: [{sides}])"));
    assert_has(&many, "`sides` has 17 entries, 16 at most");
}

/// What it holds belongs to its cell: nothing moves the block away from it.
#[test]
fn a_block_that_goes_elsewhere_keeps_no_fluid() {
    let pushed = "(color: (1, 1, 1), components: [reservoir(holds: 1)])";
    let errors = packs(&[("tank.ron", pushed)]).expect_err("refused");
    assert_has(&errors, "a push would leave it behind");
    let falls =
        "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 1), falls()])";
    let errors = packs(&[("tank.ron", falls)]).expect_err("refused");
    assert_has(&errors, "`reservoir`");
}
