//! What an element is drawn with in the end: the same look with styles and written out by hand are
//! equal. And what is refused, by whom, and what stays then.

use super::super::component::Components;
use super::super::load::parse;
use super::super::{MENUS, check_menu};
use super::*;
use crate::pack::{PackManifest, parse_manifest};

/// A pack: its id, the one it depends on, and its `styles.ron`.
type Pack<'a> = (&'a str, &'a str, &'a str);

fn manifest(id: &str, depends: &str) -> PackManifest {
    let depends = if depends.is_empty() {
        String::new()
    } else {
        format!(r#"(id: "{depends}", version: "^0.1")"#)
    };
    parse_manifest(&format!(
        r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#
    ))
    .expect("test manifest")
}

/// The same few textures in each of the packs `a`, `b` and `c`.
fn textures() -> BTreeSet<String> {
    ["a", "b", "c"]
        .iter()
        .flat_map(|pack| {
            ["rest", "lit", "down", "off", "page"].map(|name| format!("{pack}:{name}"))
        })
        .collect()
}

/// The styles of `packs` and what was left out of them.
fn read(packs: &[Pack<'_>]) -> (Styles, Vec<String>) {
    let manifests: Vec<PackManifest> = packs
        .iter()
        .map(|(id, depends, _)| manifest(id, depends))
        .collect();
    let packs: Vec<StylePack<'_>> = packs
        .iter()
        .zip(&manifests)
        .map(|((id, _, src), manifest)| StylePack {
            file: id,
            manifest,
            src,
        })
        .collect();
    let (styles, errors) = Styles::read(&packs, &textures());
    (styles, errors.iter().map(ToString::to_string).collect())
}

fn sound(packs: &[Pack<'_>]) -> Styles {
    let (styles, errors) = read(packs);
    assert_eq!(errors, Vec::<String>::new());
    styles
}

/// What is wrong with the one style file `src`.
fn refused(src: &str) -> String {
    read(&[("a", "", src)]).1.join("\n")
}

fn look(element: &str) -> ScreenLook {
    let src = format!("(root: (kind: Panel, children: [{element}]))");
    parse("menu.ron", &src).unwrap_or_else(|error| panic!("{error}: {src}"))
}

/// `element` in a menu of the pack `id`, dressed, and what is wrong with it.
fn dressed(styles: &Styles, (id, depends): (&str, &str), element: &str) -> (ScreenLook, String) {
    let (manifest, textures) = (manifest(id, depends), textures());
    let mut look = look(element);
    let (_, problems, _) = styles.dress(
        &Author::new(&manifest, &textures),
        &Origins::default(),
        &mut look,
    );
    (look, problems.join("\n"))
}

/// In a menu of the pack `a`, `element` is drawn as `by_hand` is, which has no style.
fn assert_same(styles: &Styles, element: &str, by_hand: &str) {
    let (found, problems) = dressed(styles, ("a", ""), element);
    assert_eq!(problems, "", "{element}");
    assert_eq!(found, look(by_hand), "{element}");
}

/// Why a menu of the pack `a` may not have `element`.
fn problems(styles: &Styles, element: &str) -> String {
    dressed(styles, ("a", ""), element).1
}

const FULL: &str = r##"(
    colors: {"ink": "102321", "pale": "faint_text"},
    styles: {
        "action": (
            slice: 4,
            textures: (normal: "rest", hover: "lit", pressed: "down", disabled: "off"),
            text: (color: "$ink", size: 18),
        ),
        "quiet": (base: "action", textures: (hover: None), text: (color: "$pale")),
        "large": (base: "quiet", text: (size: 24)),
        "bare": (base: "action", textures: None, text: None),
        "anew": (base: "bare", textures: (normal: "down")),
        "words": (text: (color: "$ink", size: 30)),
        "page": (image: "page", slice: 8),
    },
)"##;

fn full() -> Styles {
    sound(&[("a", "", FULL)])
}

#[test]
fn a_button_with_a_style_is_the_one_written_by_hand() {
    assert_same(
        &full(),
        r#"(kind: Button(on_click: []), style: "action", children: [(kind: Text(text: "a.b"))])"#,
        r#"(
            kind: Button(on_click: [], textures: (normal: "a:rest", hover: "a:lit", pressed: "a:down", disabled: "a:off")),
            slice: 4,
            children: [(kind: Text(text: "a.b", color: "102321", size: 18))],
        )"#,
    );
    // The full name means the same.
    assert_same(
        &full(),
        r#"(kind: Button(on_click: []), style: "a:page")"#,
        r#"(kind: Button(on_click: []), image: "a:page", slice: 8)"#,
    );
}

/// Through two bases: one state turned off, one property of the words changed, the rest as it was.
#[test]
fn every_property_is_inherited_alone() {
    assert_same(
        &full(),
        r#"(kind: Button(on_click: []), style: "large", children: [(kind: Text(text: "a.b"))])"#,
        r#"(
            kind: Button(on_click: [], textures: (normal: "a:rest", pressed: "a:down", disabled: "a:off")),
            slice: 4,
            children: [(kind: Text(text: "a.b", color: "faint_text", size: 24))],
        )"#,
    );
}

