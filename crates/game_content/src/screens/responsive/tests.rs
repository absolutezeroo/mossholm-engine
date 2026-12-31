//! Which rules hold in a room, what they give, and the looks refused.

use super::super::load::parse;
use super::*;

fn element(src: &str) -> Element {
    parse("menu.ron", src).unwrap_or_else(|error| panic!("{error}: {src}"))
}

fn layout(src: &str) -> Layout {
    element(&format!("(kind: Panel, layout: {src})")).layout
}

/// What is wrong with a menu's root of this source.
fn problems(src: &str) -> Vec<String> {
    let mut found = Vec::new();
    check(&element(src), true, &mut |_, message| found.push(message));
    found
}

/// A root holding `parent`, a Panel's layout and what else is said of it, and in it `child`.
fn nested(parent: &str, child: &str) -> Vec<String> {
    problems(&format!(
        "(kind: Panel, layout: (direction: Column), children: [
            (kind: Panel, {parent}, children: [{child}]),
        ])"
    ))
}

#[test]
fn a_minimum_is_reached_and_a_maximum_is_not() {
    let layout = layout(
        "(gap: 1, responsive: [
            (when: (max_width: 900), gap: 2),
            (when: (min_width: 900, max_width: 1200), gap: 3),
            (when: (min_width: 1200), gap: 4),
        ])",
    );
    for (width, gap) in [
        (0.0, 2),
        (899.0, 2),
        (899.99, 2),
        (900.0, 3),
        (1199.99, 3),
        (1200.0, 4),
        (9000.0, 4),
    ] {
        assert_eq!(layout.in_room(width, 500.0).0.gap, gap, "{width}");
    }
}

#[test]
fn bounds_of_width_and_of_height_hold_together() {
    let layout = layout(
        "(responsive: [(when: (min_width: 600, max_width: 900, min_height: 300, max_height: 500), \
         hidden: true)])",
    );
    for (width, height, hidden) in [
        (700.0, 400.0, true),
        (600.0, 300.0, true),
        (599.0, 400.0, false),
        (900.0, 400.0, false),
        (700.0, 299.0, false),
        (700.0, 500.0, false),
    ] {
        assert_eq!(
            layout.in_room(width, height).1,
            hidden,
            "{width} x {height}"
        );
    }
}

/// Property by property, the last rule that holds; what none says stays the layout's.
#[test]
fn the_last_rule_that_holds_wins_for_each_property() {
    let layout = layout(
        "(direction: Row, gap: 1, padding: 9, width: Px(10), responsive: [
            (when: (max_width: 900), direction: Column, gap: 2, hidden: true),
            (when: (max_height: 400), gap: 3, grow: true, hidden: false),
            (when: (max_width: 300), gap: 4, width: Percent(100)),
        ])",
    );
    let (both, hidden) = layout.in_room(800.0, 300.0);
    assert_eq!((both.direction, both.gap), (Some(Flow::Column), 3));
    assert_eq!((both.padding, both.width), (9, Some(Length::Px(10))));
    assert!(both.grow && !hidden);
    let (all, _) = layout.in_room(200.0, 300.0);
    assert_eq!((all.gap, all.width), (4, Some(Length::Percent(100))));
    let (first, hidden) = layout.in_room(800.0, 600.0);
    assert_eq!((first.gap, first.grow, hidden), (2, false, true));
    let (none, hidden) = layout.in_room(1000.0, 600.0);
    assert_eq!(
        (none.gap, none.direction, hidden),
        (1, Some(Flow::Row), false)
    );
}

#[test]
fn a_rule_that_can_do_nothing_is_refused() {
    for (rule, said) in [
        ("(gap: 2)", "one bound at least"),
        ("(when: (max_width: 900))", "changes nothing"),
        (
            "(when: (min_width: 9, max_width: 9), gap: 2)",
            "no room is within",
        ),
        ("(when: (max_height: 0), gap: 2)", "no room is within"),
        (
            "(when: (max_width: 9), width: Percent(101))",
            "100 percent at most",
        ),
        ("(when: (max_width: 9), height: Px(0))", "a length above 0"),
    ] {
        let child = format!("(kind: Panel, layout: (responsive: [{rule}]))");
        let found = nested("layout: (width: Px(9), height: Px(9))", &child);
        assert_eq!(found.len(), 1, "{rule}: {found:?}");
        assert!(found[0].contains(said), "{rule}: {found:?}");
    }
    let many = "(when: (max_width: 9), gap: 2),".repeat(MAX_RESPONSIVE_RULES + 1);
    let child = format!("(kind: Panel, layout: (responsive: [{many}]))");
    assert!(nested("layout: (width: Px(9))", &child)[0].contains("at most 16"));
}

