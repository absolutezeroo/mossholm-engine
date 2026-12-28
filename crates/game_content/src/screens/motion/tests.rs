//! The curves, and what a look may say of its motion: written by hand, through a style, and refused.

use std::collections::BTreeSet;

use super::super::style::{StylePack, Styles};
use super::super::{Components, MENUS, check_menu};
use super::*;
use crate::pack::parse_manifest;

#[test]
fn every_curve_goes_from_one_end_to_the_other_without_turning_back() {
    for curve in [Curve::Linear, Curve::In, Curve::Out, Curve::InOut] {
        assert_eq!((curve.at(0.0), curve.at(1.0)), (0.0, 1.0), "{curve:?}");
        assert_eq!((curve.at(-1.0), curve.at(2.0)), (0.0, 1.0), "{curve:?}");
        let steps: Vec<f32> = (0..=20_u8)
            .map(|at| curve.at(f32::from(at) / 20.0))
            .collect();
        assert!(steps.is_sorted(), "{curve:?}: {steps:?}");
    }
    assert!(Curve::In.at(0.5) < 0.5 && Curve::Out.at(0.5) > 0.5);
    assert_eq!(Curve::InOut.at(0.5), 0.5);
}

const QUIT: &str = r#"kind: Button(on_click: [Do("quit")])"#;

/// The engine's title, its Quit written `quit`, with `more` beside its root, in a pack of these `styles`.
fn title(styles: &str, quit: &str, more: &str) -> Result<ScreenLook, String> {
    let [title, ..] = &MENUS;
    assert!(title.built_in.contains(QUIT));
    let src = title.built_in.replace(QUIT, quit).replacen(
        "    root: (",
        &format!("    {more}\n    root: ("),
        1,
    );
    let manifest = parse_manifest(r#"(id: "a", version: "0.1.0", api_version: 1, depends: [])"#)
        .expect("test manifest");
    let textures = BTreeSet::from(["a:rest".to_owned()]);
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
    let components = Components::default();
    check_menu(
        title,
        "menu.ron",
        &src,
        &manifest,
        &textures,
        &components,
        &styles,
    )
    .map_err(|error| error.to_string())
}

const STYLES: &str = r##"(
    colors: {"ink": "102321"},
    styles: {
        "first": (
            states: (hover: (text: "$ink", shift: (x: 1, y: 0)), pressed: (shift: (x: 0, y: 1))),
            motion: (hover: 100, pressed: 70, curve: InOut),
        ),
        "second": (base: "first", states: (hover: (text: None)), motion: (hover: 50, pressed: None, normal: 30)),
        "still": (base: "first", states: None, motion: None),
    },
)"##;

#[test]
fn a_style_gives_each_property_or_turns_it_off() {
    let same = |styled: &str, by_hand: &str| {
        let styled = title(STYLES, &format!("{QUIT}, {styled}"), "").expect("styled");
        let by_hand = title("()", by_hand, "").expect("by hand");
        assert_eq!(styled, by_hand);
    };
    same(
        r#"style: "first""#,
        r#"kind: Button(
            on_click: [Do("quit")],
            states: (hover: (text: "102321", shift: (x: 1, y: 0)), pressed: (shift: (x: 0, y: 1))),
            motion: (hover: 100, pressed: 70, curve: InOut),
        )"#,
    );
    same(
        r#"style: "second", set: (motion: (curve: Linear))"#,
        r#"kind: Button(
            on_click: [Do("quit")],
            states: (hover: (shift: (x: 1, y: 0)), pressed: (shift: (x: 0, y: 1))),
            motion: (normal: 30, hover: 50, curve: Linear),
        )"#,
    );
    same(r#"style: "still""#, QUIT);
}

#[test]
fn a_menu_opens_under_a_veil_or_from_aside_or_both() {
    let appears = |said: &str| {
        let look = title(STYLES, QUIT, &format!("appears: ({said}),"))?;
        Ok::<_, String>(look.appears.expect("said"))
    };
    let veil = appears(r#"ms: 180, veil: "$ink""#).expect("a veil alone");
    assert_eq!((veil.veil.as_deref(), veil.from), (Some("102321"), None));
    let from = appears("ms: 180, from: (x: 0, y: 12), curve: In").expect("a place alone");
    assert_eq!((from.veil, from.curve), (None, Curve::In));
    for (said, words) in [
        ("ms: 180", "it changes nothing"),
        (r#"ms: 0, veil: "text""#, "1 to 1000 `ms`"),
        (r#"ms: 1001, veil: "text""#, "1 to 1000 `ms`"),
        ("ms: 10, from: (x: 0, y: -65)", "at most 64"),
        (r#"ms: 10, veil: "$lost""#, "unknown color `$lost`"),
        (r#"ms: 10, veil: "red""#, "red"),
        ("ms: 10, fade: true", "fade"),
    ] {
        let found = appears(said).expect_err(said);
        assert!(found.contains(words), "{said}: {found}");
    }
}

#[test]
fn what_a_button_may_not_say_is_refused() {
    let button = |said: &str| {
        title(
            "()",
            &format!(r#"kind: Button(on_click: [Do("quit")], {said})"#),
            "",
        )
    };
    for (said, words) in [
        ("motion: (hover: 1001)", "1001 milliseconds"),
        ("motion: (selected: 10)", "selected"),
        ("states: (hover: (shift: (x: 0, y: 9)))", "at most 8"),
        (r#"states: (pressed: (text: "$lost"))"#, "unknown color"),
        (r#"states: (normal: (text: "text"))"#, "normal"),
    ] {
        let found = button(said).expect_err(said);
        assert!(found.contains(words), "{said}: {found}");
    }
    for (style, words) in [
        ("motion: (hover: 1001)", "1001 milliseconds"),
        ("states: (hover: (shift: (x: 9, y: 0)))", "at most 8"),
        (r#"states: (hover: (text: "$lost"))"#, "unknown color"),
    ] {
        let styles = format!(r#"(styles: {{"x": ({style})}})"#);
        let found = title(&styles, QUIT, "").expect_err(style);
        assert!(
            found.contains("style `x`") && found.contains(words),
            "{found}"
        );
    }
    let words = r#"kind: Text(text: "a.b"), style: "first""#;
    let element = format!("{QUIT}, children: [({words})]), (kind: Panel");
    let found = title(STYLES, &element, "").expect_err("a Text");
    assert!(found.contains("of a Button, not of a Text"), "{found}");
}

#[test]
fn the_background_is_what_covers_the_whole_menu_first() {
    let whole = "layout: (at: (x: 0, y: 0), width: Percent(100), height: Percent(100))";
    let src = format!(
        r#"(root: (kind: Panel, children: [
            (kind: Image(texture: "a"), {whole}),
            (kind: Panel, {whole}),
            (kind: Panel, layout: (width: Percent(100))),
            (kind: Panel, {whole}),
        ]))"#
    );
    let look: ScreenLook = super::super::load::parse("menu.ron", &src).expect("a look");
    assert_eq!(look.background().count(), 2);
}