/// What is turned off is not there: neither the words' colour, nor the `slice` of no texture. What comes
/// over it starts from nothing.
#[test]
fn a_whole_group_is_turned_off() {
    assert_same(
        &full(),
        r#"(kind: Button(on_click: []), style: "bare", children: [(kind: Text(text: "a.b"))])"#,
        r#"(kind: Button(on_click: []), children: [(kind: Text(text: "a.b"))])"#,
    );
    assert_same(
        &full(),
        r#"(kind: Button(on_click: []), style: "anew")"#,
        r#"(kind: Button(on_click: [], textures: (normal: "a:down")), slice: 4)"#,
    );
}

#[test]
fn an_element_changes_one_property_for_itself() {
    let styles = full();
    for (set, by_hand) in [
        (
            r#"(textures: (hover: None))"#,
            r#"kind: Button(on_click: [], textures: (normal: "a:rest", pressed: "a:down", disabled: "a:off")), slice: 4"#,
        ),
        (
            r#"(textures: (hover: "down"))"#,
            r#"kind: Button(on_click: [], textures: (normal: "a:rest", hover: "a:down", pressed: "a:down", disabled: "a:off")), slice: 4"#,
        ),
        (
            r#"(slice: None)"#,
            r#"kind: Button(on_click: [], textures: (normal: "a:rest", hover: "a:lit", pressed: "a:down", disabled: "a:off"))"#,
        ),
        (r#"(textures: None)"#, r#"kind: Button(on_click: [])"#),
    ] {
        assert_same(
            &styles,
            &format!(r#"(kind: Button(on_click: []), style: "action", set: {set})"#),
            &format!("({by_hand})"),
        );
    }
    // The words of the button too, and without any style.
    assert_same(
        &styles,
        r##"(kind: Button(on_click: []), set: (text: (color: "$ink")), children: [(kind: Text(text: "a.b"))])"##,
        r#"(kind: Button(on_click: []), children: [(kind: Text(text: "a.b", color: "102321"))])"#,
    );
}

/// An element's own fields come last; its `textures` are then all its own.
#[test]
fn what_an_element_says_itself_comes_over_its_style() {
    assert_same(
        &full(),
        r#"(
            kind: Button(on_click: [], textures: (normal: "page")), style: "action", slice: 2,
            children: [(kind: Text(text: "a.b", color: "ffc3b5"))],
        )"#,
        r#"(
            kind: Button(on_click: [], textures: (normal: "page")), slice: 2,
            children: [(kind: Text(text: "a.b", color: "ffc3b5", size: 18))],
        )"#,
    );
}