/// A parent as large as what it holds is never measured: the rule would change what chose it.
#[test]
fn only_a_parent_of_a_size_of_its_own_is_measured() {
    let wide = "(kind: Panel, layout: (responsive: [(when: (max_width: 900), gap: 2)]))";
    let high = "(kind: Panel, layout: (responsive: [(when: (max_height: 900), gap: 2)]))";
    for (parent, by_width, by_height) in [
        ("layout: ()", false, false),
        ("layout: (max_width: Px(900))", false, false),
        ("layout: (width: Px(900))", true, false),
        (
            "layout: (width: Percent(90), height: Percent(90))",
            true,
            true,
        ),
        // What is left of the root's column, alone to take it.
        ("layout: (width: Percent(90), grow: true)", true, true),
        ("layout: (grow: true)", false, true),
        // Not in every room.
        (
            "layout: (grow: true, responsive: [(when: (max_width: 9), grow: false)])",
            false,
            false,
        ),
    ] {
        assert_eq!(nested(parent, wide).is_empty(), by_width, "{parent}: width");
        assert_eq!(
            nested(parent, high).is_empty(),
            by_height,
            "{parent}: height"
        );
    }
}

#[test]
fn a_room_shared_with_a_sibling_by_what_each_holds_is_not_measured() {
    let with = |sibling: &str| {
        problems(&format!(
            "(kind: Panel, layout: (direction: Column), children: [
                {sibling}
                (kind: Panel, layout: (grow: true), children: [
                    (kind: Panel, layout: (responsive: [(when: (max_height: 9), gap: 2)])),
                ]),
            ])"
        ))
    };
    assert!(with("(kind: Panel),").is_empty());
    assert!(with("(kind: Panel, layout: (grow: true, at: (x: 0, y: 0))),").is_empty());
    for sibling in ["layout: (grow: true)", "layout: (clip: true)"] {
        assert_eq!(
            with(&format!("(kind: Panel, {sibling}),")).len(),
            1,
            "{sibling}"
        );
    }
}

/// The width of a parent that turns from a row into a column under a rule: growing says nothing of it
/// once it is a column.
#[test]
fn a_parent_that_turns_settles_only_what_is_said_both_ways() {
    let list = |own: &str| {
        problems(&format!(
            "(kind: Panel, layout: (direction: Column), children: [
                (kind: Panel, layout: (width: Percent(100), responsive: [
                    (when: (max_width: 900), direction: Column),
                ]), children: [
                    (kind: Panel, layout: ({own}), children: [
                        (kind: Panel, layout: (responsive: [(when: (max_width: 600), gap: 2)])),
                    ]),
                ]),
            ])"
        ))
    };
    assert_eq!(list("grow: true").len(), 1);
    assert!(list("grow: true, width: Percent(100)").is_empty());
}

/// The rows of a scrolled column are as wide as it; its height is theirs.
#[test]
fn the_rows_of_a_scrolled_column_are_measured_by_width_alone() {
    let rows = |rule: &str| {
        nested(
            "layout: (width: Percent(100), height: Percent(100), direction: Column)",
            &format!(
                "(kind: Scroll, layout: (grow: true), children: [
                    (kind: List(of: \"worlds\"), children: [
                        (kind: Panel, layout: (responsive: [(when: ({rule}: 600), gap: 2)])),
                    ]),
                ])"
            ),
        )
    };
    assert!(rows("max_width").is_empty());
    assert_eq!(rows("max_height").len(), 1);
}

