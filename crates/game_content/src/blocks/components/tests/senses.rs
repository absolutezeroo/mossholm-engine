//! `senses`: what the server is given of it, and every way it is refused.

use super::*;
use crate::blocks::{Counted, LoadedPacks, PackSource, load_packs, load_sensed};
use crate::items::ItemTags;
use crate::pack_rules::{ItemTagSource, load_item_tags};

const GEM: &str = r#"(tags: ["mossholm:gems"])"#;

fn packs(files: &[(&str, &str)]) -> LoadedPacks {
    let mut blocks = vec![("air.ron", AIR)];
    blocks.extend(files);
    blocks.sort_unstable();
    load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &blocks,
        tag_files: &[],
        item_files: &[("gem.ron", GEM), ("ore.ron", GEM), ("rag.ron", "()")],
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
    }])
    .unwrap()
}

/// The tags of items of the pack: that of its gems.
fn tags_of(loaded: &LoadedPacks) -> ItemTags {
    let manifest = crate::pack::parse_manifest(ENGINE_MANIFEST).unwrap();
    let source = ItemTagSource {
        dir: ENGINE_DIR,
        manifest: &manifest,
        files: &[("gems.ron", "()")],
    };
    load_item_tags(&[source], loaded).unwrap()
}

/// A block that counts `only` these items.
fn counting(only: &str) -> String {
    format!(
        r#"(color: (1, 1, 1), properties: {{ "on": bool }}, components: [
            senses(counts: stacks, only: {only}, box: (0, 1, 0, 0, 1, 0), shows: "on")])"#
    )
}

#[test]
fn what_a_block_counts_is_read_per_state() {
    let loaded = packs(&[(
        "eye.ron",
        r#"(color: (1, 1, 1), properties: { "level": int(0, 3), "wet": bool }, components: [
            senses(counts: players, box: (-2, 0, -1, 2, 3, 0), shows: "level", each: 2)])"#,
    )]);
    let rule = &loaded.rules.senses["mossholm:eye"];
    assert_eq!(rule.counts, Counted::Players);
    assert_eq!(rule.cells, [[-2, 0, -1], [3, 4, 1]], "past its last cells");
    assert_eq!((rule.each, rule.keeps_ms), (2, 500));
    assert_eq!(rule.takes, None);
    // Four steps, dry and wet: each state shows one, and keeps the rest of itself when it shows another.
    assert_eq!(rule.steps.level, [0, 0, 1, 1, 2, 2, 3, 3]);
    assert_eq!(rule.steps.shows[4], [0, 2, 4, 6]);
    assert_eq!(rule.steps.shows[1], [1, 3, 5, 7]);
    for (state, shows) in rule.steps.shows.iter().enumerate() {
        assert_eq!(shows[usize::from(rule.steps.level[state])], state);
    }
}

#[test]
fn a_block_that_cannot_count_is_refused() {
    let refused = |properties: &str, senses: &str, others: &str| {
        let text = format!(
            "(color: (1, 1, 1), properties: {{ {properties} }}, components: [senses({senses}), \
             {others}])"
        );
        errors(&[block("one", &text)])
    };
    let on = r#""on": bool"#;
    for (properties, senses, others, expected) in [
        (
            on,
            r#"counts: players, box: (0, 0, 0, 16, 0, 0), shows: "on""#,
            "",
            "16 cells at most",
        ),
        (
            on,
            r#"counts: players, box: (0, 2, 0, 0, 1, 0), shows: "on""#,
            "",
            "the lowest first",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 17, 0, 0, 20), shows: "on""#,
            "",
            "no farther than 16",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "off""#,
            "",
            "`shows` names `off`",
        ),
        (
            r#""on": int(1, 4)"#,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "on""#,
            "",
            "`shows` names `on`",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "on", each: 0"#,
            "",
            "one at least",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "on", keeps_ms: 60001"#,
            "",
            "past 60000",
        ),
        (
            on,
            r#"counts: players, only: ["mossholm:gem"], box: (0, 0, 0, 0, 0, 0), shows: "on""#,
            "",
            "says nothing of `players`",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "on", faster_than: 0"#,
            "",
            "not a speed above 0",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "on", faster_than: NaN"#,
            "",
            "not a speed above 0",
        ),
        (
            on,
            r#"counts: stacks, box: (0, 0, 0, 0, 0, 0), shows: "on", faster_than: 2"#,
            "",
            "said of `players` alone",
        ),
        (
            on,
            r#"counts: fluid, box: (0, 0, 0, 0, 0, 0), shows: "on", came_by: [front]"#,
            "",
            "said of `players` alone",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "on", came_by: [up, up]"#,
            "",
            "names a side twice",
        ),
        (
            on,
            r#"counts: held, box: (0, 0, 0, 4, 12, 0), shows: "on""#,
            "",
            "more than 64 cells",
        ),
        (
            on,
            r#"counts: fluid, box: (0, 0, 0, 4, 12, 0), shows: "on""#,
            "",
            "more than 64 cells",
        ),
        (
            on,
            r#"counts: fullness, box: (0, 0, 0, 0, 0, 0), shows: "on", each: 2"#,
            "",
            "no `each`",
        ),
        (
            on,
            r#"counts: fullness, only: ["mossholm:gem"], box: (0, 0, 0, 0, 0, 0), shows: "on""#,
            "",
            "no `only`",
        ),
        (
            on,
            r#"counts: items, only: ["gem"], box: (0, 0, 0, 0, 0, 0), shows: "on""#,
            "",
            "`gem` is no name, `pack:name`",
        ),
        (
            on,
            r#"counts: players, box: (0, 0, 0, 0, 0, 0), shows: "on""#,
            r#"interact(property: "on", action: toggle)"#,
            "`interact` never writes it",
        ),
    ] {
        assert_has(&refused(properties, senses, others), expected);
    }
}