/// The nearest button's words, however deep the text is, and the text's own style over them.
#[test]
fn a_text_takes_the_words_of_its_button_then_its_own_style() {
    assert_same(
        &full(),
        r#"(kind: Button(on_click: []), style: "quiet", children: [
            (kind: Panel, children: [(kind: Text(text: "a.b"))]),
            (kind: Text(text: "a.c"), style: "words", set: (text: (size: None))),
        ])"#,
        r#"(
            kind: Button(on_click: [], textures: (normal: "a:rest", pressed: "a:down", disabled: "a:off")), slice: 4,
            children: [
                (kind: Panel, children: [(kind: Text(text: "a.b", color: "faint_text", size: 18))]),
                (kind: Text(text: "a.c", color: "102321")),
            ],
        )"#,
    );
    // Beside a button, a text has none of it.
    let beside = r#"(kind: Button(on_click: [])), (kind: Text(text: "a.b"))"#;
    let styled = r#"(kind: Button(on_click: []), style: "bare"), (kind: Text(text: "a.b"))"#;
    assert_same(&full(), styled, beside);
    // A colour by its name, without any style.
    assert_same(
        &full(),
        r##"(kind: Text(text: "a.b", color: "$ink"))"##,
        r#"(kind: Text(text: "a.b", color: "102321"))"#,
    );
}

#[test]
fn a_look_without_styles_is_left_as_it_is() {
    let old = r#"(
        kind: Button(on_click: [], textures: (normal: "rest", hover: "lit")), slice: 4, image: "page",
        children: [(kind: Text(text: "a.b", color: "text", size: 12)), (kind: Text(text: "a.c"))],
    )"#;
    assert_same(&full(), old, old);
    assert_same(&Styles::default(), old, old);
}

/// `b` depends on `a`, and is read first: the order of the folders does not matter.
#[test]
fn a_pack_uses_and_changes_the_styles_of_one_it_depends_on() {
    let changes = r##"(
        colors: {"ink": "aabbcc", "a:pale": "d0d0d0"},
        styles: {
            "mine": (base: "a:action", text: (color: "$a:pale")),
            "a:action": (textures: (hover: "lit", pressed: None), text: (color: "$ink")),
        },
    )"##;
    let styles = sound(&[("b", "a", changes), ("a", "", FULL)]);
    // A menu of `a`, which knows nothing of `b`: its textures and its own `ink`, and no other change.
    assert_same(
        &styles,
        r#"(kind: Button(on_click: []), style: "action", children: [(kind: Text(text: "a.b"))])"#,
        r#"(
            kind: Button(on_click: [], textures: (normal: "a:rest", hover: "b:lit", disabled: "a:off")),
            slice: 4,
            children: [(kind: Text(text: "a.b", color: "aabbcc", size: 18))],
        )"#,
    );
    // What is based on it follows, after what it changes itself; so does the colour.
    let by_hand = r#"(
        kind: Button(on_click: [], textures: (normal: "a:rest", disabled: "a:off")), slice: 4,
        children: [(kind: Text(text: "a.b", color: "d0d0d0", size: 18))],
    )"#;
    let quiet =
        r#"(kind: Button(on_click: []), style: "quiet", children: [(kind: Text(text: "a.b"))])"#;
    assert_same(&styles, quiet, by_hand);
    let (mine, problems) = dressed(
        &styles,
        ("b", "a"),
        r#"(kind: Button(on_click: []), style: "mine", children: [(kind: Text(text: "a.b"))])"#,
    );
    assert_eq!(problems, "");
    let by_hand = by_hand.replace(r#""a:rest","#, r#""a:rest", hover: "b:lit","#);
    assert_eq!(mine, look(&by_hand));
}

/// What one pack turns off in another's style stays off, whatever the style is based on.
#[test]
fn a_change_does_not_bring_back_what_the_style_turned_off() {
    let changes = r#"(styles: {"a:bare": (textures: (normal: "rest"))})"#;
    assert_same(
        &sound(&[("a", "", FULL), ("b", "a", changes)]),
        r#"(kind: Button(on_click: []), style: "bare")"#,
        r#"(kind: Button(on_click: [], textures: (normal: "b:rest")), slice: 4)"#,
    );
}

