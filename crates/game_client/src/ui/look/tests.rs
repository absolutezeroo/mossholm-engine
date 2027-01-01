//! The boxes of a look, for a player who asks for contrast.

use super::*;

fn element(text: &str) -> Element {
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str(text)
        .unwrap()
}

/// The background of `element`, its border and how wide that is.
fn boxed(element: &Element, over_game: bool, contrast: bool) -> (Color, Color, Val) {
    let theme = UiTheme::default().for_player(contrast);
    let mut node = Node::default();
    let framed = framed((element, over_game), &theme, &mut node, 1.0).expect("a frame");
    (framed.background.0, framed.border.left, node.border.left)
}

fn hex(hex: &str) -> Color {
    Srgba::hex(hex).unwrap().into()
}

#[test]
fn nothing_is_seen_through_what_is_behind_words() {
    let words = r#"(kind: Text(text: "a.b"), frame: (background: "00000059"))"#;
    let words = element(words);
    assert_eq!(boxed(&words, true, false).0, hex("00000059"));
    assert_eq!(boxed(&words, true, true).0, hex("000000ff"));
    // A light veil on a row: opaque, light words would be lost on it.
    let tint = element(r#"(kind: Text(text: "a.b"), frame: (background: "ffffff20"))"#);
    assert_eq!(boxed(&tint, false, true).0, hex("ffffff20"));
}

/// What is painted over the game and says nothing, or is over all of it, never hides it.
#[test]
fn the_game_is_still_seen() {
    let stripe = element(r#"(kind: Panel, frame: (background: "00000080"))"#);
    assert_eq!(boxed(&stripe, true, true).0, hex("00000080"));
    let over_all = r#"(
        kind: Panel,
        layout: (width: Percent(100), height: Percent(100)),
        frame: (background: "00000080"),
        children: [(kind: Text(text: "a.b"))],
    )"#;
    let over_all = element(over_all);
    assert_eq!(boxed(&over_all, true, true).0, hex("00000080"));
    // In a menu there is no game to see.
    assert_eq!(boxed(&over_all, false, true).0, hex("000000ff"));
}

#[test]
fn a_border_that_is_hardly_seen_is_brighter_and_wider() {
    let text = |border: &str| {
        let frame = format!(r#"frame: (border: "{border}", border_width: 1)"#);
        element(&format!(r#"(kind: Panel, {frame})"#))
    };
    let theme = UiTheme::default();
    let dark = text("202c40");
    assert_eq!(
        boxed(&dark, false, false),
        (Color::NONE, hex("202c40"), px(1))
    );
    assert_eq!(boxed(&dark, false, true), (Color::NONE, theme.text, px(2)));
    let bright = text("ffdb73");
    assert_eq!(boxed(&bright, false, true).1, hex("ffdb73"));
    // A pack's contrast that has thinner borders has these so too.
    let mut thin = UiTheme::default().for_player(true);
    thin.button_border = 1.0;
    let mut node = Node::default();
    assert!(framed((&dark, false), &thin, &mut node, 1.0).is_some());
    assert_eq!(node.border.left, px(1));
    // One that is there for its room alone.
    let none = text("00000000");
    assert_eq!(boxed(&none, false, true).1, hex("00000000"));
}
