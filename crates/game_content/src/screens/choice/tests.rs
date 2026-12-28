//! What a look may put in a choice, read as the creation form's and the world list's.

use std::collections::BTreeSet;

use super::super::{Components, MENUS, ScreenLook, Styles, check_menu};
use crate::pack::parse_manifest;

const OPENER: &str =
    r#"(kind: Button(on_click: [Do("open")]), children: [(kind: Text(value: "choice"))])"#;
const CHOOSER: &str =
    r#"(kind: Button(on_click: [Do("choose")]), children: [(kind: Text(value: "choice"))])"#;

/// The world list with `choice` in the place of its cycler.
fn solo(choice: &str) -> Result<ScreenLook, String> {
    let menu = MENUS.iter().find(|menu| menu.name == "solo").unwrap();
    let cycler = r#"kind: Cycler(of: "sort")"#;
    assert_eq!(menu.built_in.matches(cycler).count(), 1);
    let src = menu.built_in.replacen(cycler, choice, 1);
    let manifest = r#"(id: "a", version: "0.1.0", api_version: 1, depends: [])"#;
    check_menu(
        menu,
        "solo.ron",
        &src,
        &parse_manifest(manifest).unwrap(),
        &BTreeSet::from(["a:page".to_owned()]),
        &Components::default(),
        &Styles::default(),
    )
    .map_err(|error| error.to_string())
}

