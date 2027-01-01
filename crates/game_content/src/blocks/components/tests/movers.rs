//! The `sides` of a `container`, `gathers` and `throws`: what the server is given of them, and every way they
//! are refused.

use super::*;
use crate::blocks::{LoadedPacks, MoveRule, PackSource, SideRule, load_moved, load_packs};
use crate::items::ItemTags;
use crate::pack_rules::{ItemTagSource, load_item_tags};

const GEM: &str = r#"(tags: ["mossholm:gems"])"#;
const SCREEN: &str = r#"(
    slots: [
        (name: "in", count: 2, from: Block),
        (name: "out", count: 3, from: Block, accepts: Nothing),
        (name: "hotbar", count: 9),
    ],
)"#;

fn load(files: &[(&str, &str)]) -> Result<LoadedPacks, Vec<String>> {
    let mut blocks = vec![("air.ron", AIR)];
    blocks.extend(files);
    blocks.sort_unstable();
    let loaded = load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &blocks,
        tag_files: &[],
        item_files: &[("gem.ron", GEM), ("ore.ron", GEM), ("rag.ron", "()")],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[("box.ron", SCREEN)],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }]);
    loaded.map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("{other:?}"),
    })
}

/// A block that holds stacks, with these `sides`, these other components and these permutations.
fn holding(sides: &str, others: &str, permutations: &str) -> String {
    format!(
        r#"(color: (1, 1, 1), properties: {{ "on": bool }}, components: [
            orientable(family: horizontal), interact(action: use), push(reaction: stays),
            container(screen: "mossholm:box", sides: [{sides}]), {others}],
            permutations: [{permutations}])"#
    )
}

fn tags_of(loaded: &LoadedPacks) -> ItemTags {
    let manifest = crate::pack::parse_manifest(ENGINE_MANIFEST).unwrap();
    let source = ItemTagSource {
        dir: ENGINE_DIR,
        manifest: &manifest,
        files: &[("gems.ron", "()")],
    };
    load_item_tags(&[source], loaded).unwrap()
}

#[test]
fn a_container_says_what_passes_by_each_side() {
    let plain = holding("", "", "");
    let sided = holding(
        r#"(from: [up, front], group: "in", may: [put]), (from: [down], group: "out", may: [take, put])"#,
        "",
        "",
    );
    let loaded = load(&[("plain.ron", &plain), ("sided.ron", &sided)]).unwrap();
    let movers = &loaded.rules.movers;
    assert!(movers.blocks.is_empty());
    assert!(!movers.sides.contains_key("mossholm:plain"), "nothing does");
    let sided = &movers.sides["mossholm:sided"];
    let expected = [
        SideRule {
            from: vec![LocalFace::Up, LocalFace::Front],
            slots: 0..2,
            put: true,
            take: false,
        },
        SideRule {
            from: vec![LocalFace::Down],
            slots: 2..5,
            put: true,
            take: true,
        },
    ];
    assert_eq!(sided.sides, expected);
    // Four ways it faces, `on` or not.
    assert_eq!(sided.turns.len(), 8);
}

#[test]
fn what_a_block_moves_is_read_per_state() {
    let text = holding(
        "",
        r#"gathers(into: "in", from: [up], box: (0, 1, 0, 0, 1, 0), only: ["mossholm:gem"], count: 4,
            every_s: 1.5)"#,
        r#"(when: { "on": true }, components: [
            throws(out_of: "in", to: [front, down], on_ground: true, times: 2)])"#,
    );
    let loaded = load(&[("mover.ron", &text)]).unwrap();
    let mover = &loaded.rules.movers.blocks["mossholm:mover"];
    let gathers = MoveRule {
        slots: 0..2,
        sides: vec![LocalFace::Up],
        cells: Some([[0, 1, 0], [1, 2, 1]]),
        on_ground: false,
        only: vec!["mossholm:gem".to_owned()],
        takes: None,
        count: 4,
        every_ms: 1_500,
        times: None,
    };
    let throws = MoveRule {
        slots: 0..2,
        sides: vec![LocalFace::Front, LocalFace::Down],
        cells: None,
        on_ground: true,
        only: Vec::new(),
        takes: None,
        count: 1,
        every_ms: 400,
        times: Some(2),
    };
    assert_eq!(mover.gathers, vec![Some(gathers); 8], "in every state");
    let throwing = mover.throws.iter().flatten().count();
    assert_eq!(throwing, 4, "in those of the permutation alone");
    assert!(mover.throws.iter().flatten().all(|rule| *rule == throws));
}