/// A change that cannot be is left out alone: the style stays as its pack wrote it.
#[test]
fn a_wrong_change_leaves_the_style_as_it_was() {
    let action = r#"(kind: Button(on_click: []), style: "action")"#;
    let by_hand = dressed(&full(), ("a", ""), action).0;
    for (depends, src, expected) in [
        (
            "a",
            r#"(styles: {"a:action": (base: "mine"), "mine": ()})"#,
            "only the pack of a style says its `base`",
        ),
        (
            "a",
            r#"(styles: {"a:action": (image: "lost")})"#,
            "unknown texture `lost`",
        ),
        (
            "a",
            r#"(styles: {"a:lost": ()})"#,
            "no style `a:lost` to change",
        ),
        (
            "a",
            r#"(colors: {"a:lost": "text"})"#,
            "no color `a:lost` to change",
        ),
        (
            "",
            r#"(styles: {"a:action": (slice: 1)})"#,
            "is of a pack this one does not depend on",
        ),
        (
            "",
            r#"(styles: {"mine": (base: "a:action")})"#,
            "is of a pack this one does not depend on",
        ),
        ("a", "(styles: {", "b:"),
    ] {
        let (styles, errors) = read(&[("a", "", FULL), ("b", depends, src)]);
        assert_eq!(errors.len(), 1, "{src}: {errors:?}");
        assert!(errors[0].starts_with("b:"), "{errors:?}");
        assert!(errors[0].contains(expected), "{errors:?}");
        assert_eq!(
            dressed(&styles, ("a", ""), action),
            (by_hand.clone(), String::new())
        );
    }
}