fn dropdown(inside: &str) -> String {
    format!(r#"kind: Dropdown(of: "sort"), children: [{inside}]"#)
}

#[test]
fn the_same_choice_is_drawn_three_ways() {
    solo(r#"kind: Cycler(of: "sort")"#).expect("as before");
    solo(r#"kind: Dropdown(of: "sort")"#).expect("as the engine draws it");
    solo(r#"kind: Radio(of: "sort")"#).expect("as the engine draws it");
    let popup = format!(
        r#"(kind: Popup, image: "page", slice: 4, layout: (width: Px(300), height: Px(200)), children: [{CHOOSER}])"#
    );
    solo(&dropdown(&format!("{OPENER}, {popup}"))).expect("a dropdown of the pack");
    let two = CHOOSER.replacen("(kind", r#"(visible_if: "chosen", kind"#, 1)
        + ", "
        + &CHOOSER.replacen("(kind", r#"(visible_if: "other", kind"#, 1);
    solo(&format!(r#"kind: Radio(of: "sort"), children: [{two}]"#)).expect("a radio of the pack");
}

#[test]
fn a_choice_that_could_not_be_made_is_refused() {
    let popup = format!("(kind: Popup, children: [{CHOOSER}])");
    let never = CHOOSER.replacen("(kind", r#"(visible_if: "chosen", kind"#, 1);
    let wrong = [
        (dropdown(OPENER), "has one Popup"),
        (dropdown(&popup), "does `open`"),
        (
            dropdown(&format!("{OPENER}, {popup}, {popup}")),
            "has one Popup",
        ),
        (
            dropdown(&format!("{OPENER}, (kind: Popup)")),
            "does `choose`",
        ),
        (
            dropdown(&format!("{OPENER}, (kind: Popup, children: [{never}])")),
            "does `choose`",
        ),
        (
            dropdown(&format!("{OPENER}, {CHOOSER}, {popup}")),
            "go in the Popup",
        ),
        (
            dropdown(&format!(
                "{OPENER}, (kind: Popup, children: [{CHOOSER}, {OPENER}])"
            )),
            "not in it",
        ),
        (
            dropdown(&format!("{OPENER}, (kind: Panel, children: [{popup}])")),
            "a Popup goes in a Dropdown",
        ),
        (
            format!(r#"kind: Radio(of: "sort"), children: [{OPENER}, {CHOOSER}]"#),
            "opens nothing",
        ),
        (
            dropdown(&format!(
                r#"{OPENER}, (kind: Popup, children: [{CHOOSER}, (kind: TextField(of: "search"))])"#
            )),
            "nor other widget",
        ),
        // What the menu has is not what a choice has.
        (
            dropdown(&format!(
                r#"{OPENER}, {popup}, (kind: Text(value: "found"))"#
            )),
            "unknown menu value `found`",
        ),
        (
            r#"kind: Dropdown(of: "order")"#.to_owned(),
            "unknown cycler `order`",
        ),
        (r#"kind: Popup"#.to_owned(), "a Popup goes in a Dropdown"),
    ];
    for (choice, expected) in wrong {
        let error = solo(&choice).expect_err(expected);
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

/// The world list with `actions` in the place of the button that plays, and that button after them.
fn row(actions: &str) -> Result<ScreenLook, String> {
    let menu = MENUS.iter().find(|menu| menu.name == "solo").unwrap();
    let play = r#"kind: Button(on_click: [Do("play")]),"#;
    assert_eq!(menu.built_in.matches(play).count(), 1);
    let both = format!("{actions}), ({play}");
    let src = menu.built_in.replacen(play, &both, 1);
    let manifest = r#"(id: "a", version: "0.1.0", api_version: 1, depends: [])"#;
    check_menu(
        menu,
        "solo.ron",
        &src,
        &parse_manifest(manifest).unwrap(),
        &BTreeSet::new(),
        &Components::default(),
        &Styles::default(),
    )
    .map_err(|error| error.to_string())
}

#[test]
fn what_opens_the_actions_of_a_world_is_checked() {
    const OPEN: &str = r#"(kind: Button(on_click: [Do("open")]))"#;
    const COPY: &str = r#"(kind: Button(on_click: [Do("copy")]))"#;
    let actions = |inside: &str| format!("kind: Actions, children: [{inside}]");
    let popup = format!("(kind: Popup, children: [{COPY}])");
    row(&format!("{},", actions(&format!("{OPEN}, {popup}")))).expect("both");
    let wrong = [
        (OPEN.to_owned(), "Actions has one Popup"),
        (popup.clone(), "a Button that does `open`"),
        (format!("{OPEN}, {popup}, {popup}"), "Actions has one Popup"),
        (
            format!("{OPEN}, (kind: Popup, children: [(kind: Text(value: \"name\"))])"),
            "the Popup of Actions has a Button",
        ),
        (
            format!("{OPEN}, (kind: Popup, children: [{COPY}, {OPEN}])"),
            "not in it",
        ),
        (
            format!("{OPEN}, (visible_if: \"ready\", kind: Popup, children: [{COPY}])"),
            "takes no `visible_if`",
        ),
        (
            format!("{OPEN}, (kind: Popup, children: [{COPY}, (kind: Actions)])"),
            "nor other widget",
        ),
        (
            format!("{OPEN}, (kind: Popup, children: [(kind: Button(on_click: [Do(\"melt\")]))])"),
            "unknown menu action `melt`",
        ),
    ];
    for (inside, expected) in wrong {
        let error = row(&format!("{},", actions(&inside))).expect_err(expected);
        assert!(error.contains(expected), "{expected}: {error}");
    }
    // Alone in the menu, there is no world to act on; and nothing opens without them.
    let error = solo(&actions(&format!("{OPEN}, {popup}"))).expect_err("no world");
    assert!(error.contains("item of the list `worlds`"), "{error}");
    let error = row(r#"kind: Button(on_click: [Do("open")]),"#).expect_err("opens nothing");
    assert!(error.contains("unknown menu action `open`"), "{error}");
}

/// The look that draws the others cannot leave it to itself.
#[test]
fn the_look_of_the_choices_says_both() {
    let menu = MENUS
        .iter()
        .find(|menu| menu.name == super::CHOICES)
        .unwrap();
    let check = |src: &str| {
        let manifest = r#"(id: "a", version: "0.1.0", api_version: 1, depends: [])"#;
        check_menu(
            menu,
            "choices.ron",
            src,
            &parse_manifest(manifest).unwrap(),
            &BTreeSet::new(),
            &Components::default(),
            &Styles::default(),
        )
        .map_err(|error| error.to_string())
    };
    check(menu.built_in).expect("the engine's");
    let bare = r#"(root: (kind: Panel, children: [(kind: Dropdown(of: "dropdown")), (kind: Radio(of: "radio"))]))"#;
    assert!(check(bare).unwrap_err().contains("says how it is drawn"));
    let one = r#"(root: (kind: Panel, children: [(kind: Dropdown(of: "dropdown"))]))"#;
    assert!(check(one).unwrap_err().contains("cycler:radio"));
}
