use std::collections::BTreeSet;

use super::*;
use crate::pack::{PackManifest, parse_manifest};
use crate::screens::{
    ComponentSource, Components, MENUS, StylePack, Styles, check_hud, check_menu, menu_texture_ids,
};

fn manifest(id: &str, depends: &str) -> PackManifest {
    let depends = if depends.is_empty() {
        String::new()
    } else {
        format!(r#"(id: "{depends}", version: "0.1.0")"#)
    };
    let src = format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#);
    parse_manifest(&src).unwrap()
}

/// The title of the pack `a`, `quit` in the place of the engine's button.
fn title(quit: &str) -> ScreenLook {
    let (a, b) = (manifest("a", ""), manifest("b", "a"));
    let textures: BTreeSet<String> = menu_texture_ids("a", &["rest.png", "lit.png"])
        .into_iter()
        .collect();
    let own = r##"(styles: {
        "plain": (textures: (normal: "rest", hover: "rest"), text: (color: "102321", size: 20)),
        "action": (base: "plain", textures: (hover: "lit"), motion: (hover: 100)),
        "bare": (base: "action", textures: None),
    })"##;
    let changed = r##"(styles: {"a:action": (text: (size: 24))})"##;
    let files = [
        StylePack {
            file: "a/styles.ron",
            manifest: &a,
            src: own,
        },
        StylePack {
            file: "b/styles.ron",
            manifest: &b,
            src: changed,
        },
    ];
    let (styles, errors) = Styles::read(&files, &textures);
    assert!(errors.is_empty(), "{errors:?}");
    let component = r#"(
        actions: ["does"],
        root: (kind: Button(on_click: [Do("$does")]), style: "action", name: "way_out"),
    )"#;
    let sources = [ComponentSource {
        file: "a/components/leave.ron",
        name: "leave.ron",
        manifest: &a,
        src: component,
    }];
    let (components, errors) = Components::read(&sources, &textures, &styles);
    assert!(errors.is_empty(), "{errors:?}");
    let [spec, ..] = &MENUS;
    let src = format!("(root: (kind: Panel, children: [(kind: Panel, children: [{quit}])]))");
    let read = check_menu(
        spec,
        "a/title.ron",
        &src,
        &a,
        &textures,
        &components,
        &styles,
    );
    read.unwrap_or_else(|error| panic!("{error}"))
}

/// Where the way out, and what is in it, come from.
fn origins(quit: &str) -> Vec<Arc<ElementOrigin>> {
    fn walk(element: &Element, found: &mut Vec<Arc<ElementOrigin>>) {
        found.extend(element.from.get().cloned());
        for child in &element.children {
            walk(child, found);
        }
    }
    let mut found = Vec::new();
    walk(&title(quit).root, &mut found);
    // After the two panels.
    found.split_off(2)
}

fn said<'a>(origin: &'a ElementOrigin, property: &str) -> (&'a str, &'a str) {
    let drawn = origin.drawn.iter().find(|said| said.property == property);
    drawn.map_or(("", "nobody"), |said| {
        (said.value.as_str(), said.by.as_str())
    })
}

/// Each property is of the last who said it: the base, the style, another pack, the element.
#[test]
fn each_property_says_who_said_it_last() {
    let found = origins(
        r##"(kind: Button(on_click: [Do("quit")]), style: "action", set: (motion: (hover: 50)), children: [
            (kind: Text(text: "a.quit", color: "ffffff")),
            (kind: Text(text: "a.more")),
        ])"##,
    );
    let [button, first, second] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(button.style.as_deref(), Some("a:action"));
    assert_eq!(button.path, "Panel > Panel > Button");
    assert_eq!(&*button.file, "a/title.ron");
    assert_eq!(button.component, None);
    let expected = [
        ("textures.normal", ("\"a:rest\"", "style a:plain")),
        ("textures.hover", ("\"a:lit\"", "style a:action")),
        ("motion.hover", ("50", "its `set`")),
        (
            "text.size",
            ("24", "style a:action, changed by b/styles.ron"),
        ),
    ];
    for (property, who) in expected {
        assert_eq!(said(button, property), who, "{property}");
    }
    // The words in a button are drawn as it says, but for what they say themselves.
    assert_eq!(said(first, "text.color"), ("\"ffffff\"", "the element"));
    assert_eq!(said(first, "text.size"), said(button, "text.size"));
    assert_eq!(said(second, "text.color"), ("\"102321\"", "style a:plain"));
}

/// What is turned off leaves nothing of its parts, and what nobody says is the theme's.
#[test]
fn what_is_turned_off_or_never_said_is_told() {
    let bare = origins(r#"(kind: Button(on_click: [Do("quit")]), style: "bare")"#);
    assert_eq!(said(&bare[0], "textures"), ("None", "style a:bare"));
    assert_eq!(said(&bare[0], "textures.hover"), ("", "nobody"));
    let alone = origins(
        r#"(kind: Button(on_click: [Do("quit")]), children: [(kind: Text(text: "a.quit"))])"#,
    );
    assert_eq!(said(&alone[0], "textures"), ("", "the theme"));
    assert_eq!(said(&alone[1], "text.color"), ("", "the theme"));
    assert_eq!(alone[1].style, None);
}

#[test]
fn an_element_of_a_component_says_which() {
    let found = origins(r#"(kind: Component(of: "leave", actions: {"does": "quit"}))"#);
    let [button] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!(button.component.as_deref(), Some("a:leave"));
    assert_eq!(button.kind, "Button");
    assert_eq!(button.path, "Panel > Panel > Button 1/way_out");
}

#[test]
fn a_display_says_its_file_and_what_it_follows() {
    let src = r#"(root: (kind: Panel, children: [(kind: Text(value: "life max"), visible_if: "life < max")]))"#;
    let hud = check_hud("a/hud/x.ron", src, &manifest("a", ""), &BTreeSet::new());
    let hud = hud.unwrap_or_else(|error| panic!("{error}"));
    let origin = hud.look.root.children[0].from.get().unwrap();
    assert_eq!(&*origin.file, "a/hud/x.ron");
    assert_eq!(origin.follows.as_deref(), Some("life max"));
    assert_eq!(origin.visible_if.as_deref(), Some("life < max"));
}

/// Two looks that say the same are the same, whoever wrote them.
#[test]
fn where_it_comes_from_changes_nothing_of_a_look() {
    let by_hand = title(r#"(kind: Button(on_click: [Do("quit")]), name: "x")"#);
    let mut elsewhere = by_hand.clone();
    mark(&mut elsewhere, "other.ron", &Origins::default(), Vec::new());
    assert_eq!(by_hand, elsewhere);
}