#[test]
fn only_a_decoration_is_hidden() {
    let hides =
        "layout: (width: Px(9), height: Px(9), responsive: [(when: (max_width: 9), hidden: true)])";
    for (child, allowed) in [
        (r#"kind: Image(texture: "a")"#, true),
        (r#"kind: Text(text: "a.b")"#, true),
        (
            r#"kind: Panel, children: [(kind: Image(texture: "a"))]"#,
            true,
        ),
        (r#"kind: Text(value: "error")"#, false),
        (r#"kind: Text(text: "a.b"), visible_if: "loading""#, false),
        (r#"kind: List(of: "worlds")"#, false),
        (
            r#"kind: Panel, children: [(kind: Panel, children: [(kind: Button(on_click: [Do("play")]))])]"#,
            false,
        ),
        (
            r#"kind: Panel, children: [(kind: TextField(of: "seed"))]"#,
            false,
        ),
    ] {
        let found = nested("layout: (width: Px(9))", &format!("({child}, {hides})"));
        assert_eq!(found.is_empty(), allowed, "{child}: {found:?}");
    }
}

#[test]
fn the_root_a_button_and_a_look_over_the_game_have_no_rules() {
    let rule = "layout: (responsive: [(when: (max_width: 9), gap: 2)])";
    assert_eq!(problems(&format!("(kind: Panel, {rule})")).len(), 1);
    let button = format!("(kind: Button(on_click: []), {rule})");
    assert_eq!(nested("layout: (width: Px(9))", &button).len(), 1);
    let screen = element(&format!("(kind: Panel, children: [(kind: Panel, {rule})])"));
    let mut found = Vec::new();
    check(&screen, false, &mut |_, message| found.push(message));
    assert_eq!(found, ["what is over the game has no `responsive` rules"]);
}

/// What is wrong with a mod's screen of this source: of which element, and what.
fn problems_of_a_screen(src: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    check_screen(&element(src), &mut |index, message| {
        found.push((index, message));
    });
    found
}

/// It measures the window: a rule goes on the root, and in a parent as large as what it holds.
#[test]
fn a_mods_screen_has_rules_on_the_window() {
    let rule = "responsive: [(when: (max_width: 400), gap: 2)]";
    let screen = format!(
        "(kind: Panel, layout: ({rule}), children: [(kind: Panel, layout: ({rule})), (kind: Panel)])"
    );
    assert!(problems_of_a_screen(&screen).is_empty());
    let button = format!("(kind: Button(on_click: []), layout: ({rule}))");
    let button = format!("(kind: Panel, children: [(kind: Panel), {button}])");
    let found = problems_of_a_screen(&button);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, 2);
}

#[test]
fn an_element_gives_way_to_another_of_its_screen() {
    let gives = |to: &str| {
        format!("layout: (responsive: [(when: (max_width: 400), gives_way_to: \"{to}\")])")
    };
    let screen = |a: &str, b: &str, inside: &str| {
        problems_of_a_screen(&format!(
            r#"(kind: Panel, children: [
                (name: "a", kind: Panel, {a}),
                (name: "b", kind: Panel, {b}, children: [(name: "c", kind: Panel, {inside})]),
            ])"#
        ))
    };
    let nothing = "visible: true";
    assert!(screen(&gives("b"), nothing, nothing).is_empty());
    // One after the other: the last is shown.
    assert!(screen(&gives("b"), nothing, &gives("a")).is_empty());
    for (a, b, inside, wrong) in [
        (gives("gone"), nothing.to_owned(), nothing.to_owned(), 1),
        (gives("a"), nothing.to_owned(), nothing.to_owned(), 1),
        (nothing.to_owned(), gives("c"), nothing.to_owned(), 1),
        (gives("b"), gives("a"), nothing.to_owned(), 2),
        (gives("b"), gives("c"), gives("a"), 3),
    ] {
        let found = screen(&a, &b, &inside);
        assert_eq!(found.len(), wrong, "{found:?}");
        assert!(
            found
                .iter()
                .all(|(_, error)| error.starts_with("gives_way_to: "))
        );
    }
    // A menu's conditions say it.
    let menu = nested(
        "layout: (width: Px(9))",
        &format!("(kind: Panel, {})", gives("b")),
    );
    assert_eq!(menu, ["only in a mod's screen an element `gives_way_to`"]);
}

#[test]
fn the_last_rule_that_holds_says_what_an_element_gives_way_to() {
    let layout = layout(
        r#"(responsive: [
            (when: (max_width: 400), gives_way_to: "a"),
            (when: (max_width: 300), gives_way_to: "b"),
            (when: (max_width: 200), gap: 1),
        ])"#,
    );
    for (width, expected) in [
        (400.0, None),
        (399.0, Some("a")),
        (299.0, Some("b")),
        (100.0, Some("b")),
    ] {
        assert_eq!(layout.gives_way_to(width, 240.0), expected, "{width}");
    }
}

/// The engine puts a template's rows in the scrolled column it is in; elsewhere nobody knows where.
#[test]
fn the_rows_of_a_template_are_measured_in_a_scrolled_column() {
    let template = "(kind: Template(of: \"setting\"), children: [
        (kind: Panel, layout: (responsive: [(when: (max_width: 600), gap: 2)])),
    ])";
    let whole = "layout: (width: Percent(100), height: Percent(100), direction: Column)";
    let scrolled = format!("(kind: Scroll, layout: (grow: true), children: [{template}])");
    assert!(nested(whole, &scrolled).is_empty());
    assert_eq!(nested(whole, template).len(), 1);
}

#[test]
fn a_least_room_is_a_menus_and_within_what_the_interface_keeps() {
    let found = |width, height, menu| {
        let mut found = Vec::new();
        check_least(RoomSize { width, height }, menu, &mut |message| {
            found.push(message);
        });
        found.len()
    };
    for (width, height, wrong) in [
        (800, 450, 0),
        (1280, 720, 0),
        (799, 450, 1),
        (800, 449, 1),
        (1281, 720, 1),
        (1280, 721, 1),
    ] {
        assert_eq!(found(width, height, true), wrong, "{width} x {height}");
    }
    assert_eq!(found(800, 450, false), 1);
}