#[test]
fn a_base_that_comes_back_to_itself_is_told_once_with_its_path() {
    for (styles, path) in [
        (r#""x": (base: "x")"#, "a:x > a:x"),
        (r#""x": (base: "y"), "y": (base: "x")"#, "a:x > a:y > a:x"),
        (
            r#""z": (base: "x"), "x": (base: "y"), "y": (base: "z"), "beside": (base: "y")"#,
            "a:x > a:y > a:z > a:x",
        ),
    ] {
        let (styles, errors) =
            read(&[("a", "", &format!("(styles: {{{styles}, \"whole\": ()}})"))]);
        assert_eq!(errors.len(), 1, "{errors:?}");
        let expected = format!("a: style `a:x`: its `base` comes back to itself: {path}");
        assert_eq!(errors[0], expected);
        assert_eq!(
            problems(&styles, r#"(kind: Button(on_click: []), style: "whole")"#),
            ""
        );
        let problem = problems(&styles, r#"(kind: Button(on_click: []), style: "x")"#);
        assert!(problem.contains("`x` is left out"), "{problem}");
    }
}

#[test]
fn styles_go_so_deep_and_no_deeper() {
    let chain = |depth: usize| {
        let styles: Vec<String> = (1..depth)
            .map(|at| format!(r#""s{at}": (base: "s{}")"#, at - 1))
            .collect();
        refused(&format!(r#"(styles: {{"s0": (), {}}})"#, styles.join(", ")))
    };
    assert_eq!(chain(MAX_STYLE_DEPTH), "");
    let error = chain(MAX_STYLE_DEPTH + 1);
    assert!(error.contains("more than 8 styles"), "{error}");
    assert!(error.contains("a:s8 > a:s7 > "), "{error}");
}

#[test]
fn a_file_says_only_what_a_style_can_be() {
    for (src, expected) in [
        (
            r#"(styles: {"x": (base: "lost")})"#,
            "unknown style `a:lost`",
        ),
        (r#"(styles: {"x": (width: 3)})"#, "width"),
        (r#"(styles: {"x": (textures: (focus: "lit"))})"#, "focus"),
        (r#"(styles: {"x": (text: (font: "lit"))})"#, "font"),
        (r#"(sizes: {})"#, "sizes"),
        (
            r#"(styles: {"x": (), "x": (slice: 2)})"#,
            "`x` is written twice",
        ),
        (
            r#"(styles: {"x": (), "a:x": ()})"#,
            "`a:x` is written twice",
        ),
        (r#"(styles: {"X": ()})"#, "style `X`: expected"),
        (r#"(styles: {"a:b:c": ()})"#, "style `a:b:c`: expected"),
        (r#"(styles: {"x": (slice: 0)})"#, "expected at least 1"),
        (r#"(styles: {"x": (text: (size: 65))})"#, "expected 1 to 64"),
        (r#"(styles: {"x": (text: (color: "red"))})"#, "color `red`"),
        (
            r##"(styles: {"x": (text: (color: "$red"))})"##,
            "unknown color `$red`",
        ),
        (
            r#"(styles: {"x": (textures: (hover: "lost"))})"#,
            "unknown texture `lost`",
        ),
        (
            r#"(styles: {"x": (image: "b:lit")})"#,
            "of a pack this one does not depend on",
        ),
        (r#"(colors: {"red": "crimson"})"#, "color `red`: `crimson`"),
        (
            r#"(colors: {"red": "f00f00", "red": "text"})"#,
            "written twice",
        ),
    ] {
        let error = refused(src);
        assert!(error.starts_with("a:"), "{src}: {error}");
        assert!(error.contains(expected), "{src}: {error}");
    }
    let many: Vec<String> = (0..=MAX_STYLE_ENTRIES)
        .map(|at| format!(r#""s{at}": ()"#))
        .collect();
    let error = refused(&format!("(styles: {{{}}})", many.join(", ")));
    assert!(error.contains("257 styles, at most 256"), "{error}");
}

#[test]
fn an_element_takes_only_what_it_can_be_drawn_with() {
    let styles = sound(&[(
        "a",
        "",
        r#"(styles: {"half": (textures: (hover: "lit")), "action": (textures: (normal: "rest"))})"#,
    )]);
    for (element, expected) in [
        (
            r#"(kind: Button(on_click: []), style: "lost")"#,
            "unknown style `lost`",
        ),
        (
            r#"(kind: Button(on_click: []), style: "b:x")"#,
            "does not depend on",
        ),
        (
            r#"(kind: Button(on_click: []), style: "half")"#,
            "need a `normal`",
        ),
        (
            r#"(kind: Button(on_click: []), style: "action", set: (textures: (normal: None, hover: "lit")))"#,
            "need a `normal`",
        ),
        (
            r#"(kind: Text(text: "a.b"), style: "action")"#,
            "`textures` are of a Button",
        ),
        (r#"(kind: Panel, style: "action")"#, "of a Button or a Text"),
        (r#"(kind: Panel, set: (slice: 1))"#, "of a Button or a Text"),
        (
            r#"(kind: Button(on_click: []), set: (base: "action"))"#,
            "a `set` has no `base`",
        ),
        (
            r#"(kind: Button(on_click: []), set: (textures: (normal: "lost")))"#,
            "unknown texture `lost`",
        ),
        (
            r##"(kind: Text(text: "a.b", color: "$lost"))"##,
            "unknown color `$lost`",
        ),
    ] {
        let problem = problems(&styles, element);
        assert_eq!(problem.lines().count(), 1, "{element}: {problem}");
        assert!(problem.contains(expected), "{element}: {problem}");
    }
}

/// The whole way a menu is read: what styles bring is accepted, textures of packs its own does not know
/// included, and what is wrong refuses the menu.
#[test]
fn a_menu_is_read_with_its_styles() {
    let changes = r#"(styles: {"a:action": (textures: (normal: "lit"))})"#;
    let styles = sound(&[("a", "", FULL), ("b", "a", changes)]);
    let [title, ..] = &MENUS;
    let quit = r#"kind: Button(on_click: [Do("quit")])"#;
    assert!(title.built_in.contains(quit));
    let read = |element: &str| {
        let src = title.built_in.replace(quit, element);
        let (manifest, textures) = (manifest("a", ""), textures());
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
    };
    read(&format!(r#"{quit}, style: "action""#)).expect("a style");
    // By hand, a texture of `b` is still none of this pack's.
    for element in [
        format!(r#"{quit}, image: "b:rest""#),
        format!(r#"{quit}, style: "lost""#),
    ] {
        read(&element).expect_err("refused");
    }
}