#[test]
fn what_cannot_be_is_refused() {
    let sides = |sides: &str| holding(sides, "", "");
    let moves = |moves: &str| holding("", moves, "");
    let alone = r#"(color: (1, 1, 1), components: [throws(out_of: "in", to: [up])])"#.to_owned();
    for (text, expected) in [
        (
            sides(r#"(from: [up], group: "nothing", may: [put])"#),
            "`container`: `group: \"nothing\"` is no group",
        ),
        (
            sides(r#"(from: [up], group: "hotbar", may: [put])"#),
            "`container`: `group: \"hotbar\"` is no group",
        ),
        (
            sides(r#"(from: [], group: "in", may: [put])"#),
            "`from` names no side",
        ),
        (
            sides(r#"(from: [up], group: "in", may: [])"#),
            "`may` is empty",
        ),
        (
            sides(r#"(from: [up, up], group: "in", may: [put])"#),
            "`from` names `up` twice",
        ),
        (
            sides(&r#"(from: [up], group: "in", may: [put]),"#.repeat(17)),
            "17 entries, 16 at most",
        ),
        (moves(r#"gathers(into: "in")"#), "gathers from nowhere"),
        (
            moves(r#"gathers(into: "hotbar", from: [up])"#),
            "`gathers`: `into: \"hotbar\"` is no group",
        ),
        (
            moves(r#"gathers(into: "in", box: (0, 0, 0, 0, 16, 0))"#),
            "16 cells at most",
        ),
        (
            moves(r#"gathers(into: "in", from: [up], count: 0)"#),
            "`count: 0`",
        ),
        (
            moves(r#"gathers(into: "in", from: [up], every_s: 0.01)"#),
            "0.01 is not from",
        ),
        (
            moves(r#"gathers(into: "in", from: [up], only: ["gem"])"#),
            "`gem` is no name, `pack:name`",
        ),
        (moves(r#"throws(out_of: "in", to: [])"#), "throws nowhere"),
        (
            moves(r#"throws(out_of: "gone", to: [up])"#),
            "`throws`: `out_of: \"gone\"` is no group",
        ),
        (
            moves(r#"throws(out_of: "in", to: [up], count: 65)"#),
            "`count: 65`",
        ),
        (
            moves(r#"throws(out_of: "in", to: [up], times: 0)"#),
            "`times: 0`",
        ),
        (alone, "the block's own `container`: it has none"),
    ] {
        assert_has(&load(&[("bad.ron", &text)]).unwrap_err(), expected);
    }
}

#[test]
fn the_items_it_names_are_those_of_its_tags_too() {
    let throwing = |only: &str| {
        holding(
            "",
            &format!(r#"throws(out_of: "in", to: [up], only: [{only}])"#),
            "",
        )
    };
    let (all, some) = (
        throwing(""),
        throwing(r##""mossholm:rag", "#mossholm:gems""##),
    );
    let loaded = load(&[("all.ron", &all), ("some.ron", &some)]).unwrap();
    let movers = load_moved(&loaded, &tags_of(&loaded)).unwrap();
    let takes = |name: &str| {
        let rule = movers.blocks[name].throws[0].as_ref().unwrap();
        let names = rule.takes.as_ref();
        names.map(|names| names.iter().map(String::as_str).collect::<Vec<_>>())
    };
    assert_eq!(takes("mossholm:all"), None, "none named: all");
    assert_eq!(
        takes("mossholm:some").unwrap(),
        ["mossholm:gem", "mossholm:ore", "mossholm:rag"]
    );

    let wrong = throwing(r#""mossholm:nothing""#);
    let loaded = load(&[("wrong.ron", &wrong)]).unwrap();
    let Err(LoadError::Invalid(errors)) = load_moved(&loaded, &tags_of(&loaded)) else {
        panic!("nothing has this name");
    };
    let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(errors.len(), 1, "once, whatever its states: {errors:?}");
    assert_has(&errors, "`throws`: no loaded pack has the item");
}
