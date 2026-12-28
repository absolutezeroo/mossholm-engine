//! What a look may say of its effects, in a menu and through a style, and what is refused.

use std::collections::BTreeSet;

use super::super::style::{StylePack, Styles};
use super::super::{Components, MENUS, ScreenLook, check_menu};
use super::*;
use crate::pack::parse_manifest;

/// The engine's menu `name` with `element` written first in it, in a pack of these `styles`.
fn with(name: &str, styles: &str, element: &str) -> Result<ScreenLook, String> {
    let menu = MENUS.iter().find(|menu| menu.name == name).unwrap();
    let first = "children: [";
    assert!(menu.built_in.contains(first));
    let src = (menu.built_in).replacen(first, &format!("{first}\n{element},"), 1);
    let manifest = r#"(id: "a", version: "0.1.0", api_version: 1, depends: [])"#;
    let manifest = parse_manifest(manifest).unwrap();
    let textures = BTreeSet::from(["a:sun".to_owned()]);
    let pack = StylePack {
        file: "styles.ron",
        manifest: &manifest,
        src: styles,
    };
    let (styles, errors) = Styles::read(&[pack], &textures);
    if !errors.is_empty() {
        let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
        return Err(errors.join("\n"));
    }
    check_menu(
        menu,
        "menu.ron",
        &src,
        &manifest,
        &textures,
        &Components::default(),
        &styles,
    )
    .map_err(|error| error.to_string())
}

const SIZE: &str = "layout: (width: Px(40), height: Px(40))";
const WHOLE: &str = r#"(kind: Panel, frame: (gradient: (round: true, colors: ["ffe0a050", "ffe0a000"])), breathes: (ms: 6000, least: 40))"#;

#[test]
fn a_menu_may_say_each_effect() {
    for element in [
        format!(
            r#"(kind: Image(texture: "sun", tint: "ffd9a0c0"), {SIZE}, breathes: (ms: 1000, least: 0))"#
        ),
        format!(r#"(kind: Image(texture: "sun", tint: "faint_text"), {SIZE})"#),
        r#"(kind: Panel, frame: (
            background: "101217",
            gradient: (toward: Right, colors: ["101217e0", "text", "10121700"]),
            shadow: (color: "00000080", at: (x: 0, y: 4), blur: 12),
        ))"#
        .to_owned(),
        r#"(kind: Text(text: "a.b", shadow: (color: "000000b0", at: (x: 1, y: 2))))"#.to_owned(),
        WHOLE.to_owned(),
        [WHOLE; MAX_BREATHING].join(", "),
    ] {
        with("title", "()", &element).unwrap_or_else(|error| panic!("{element}: {error}"));
    }
}

#[test]
fn an_effect_that_cannot_be_is_refused() {
    let gradient = |said: &str| format!("(kind: Panel, frame: (gradient: ({said})))");
    let breathes = |said: &str| WHOLE.replace("ms: 6000, least: 40", said);
    let wrong = [
        (
            gradient(r#"round: true, colors: ["text"]"#),
            "2 to 4 colors",
        ),
        (
            gradient(r#"round: true, colors: ["text", "text", "text", "text", "text"]"#),
            "2 to 4 colors",
        ),
        (gradient(r#"colors: ["text", "focus"]"#), "one of the two"),
        (
            gradient(r#"toward: Up, round: true, colors: ["text", "focus"]"#),
            "one of the two",
        ),
        (
            gradient(r#"toward: Up, colors: ["text", "warm"]"#),
            "color `warm`",
        ),
        (
            r#"(kind: Panel, frame: (shadow: (color: "text", at: (x: 0, y: 33))))"#.to_owned(),
            "at most 32",
        ),
        (
            r#"(kind: Panel, frame: (shadow: (color: "text", blur: 33)))"#.to_owned(),
            "at most 32",
        ),
        (
            r#"(kind: Text(text: "a.b", shadow: (color: "text", at: (x: -9, y: 0))))"#.to_owned(),
            "at most 8",
        ),
        (
            format!(r#"(kind: Image(texture: "sun", tint: "warm"), {SIZE})"#),
            "color `warm`",
        ),
        (breathes("ms: 999, least: 40"), "1000 to 60000"),
        (breathes("ms: 60001, least: 40"), "1000 to 60000"),
        (breathes("ms: 6000, least: 100"), "0 to 99"),
        (
            r#"(kind: Panel, breathes: (ms: 6000, least: 40))"#.to_owned(),
            "that holds nothing",
        ),
        (
            WHOLE.replacen(
                "breathes",
                r#"children: [(kind: Text(text: "a.b"))], breathes"#,
                1,
            ),
            "that holds nothing",
        ),
        (
            r#"(kind: Text(text: "a.b"), breathes: (ms: 6000, least: 40))"#.to_owned(),
            "that holds nothing",
        ),
        ([WHOLE; MAX_BREATHING + 1].join(", "), "at most 4"),
    ];
    for (element, expected) in wrong {
        let error = with("title", "()", &element).expect_err(expected);
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

/// Where what is there is built again, or where the player looks at the game.
#[test]
fn nothing_breathes_out_of_a_still_menu() {
    let error = with("crosshair", "()", WHOLE).expect_err("over the game");
    assert!(error.contains("a menu with buttons"), "{error}");
    let scroll = format!("(kind: Scroll, children: [{WHOLE}])");
    let error = with("title", "()", &scroll).expect_err("scrolled");
    assert!(error.contains("in a Scroll nor in a List"), "{error}");
}

const STYLES: &str = r##"(
    colors: {"ink": "102321"},
    styles: {
        "first": (text: (shadow: (color: "$ink", at: (x: 1, y: 2)))),
        "second": (base: "first", text: (size: 20)),
        "flat": (base: "first", text: (shadow: None)),
    },
)"##;

#[test]
fn a_style_gives_the_shadow_of_words_or_turns_it_off() {
    let same = |styled: &str, by_hand: &str| {
        let text = |more: &str, after: &str| format!(r#"(kind: Text(text: "a.b"{more}){after})"#);
        let styled = with("title", STYLES, &text("", styled)).expect("styled");
        let by_hand = with("title", "()", &text(by_hand, "")).expect("by hand");
        assert_eq!(styled, by_hand);
    };
    let shadow = r#", shadow: (color: "102321", at: (x: 1, y: 2))"#;
    same(r#", style: "first""#, shadow);
    same(r#", style: "second""#, &format!(", size: 20{shadow}"));
    same(r#", style: "flat""#, "");
    same(r#", style: "first", set: (text: (shadow: None))"#, "");

    let far = STYLES.replace("y: 2", "y: 9");
    let error = with("title", &far, "(kind: Panel)").expect_err("too far");
    assert!(error.contains("at most 8"), "{error}");
}
