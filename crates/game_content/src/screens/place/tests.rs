use std::collections::BTreeSet;

use super::*;
use crate::pack::parse_manifest;
use crate::screens::{Components, MENUS, Styles, check_hud, check_menu};

fn hud(src: &str) -> Result<ScreenLook, String> {
    let manifest = parse_manifest(r#"(id: "a", version: "0.1.0", api_version: 1)"#).unwrap();
    check_hud("a/assets/ui/hud/x.ron", src, &manifest, &BTreeSet::new())
        .map(|hud| hud.look)
        .map_err(|error| error.to_string())
}

fn menu(name: &str, src: &str) -> Result<ScreenLook, String> {
    let manifest = parse_manifest(r#"(id: "a", version: "0.1.0", api_version: 1)"#).unwrap();
    let spec = MENUS.iter().find(|spec| spec.name == name).unwrap();
    let (components, styles) = (Components::default(), Styles::default());
    let textures = BTreeSet::new();
    check_menu(
        spec,
        "x.ron",
        src,
        &manifest,
        &textures,
        &components,
        &styles,
    )
    .map_err(|error| error.to_string())
}

#[test]
fn a_display_says_where_it_would_like_to_be() {
    let look = hud(r#"(
        place: (at: TopRight, line: 3, order: 1, priority: Extra, or: BottomRight),
        root: (kind: Panel, layout: (width: Px(90)), children: [(kind: Text(value: "life"))]),
        short: (kind: Text(value: "life")),
    )"#)
    .unwrap();
    let place = look.place.unwrap();
    assert_eq!(place.at, Region::TopRight);
    assert_eq!((place.line, place.order), (Some(3), 1));
    assert_eq!(place.priority, Priority::Extra);
    assert_eq!(place.or, Some(Region::BottomRight));
    assert!(look.short.is_some());
    // The least a pack may write, and an old file.
    let bare = hud("(place: (at: Left), root: (kind: Panel))").unwrap();
    let place = bare.place.unwrap();
    assert_eq!((place.line, place.or), (None, None));
    assert_eq!(place.priority, Priority::Normal);
    assert!(hud("(root: (kind: Panel))").unwrap().place.is_none());
}

#[test]
fn what_a_place_cannot_go_with_is_refused() {
    for (src, expected) in [
        ("(place: (at: Middle), root: (kind: Panel))", "Middle"),
        (
            "(root: (kind: Panel), short: (kind: Panel))",
            "`short` is of a look with a `place`",
        ),
        (
            "(place: (at: Top), root: (kind: Panel, layout: (at: (x: 0, y: 0))))",
            "not both",
        ),
        (
            "(place: (at: Top), root: (kind: Panel), short: (kind: Panel, layout: (at: (x: 0, y: 0))))",
            "not both",
        ),
        (
            "(place: (at: Top), root: (kind: Panel, children: [(kind: Panel, layout: (width: Percent(50)))]))",
            "in percent",
        ),
        // The shorter form is checked as the whole one is.
        (
            r#"(place: (at: Top), root: (kind: Panel), short: (kind: Text(value: "b:life")))"#,
            "b:life",
        ),
        (
            "(place: (at: Top), root: (kind: Panel), short: (kind: Button(on_click: [])))",
            "only",
        ),
    ] {
        let error = hud(src).expect_err(src);
        assert!(error.contains(expected), "{src}: {error}");
    }
    // A share of a side that has a size of its own.
    hud("(place: (at: Top), root: (kind: Panel, layout: (width: Px(90)), children: [(kind: Panel, layout: (width: Percent(50)))]))")
        .unwrap();
}

#[test]
fn only_what_is_over_the_game_has_a_place() {
    let quit = r#"(place: (at: Top), root: (kind: Panel, children: [(kind: Button(on_click: [Do("quit")]))]))"#;
    let error = menu("title", quit).expect_err("a menu");
    assert!(
        error.contains("only what is drawn over the game"),
        "{error}"
    );
    let notices = r#"(kind: List(of: "notices"), children: [(kind: Text(value: "notice"))])"#;
    let with = |short: &str| {
        format!("(place: (at: Top), root: (kind: Panel, children: [{notices}]){short})")
    };
    menu("notices", &with("")).unwrap();
    // What has to be read is never said in less.
    let error = menu("notices", &with(", short: (kind: Panel)")).expect_err("a short notice");
    assert!(error.contains("always shown whole"), "{error}");
    let ruled = r#"(place: (at: TopRight), root: (kind: Panel, layout: (width: Px(90)), children: [
        (kind: Panel, layout: (responsive: [(when: (max_width: 900), gap: 6)])),
    ]))"#;
    let error = menu("statuses", ruled).expect_err("a rule");
    assert!(error.contains("responsive"), "{error}");
}

/// The names the engine goes by are those of its looks.
#[test]
fn the_arranged_are_menus_drawn_over_the_game() {
    for name in ARRANGED {
        let spec = MENUS.iter().find(|spec| spec.name == name).unwrap();
        assert!(spec.actions.is_empty(), "{name} is picked");
    }
    for name in NEVER_LEFT_OUT.iter().chain(&NEVER_HIDDEN) {
        assert!(ARRANGED.contains(name), "{name}");
    }
}