#[test]
fn the_items_a_block_names_are_those_of_its_tags_too() {
    let loaded = packs(&[
        ("all.ron", &counting("[]")),
        ("one.ron", &counting(r#"["mossholm:rag"]"#)),
        (
            "some.ron",
            &counting(r##"["mossholm:rag", "#mossholm:gems"]"##),
        ),
    ]);
    let tags = tags_of(&loaded);
    let senses = load_sensed(&loaded, &tags).unwrap();
    let takes = |name: &str| {
        let takes = senses[name].takes.as_ref();
        takes.map(|names| names.iter().map(String::as_str).collect::<Vec<_>>())
    };
    assert_eq!(takes("mossholm:all"), None, "none named: all");
    assert_eq!(takes("mossholm:one").unwrap(), ["mossholm:rag"]);
    assert_eq!(
        takes("mossholm:some").unwrap(),
        ["mossholm:gem", "mossholm:ore", "mossholm:rag"]
    );
}

#[test]
fn what_a_block_that_counts_fluid_names_is_a_fluid() {
    const FLOWS: &str = r#"(color: (1, 1, 9), solid: false, opaque: false, placeable: false, components: [
        fluid(spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4),
              motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5,
                       sink: 0.5, current: 1.4),
              contact: (breathable: false, damage: 0, resets_fall: true))])"#;
    let fluid = |only: &str| counting(only).replace("counts: stacks", "counts: fluid");
    let loaded = packs(&[
        ("oil.ron", FLOWS),
        ("one.ron", &fluid(r#"["mossholm:oil"]"#)),
    ]);
    let senses = load_sensed(&loaded, &tags_of(&loaded)).unwrap();
    let takes = senses["mossholm:one"].takes.as_ref().unwrap();
    assert!(takes.iter().eq(["mossholm:oil"]));

    // An item, and a block that is none.
    let loaded = packs(&[
        ("one.ron", &fluid(r#"["mossholm:gem"]"#)),
        ("two.ron", &fluid(r#"["mossholm:one"]"#)),
        ("tag.ron", &fluid(r##"["#mossholm:gems"]"##)),
    ]);
    let Err(LoadError::Invalid(errors)) = load_sensed(&loaded, &tags_of(&loaded)) else {
        panic!("none of them is a fluid");
    };
    let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(errors.len(), 3);
    assert_has(&errors, "has the fluid `mossholm:gem`");
    assert_has(&errors, "has the fluid `mossholm:one`");
    assert_has(&errors, "has the tag `mossholm:gems` of blocks");
}

#[test]
fn a_name_that_nothing_has_is_refused() {
    let loaded = packs(&[
        ("one.ron", &counting(r#"["mossholm:nothing"]"#)),
        ("tag.ron", &counting(r##"["#mossholm:nothing"]"##)),
        ("far.ron", &counting(r#"["other:gem"]"#)),
    ]);
    let tags = tags_of(&loaded);
    let Err(LoadError::Invalid(errors)) = load_sensed(&loaded, &tags) else {
        panic!("nothing has these names");
    };
    let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(errors.len(), 3);
    assert_has(&errors, "no loaded pack has the item `mossholm:nothing`");
    assert_has(&errors, "has the tag `mossholm:nothing` of items");
    assert_has(&errors, "does not depend on `other`");
}
