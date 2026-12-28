//! A menu with components is the menu written out by hand: the two looks are equal, but for the names that
//! became whole. Then what is refused, by whom and in which words, and what stays then.

use super::super::load::parse;
use super::super::style::{Author, StylePack, Styles};
use super::super::{MAX_SCREEN_ELEMENTS, MENUS, ScreenLook, check_menu};
use super::*;
use crate::pack::{PackManifest, parse_manifest};

/// A file of components: its pack, the one that pack depends on, its path in the folder, its text.
type File<'a> = (&'a str, &'a str, &'a str, &'a str);

const STYLES: &str = r##"(
    colors: {"ink": "102321"},
    styles: {
        "loud": (text: (color: "$ink")),
        "calm": (text: (color: "faint_text")),
        "sheet": (textures: (normal: "rest", hover: "lit"), slice: 4),
    },
)"##;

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
        .flat_map(|pack| ["rest", "lit", "page", "icon"].map(|name| format!("{pack}:{name}")))
        .collect()
}

/// The same styles in each of the packs `a`, `b` and `c`.
fn styles() -> Styles {
    let manifests = ["a", "b", "c"].map(|id| manifest(id, ""));
    let packs = manifests.each_ref().map(|manifest| StylePack {
        file: "styles.ron",
        manifest,
        src: STYLES,
    });
    let (styles, errors) = Styles::read(&packs, &textures());
    assert!(errors.is_empty(), "{errors:?}");
    styles
}

/// The components of `files` and what was left out of them.
fn read(files: &[File<'_>]) -> (Components, String) {
    let manifests: Vec<PackManifest> = files
        .iter()
        .map(|(id, depends, ..)| manifest(id, depends))
        .collect();
    let paths: Vec<String> = files
        .iter()
        .map(|(id, _, name, _)| format!("{id}/{name}"))
        .collect();
    let sources: Vec<ComponentSource<'_>> = files
        .iter()
        .zip(&manifests)
        .zip(&paths)
        .map(|(((_, _, name, src), manifest), file)| ComponentSource {
            file,
            name,
            manifest,
            src,
        })
        .collect();
    let (components, errors) = Components::read(&sources, &textures(), &styles());
    let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
    (components, errors.join("\n"))
}

fn sound(files: &[File<'_>]) -> Components {
    let (components, errors) = read(files);
    assert_eq!(errors, "");
    components
}

/// What is wrong with the one component `src` of the pack `a`.
fn refused(src: &str) -> String {
    read(&[("a", "", "one.ron", src)]).1
}

fn look(elements: &str) -> ScreenLook {
    let src = format!("(root: (kind: Panel, children: [{elements}]))");
    parse("menu.ron", &src).unwrap_or_else(|error| panic!("{error}: {src}"))
}

/// `elements` in a menu of the pack `id`, once its components are placed.
fn placed(
    components: &Components,
    (id, depends): (&str, &str),
    elements: &str,
) -> Result<(ScreenLook, place::Placed), String> {
    let (manifest, textures) = (manifest(id, depends), textures());
    let mut look = look(elements);
    components
        .place(&Author::new(&manifest, &textures), &mut look)
        .map(|placed| (look, placed))
        .map_err(|problems| problems.join("\n"))
}

/// In a menu of the pack `a`, `elements` are those of `by_hand`, which has no component.
fn assert_same(components: &Components, elements: &str, by_hand: &str) {
    let (found, _) = placed(components, ("a", ""), elements)
        .unwrap_or_else(|problems| panic!("{problems}: {elements}"));
    assert_eq!(found, look(by_hand), "{elements}");
}

/// Why a menu of the pack `a` may not have `elements`.
fn problems(components: &Components, elements: &str) -> String {
    match placed(components, ("a", ""), elements) {
        Ok(_) => String::new(),
        Err(problems) => problems,
    }
}

fn assert_tells(found: &str, words: &[&str]) {
    for word in words {
        assert!(found.contains(word), "no `{word}` in: {found}");
    }
}

/// The names of the elements of a look, in order.
fn names(look: &ScreenLook) -> Vec<String> {
    fn gather(element: &Element, found: &mut Vec<String>) {
        found.extend(element.name.clone());
        for child in &element.children {
            gather(child, found);
        }
    }
    let mut found = Vec::new();
    gather(&look.root, &mut found);
    found
}

const ANSWER: &str = r#"(
    texts: ["word"],
    actions: ["does"],
    images: {"icon": Optional(None), "mark": Optional("icon")},
    styles: {"look": Optional("calm")},
    root: (
        kind: Button(on_click: [Do("$does")]),
        children: [
            (kind: Image(texture: "$icon"), layout: (width: Px(16), height: Px(16))),
            (kind: Image(texture: "$mark"), layout: (width: Px(8), height: Px(8))),
            (kind: Text(text: "$word"), style: "$look"),
        ],
    ),
)"#;

fn answer() -> Components {
    sound(&[("a", "", "answer.ron", ANSWER)])
}

/// The use of `ANSWER` with `more` said of it.
fn asked(more: &str) -> String {
    format!(
        r#"(kind: Component(of: "answer", texts: {{"word": "a.b"}}, actions: {{"does": "go"}}, {more}))"#
    )
}

/// What `asked` is, with `pictures` before the words and the words drawn with `style`.
fn answered(pictures: &str, style: &str) -> String {
    format!(
        r#"(
            kind: Button(on_click: [Do("go")]),
            children: [{pictures} (kind: Text(text: "a.b"), {style})],
        )"#
    )
}

fn picture(texture: &str, side: u16) -> String {
    format!(
        r#"(kind: Image(texture: "{texture}"), layout: (width: Px({side}), height: Px({side}))),"#
    )
}

#[test]
fn a_texture_or_a_style_is_left_out_given_or_turned_off() {
    let calm = r#"style: "a:calm""#;
    let mark = picture("a:icon", 8);
    // Left out: the defaults. An Image without one is not there, nor is an empty element in its place.
    assert_same(&answer(), &asked(""), &answered(&mark, calm));
    // Given: in the words of the menu, whose styles come after.
    assert_same(
        &answer(),
        &asked(r#"images: {"icon": "lit", "mark": "rest"}, styles: {"look": "loud"}"#),
        &answered(
            &(picture("lit", 16) + &picture("rest", 8)),
            r#"style: "loud""#,
        ),
    );
    // `None`: nothing, whatever the default.
    assert_same(
        &answer(),
        &asked(r#"images: {"icon": None, "mark": None}, styles: {"look": None}"#),
        &answered("", ""),
    );
}

#[test]
fn a_picture_turned_off_takes_its_states_and_its_slice_with_it() {
    let components = sound(&[(
        "a",
        "",
        "box.ron",
        r#"(
            images: {"back": Optional(None), "rest": Optional(None), "lit": Optional(None)},
            root: (kind: Panel, image: "$back", slice: 4, children: [
                (
                    kind: Button(on_click: [], textures: (normal: "$rest", hover: "$lit", pressed: "page")),
                    slice: 4,
                ),
            ]),
        )"#,
    )]);
    let used = |images: &str| format!(r#"(kind: Component(of: "box", images: {{{images}}}))"#);
    assert_same(
        &components,
        &used(""),
        r#"(kind: Panel, children: [(kind: Button(on_click: []))])"#,
    );
    assert_same(
        &components,
        &used(r#""back": "page", "rest": "rest""#),
        r#"(kind: Panel, image: "page", slice: 4, children: [(
            kind: Button(on_click: [], textures: (normal: "rest", pressed: "a:page")),
            slice: 4,
        )])"#,
    );
}

#[test]
fn what_is_needed_is_given_and_nothing_else() {
    let components = sound(&[
        ("a", "", "answer.ron", ANSWER),
        (
            "a",
            "",
            "sign.ron",
            r#"(
                images: {"shown": Required},
                root: (kind: Panel, children: [(kind: Image(texture: "$shown"))]),
            )"#,
        ),
    ]);
    let more = asked(r#"parts: {"more": []}, images: {"other": "lit"}"#);
    let placed_by_hand = asked("").replace("(kind:", "(layout: (gap: 3), kind:");
    let cases: &[(&str, &[&str])] = &[
        (
            r#"(kind: Component(of: "answer"))"#,
            &[
                "component `answer`",
                "`texts` need `word`",
                "`actions` need `does`",
            ],
        ),
        (
            &more,
            &[
                "no `more` among its `parts`",
                "no `other` among its `images`",
            ],
        ),
        (
            r#"(kind: Component(of: "sign"))"#,
            &["`images` need `shown`"],
        ),
        (
            r#"(kind: Component(of: "sign", images: {"shown": None}))"#,
            &["need `shown`, which is not `None`"],
        ),
        (r#"(kind: Component(of: "lost"))"#, &["none of this name"]),
        (
            r#"(kind: Component(of: "b:answer"))"#,
            &["does not depend on"],
        ),
        (&placed_by_hand, &["`place`"]),
    ];
    for (element, words) in cases {
        assert_tells(&problems(&components, element), words);
    }
    // The same twice in one table is never the last one kept.
    let src = format!(
        "(root: {})",
        asked(r#"images: {"icon": "lit", "icon": None}"#)
    );
    parse::<ScreenLook>("menu.ron", &src).expect_err("twice");
}

/// Each property said of the place comes over the component's own and over its rules, and no other does.
#[test]
fn a_place_comes_over_the_component_one_property_at_a_time() {
    let components = sound(&[(
        "a",
        "",
        "card.ron",
        r#"(root: (
            kind: Panel,
            layout: (gap: 5, width: Px(300), max_width: Px(400), grow: true, margin: (top: 3), responsive: [
                (when: (max_width: 900), direction: Column, width: Percent(100), grow: false),
                (when: (max_width: 500), width: Percent(50)),
                (when: (max_height: 400), height: Px(80)),
            ]),
        ))"#,
    )]);
    let used = |place: &str| {
        format!(r#"(kind: Component(of: "card", place: ({place})), visible_if: "asked")"#)
    };
    let by_hand =
        |layout: &str| format!(r#"(kind: Panel, visible_if: "asked", layout: (gap: 5, {layout}))"#);
    assert_same(
        &components,
        &used(""),
        &by_hand(
            "width: Px(300), max_width: Px(400), grow: true, margin: (top: 3), responsive: [
                (when: (max_width: 900), direction: Column, width: Percent(100), grow: false),
                (when: (max_width: 500), width: Percent(50)),
                (when: (max_height: 400), height: Px(80)),
            ]",
        ),
    );
    // The second rule said nothing else: it is gone.
    assert_same(
        &components,
        &used("width: Px(200), at: (x: 4, y: 5), from: BottomRight"),
        &by_hand(
            "width: Px(200), at: (x: 4, y: 5), from: BottomRight, max_width: Px(400), grow: true,
            margin: (top: 3), responsive: [
                (when: (max_width: 900), direction: Column, grow: false),
                (when: (max_height: 400), height: Px(80)),
            ]",
        ),
    );
    // `None` takes the component's own off.
    assert_same(
        &components,
        &used("width: None, height: None, max_width: None, grow: None, margin: None"),
        &by_hand("responsive: [(when: (max_width: 900), direction: Column)]"),
    );
}

const FRAME: &str = r#"(
    parts: ["inside", "below"],
    root: (kind: Panel, image: "page", name: "whole", children: [
        (kind: Panel, name: "top", children: [(kind: Text(text: "a.first")), (kind: Part(of: "inside"))]),
        (kind: Part(of: "below")),
    ]),
)"#;

/// Elements given go where their part is, as many as there are, in their order.
#[test]
fn parts_put_whole_elements_inside_a_component() {
    let components = sound(&[("a", "", "frame.ron", FRAME)]);
    assert_same(
        &components,
        r#"(kind: Component(of: "frame", parts: {
            "inside": [(kind: Text(text: "a.b"), name: "mine"), (kind: Image(texture: "lit"))],
            "below": [],
        }))"#,
        // A name with more before it is written by the loader alone.
        r#"(kind: Panel, image: "a:page", name: "1/whole", children: [
            (kind: Panel, name: "1/top", children: [
                (kind: Text(text: "a.first")),
                (kind: Text(text: "a.b"), name: "mine"),
                (kind: Image(texture: "lit")),
            ]),
        ])"#,
    );
}

const ROW: &str = r#"(
    texts: ["yes"],
    images: {"icon": Optional(None)},
    root: (kind: Component(of: "frame", parts: {
        "inside": [(kind: Text(text: "$yes"), name: "word"), (kind: Image(texture: "$icon"), name: "icon")],
        "below": [(kind: Component(of: "frame", parts: {"inside": [], "below": []}))],
    }, place: (width: Px(9), height: Px(8)))),
)"#;

/// What a component is given goes through to those inside it; the names are those of who wrote them, and
/// the same each time.
#[test]
fn components_go_in_one_another_and_keep_their_names_apart() {
    let components = sound(&[("a", "", "frame.ron", FRAME), ("a", "", "row.ron", ROW)]);
    let used = r#"
        (kind: Component(of: "row", texts: {"yes": "a.b"}, images: {"icon": "lit"}, place: (width: Px(7)))),
        (kind: Component(of: "row", texts: {"yes": "a.c"})),
    "#;
    let (found, about) = placed(&components, ("a", ""), used).expect("sound");
    let expected = [
        "1/1/whole",
        "1/1/top",
        "1/word",
        "1/icon",
        "1/2/whole",
        "1/2/top", //
        "2/1/whole",
        "2/1/top",
        "2/word",
        "2/2/whole",
        "2/2/top",
    ];
    assert_eq!(names(&found), expected);
    let (again, _) = placed(&components, ("a", ""), used).expect("sound");
    assert_eq!(again, found);

    // The nearest place is the last one said; the other property stays.
    let sizes: Vec<_> = (found.root.children.iter())
        .map(|child| (child.layout.width, child.layout.height))
        .collect();
    let [first, second] = [7, 9].map(|width| (Some(Length::Px(width)), Some(Length::Px(8))));
    assert_eq!(sizes, [first, second]);

    // Where each element came from, in the order they are met.
    let origins: Vec<Option<&str>> = (0..9).map(|index| about.origins.of(index)).collect();
    let (row, frame) = (Some("a:row"), Some("a:row > a:frame"));
    assert_eq!(
        origins,
        [None, frame, frame, frame, row, row, frame, frame, frame]
    );
}

/// What a component names is its own pack's, what it is given is the menu's; and a menu may use a
/// component that names what the menu's pack does not know.
#[test]
fn names_are_of_the_pack_that_wrote_them() {
    let components = sound(&[
        ("a", "", "frame.ron", FRAME),
        (
            "b",
            "a",
            "sheet.ron",
            r#"(
                parts: ["on"],
                images: {"icon": Optional("a:icon")},
                root: (kind: Component(of: "a:frame", parts: {
                    "inside": [
                        (kind: Image(texture: "$icon")),
                        (kind: Button(on_click: []), style: "a:sheet"),
                        (kind: Text(text: "b.c", color: "$a:ink"), set: (text: (size: 12))),
                    ],
                    "below": [(kind: Part(of: "on"))],
                })),
            )"#,
        ),
    ]);
    let used =
        r#"(kind: Component(of: "b:sheet", parts: {"on": [(kind: Image(texture: "lit"))]}))"#;
    let (found, about) = placed(&components, ("c", "b"), used).expect("sound");
    let by_hand = r#"(kind: Panel, image: "a:page", name: "1/1/whole", children: [
        (kind: Panel, name: "1/1/top", children: [
            (kind: Text(text: "a.first")),
            (kind: Image(texture: "a:icon")),
            (kind: Button(on_click: []), style: "a:sheet"),
            (kind: Text(text: "b.c", color: "102321"), set: (text: (size: 12))),
        ]),
        (kind: Image(texture: "lit")),
    ])"#;
    assert_eq!(found, look(by_hand));

    // The styles then find what the pack of the menu may not name itself.
    let (manifest, textures) = (manifest("c", "b"), textures());
    let author = Author::new(&manifest, &textures);
    let mut alone = found.clone();
    let (_, problems) = styles().dress(&author, &about.origins, &mut alone);
    assert_tells(
        &problems.join("\n"),
        &["in b:sheet: style `a:sheet` is of a pack this one does not depend on"],
    );
    let mut dressed = found;
    let author = author.vouching(about.vouched);
    let (brought, problems) = styles().dress(&author, &about.origins, &mut dressed);
    assert_eq!(problems, Vec::<String>::new());
    assert!(brought.contains("a:rest"));
}

#[test]
fn a_faulty_component_says_what_is_wrong_with_it() {
    let cases: &[(&str, &[&str])] = &[
        ("(root: (kind: Panel), more: 1)", &["one.ron", "more"]),
        (
            r#"(texts: ["word"], root: (kind: Panel))"#,
            &["a/one.ron", "`word` of `texts` goes nowhere"],
        ),
        (
            r#"(parts: ["in"], root: (kind: Panel))"#,
            &["`in` of `parts` goes nowhere"],
        ),
        (
            r#"(actions: ["Go"], root: (kind: Button(on_click: [Do("$Go")])))"#,
            &["`Go` of `actions`", "[a-z0-9_]"],
        ),
        (
            r#"(texts: ["w", "w"], root: (kind: Text(text: "$w")))"#,
            &["`w` is twice in `texts`"],
        ),
        (
            r#"(root: (kind: Button(on_click: [Do("$go")])))"#,
            &["`$go` is not listed in `actions`"],
        ),
        // Of another table is not of this one.
        (
            r#"(texts: ["go"], root: (kind: Button(on_click: [Do("$go")])))"#,
            &[
                "`$go` is not listed in `actions`",
                "`go` of `texts` goes nowhere",
            ],
        ),
        (
            r#"(root: (kind: Panel, children: [(kind: Part(of: "in"))]))"#,
            &["Part `in` is not listed"],
        ),
        (
            r#"(parts: ["in"], root: (kind: Panel, children: [(kind: Part(of: "in")), (kind: Part(of: "in"))]))"#,
            &["Part `in` is placed twice"],
        ),
        (
            r#"(parts: ["in"], root: (kind: Panel, children: [(kind: Part(of: "in"), layout: (gap: 1))]))"#,
            &["a Part says nothing else"],
        ),
        (
            r#"(parts: ["in"], root: (kind: Part(of: "in")))"#,
            &["the `root` is one element"],
        ),
        (
            r#"(images: {"i": Optional(None)}, root: (kind: Image(texture: "$i")))"#,
            &["the `root` is one element"],
        ),
        (
            r#"(images: {"i": Optional(None)}, root: (kind: Panel, children: [
                (kind: Image(texture: "$i"), children: [(kind: Panel)]),
            ]))"#,
            &["the Image `$i` holds nothing"],
        ),
        (
            r#"(root: (kind: Panel, visible_if: "asked"))"#,
            &["the `root` has no `visible_if`"],
        ),
        (
            r#"(root: (kind: Panel, image: "lost"))"#,
            &["unknown texture `lost`"],
        ),
        (
            r#"(root: (kind: Panel, image: "b:page"))"#,
            &["does not depend on"],
        ),
        (
            r#"(images: {"i": Optional("lost")}, root: (kind: Panel, image: "$i"))"#,
            &["unknown texture `lost`"],
        ),
        (
            r#"(root: (kind: Text(text: "a.b"), style: "lost"))"#,
            &["unknown style `lost`"],
        ),
        (
            r#"(root: (kind: Text(text: "a.b", color: "$lost")))"#,
            &["unknown color `$lost`"],
        ),
        (
            r#"(root: (kind: Panel, name: "n", children: [(kind: Panel, name: "n")]))"#,
            &["`n` is already used"],
        ),
        (
            r#"(root: (kind: Component(of: "lost")))"#,
            &["in a:one: component `a:lost`: there is none"],
        ),
    ];
    for (src, words) in cases {
        assert_tells(&refused(src), words);
    }
}

/// An optional texture is not passed on where one is needed.
#[test]
fn what_may_be_off_is_not_given_where_it_is_needed() {
    let sign = r#"(images: {"shown": Required}, root: (kind: Panel, image: "$shown"))"#;
    let around = |visual: &str| {
        let src = format!(
            r#"(
                images: {{"icon": {visual}}},
                root: (kind: Component(of: "sign", images: {{"shown": "$icon"}})),
            )"#
        );
        read(&[("a", "", "sign.ron", sign), ("a", "", "around.ron", &src)]).1
    };
    assert_eq!(around("Required"), "");
    assert_tells(
        &around(r#"Optional("icon")"#),
        &["a/around.ron", "`$icon` is optional"],
    );
}

/// A faulty component goes alone, with those that use it; a menu is then told so.
#[test]
fn a_faulty_component_leaves_the_others() {
    let uses =
        |of: &str| format!(r#"(root: (kind: Panel, children: [(kind: Component(of: "{of}"))]))"#);
    let (components, errors) = read(&[
        ("a", "", "good.ron", "(root: (kind: Panel))"),
        (
            "a",
            "",
            "bad.ron",
            r#"(root: (kind: Panel, image: "lost"))"#,
        ),
        ("a", "", "over.ron", &uses("bad")),
        ("a", "", "fine.ron", &uses("good")),
        ("a", "", "Odd Name.ron", "(root: (kind: Panel))"),
    ]);
    assert_eq!(errors.lines().count(), 3, "{errors}");
    assert_tells(&errors, &["a/bad.ron", "a/over.ron", "a/Odd Name.ron"]);
    let used = |of: &str| format!(r#"(kind: Component(of: "{of}"))"#);
    assert_eq!(problems(&components, &used("fine")), "");
    for of in ["bad", "over"] {
        assert_tells(&problems(&components, &used(of)), &["it is left out"]);
    }
}

fn holding(of: &str) -> String {
    format!(r#"(root: (kind: Panel, children: [(kind: Component(of: "{of}"))]))"#)
}

#[test]
fn components_that_come_back_to_themselves_are_left_out() {
    let (one, two, three) = (holding("two"), holding("three"), holding("one"));
    let (components, errors) = read(&[
        ("a", "", "one.ron", &one),
        ("a", "", "two.ron", &two),
        ("a", "", "three.ron", &three),
        ("a", "", "self.ron", &holding("self")),
        ("a", "", "good.ron", "(root: (kind: Panel))"),
    ]);
    assert_tells(
        &errors,
        &[
            "comes back to itself: a:one > a:two > a:three > a:one",
            "comes back to itself: a:self > a:self",
        ],
    );
    assert_eq!(
        problems(&components, r#"(kind: Component(of: "good"))"#),
        ""
    );
    assert_tells(
        &problems(&components, r#"(kind: Component(of: "one"))"#),
        &["it is left out"],
    );
}

#[test]
fn components_go_so_deep_and_no_deeper() {
    let sources: Vec<(String, String)> = (0..=MAX_COMPONENT_DEPTH)
        .map(|index| {
            let src = match index {
                0 => "(root: (kind: Panel))".to_owned(),
                _ => format!(r#"(root: (kind: Component(of: "c{}")))"#, index - 1),
            };
            (format!("c{index}.ron"), src)
        })
        .collect();
    let files: Vec<File<'_>> = (sources.iter())
        .map(|(name, src)| ("a", "", name.as_str(), src.as_str()))
        .collect();
    let (components, errors) = read(&files);
    assert_eq!(errors.lines().count(), 1, "{errors}");
    assert_tells(
        &errors,
        &[
            "a/c8.ron",
            "more than 8 components one in another: a:c8 > a:c7 > a:c6",
        ],
    );
    let deepest = r#"(kind: Component(of: "c7"))"#;
    assert_same(&components, deepest, "(kind: Panel)");
}

/// Each holds the one before it 40 times: written out, the last would have 40^7 elements.
#[test]
fn too_many_elements_stop_before_they_are_written() {
    let sources: Vec<(String, String)> = (0..MAX_COMPONENT_DEPTH)
        .map(|index| {
            let inside = match index {
                0 => String::new(),
                _ => format!(r#"(kind: Component(of: "c{}")),"#, index - 1).repeat(40),
            };
            let src = format!("(root: (kind: Panel, children: [{inside}]))");
            (format!("c{index}.ron"), src)
        })
        .collect();
    let files: Vec<File<'_>> = (sources.iter())
        .map(|(name, src)| ("a", "", name.as_str(), src.as_str()))
        .collect();
    let found = problems(&sound(&files), r#"(kind: Component(of: "c7"))"#);
    assert_eq!(found.lines().count(), 1, "{found}");
    assert_tells(&found, &["in a:c7 > a:c6", "more than 512 elements"]);

    // As many as a menu may have are still written.
    let most = r#"(kind: Component(of: "c0")),"#.repeat(MAX_SCREEN_ELEMENTS - 1);
    assert_eq!(problems(&sound(&files), &most), "");
    let more = format!(r#"{most}(kind: Panel)"#);
    assert_tells(&problems(&sound(&files), &more), &["more than 512"]);
}

/// Elements deep in a component count from the menu's root.
#[test]
fn a_component_goes_no_deeper_than_a_menu() {
    let deep = |levels: usize| {
        let (open, close) = ("(kind: Panel, children: [", "])");
        format!(
            "{}(kind: Panel){}",
            open.repeat(levels),
            close.repeat(levels)
        )
    };
    let src = format!("(root: {})", deep(9));
    let components = sound(&[("a", "", "deep.ron", &src)]);
    let within = |levels: usize| {
        let used = r#"(kind: Component(of: "deep"))"#;
        problems(&components, &deep(levels).replace("(kind: Panel)", used))
    };
    // The root, five Panels, then the ten of the component.
    assert_eq!(within(5), "");
    assert_tells(&within(6), &["in a:deep: more than 16 elements deep"]);
}

const FIRST: &str = r#"(
    texts: ["word"],
    images: {"icon": Optional(None), "back": Required},
    root: (kind: Panel, image: "$back", children: [
        (kind: Image(texture: "$icon")),
        (kind: Text(text: "$word")),
    ]),
)"#;

/// The first component of `a` with what `src` of `b` makes of it.
fn replaced(src: &str) -> (Components, String) {
    read(&[
        // Before the pack it changes, as the folders may be.
        ("b", "a", "a/first.ron", src),
        ("a", "", "first.ron", FIRST),
    ])
}

#[test]
fn a_later_pack_takes_the_place_of_a_component() {
    // It may ask for less, and for more that is optional; its textures are its own.
    let (components, errors) = replaced(
        r#"(
            texts: ["word"],
            images: {"icon": Optional("icon"), "back": Optional(None), "more": Optional(None)},
            styles: {"look": Optional(None)},
            root: (kind: Panel, image: "page", children: [
                (kind: Text(text: "$word"), style: "$look"),
                (kind: Image(texture: "$icon")),
            ]),
        )"#,
    );
    assert_eq!(errors, "");
    assert_same(
        &components,
        r#"(kind: Component(of: "first", texts: {"word": "a.b"}, images: {"back": "rest"}))"#,
        r#"(kind: Panel, image: "b:page", children: [
            (kind: Text(text: "a.b")),
            (kind: Image(texture: "b:icon")),
        ])"#,
    );
}

/// What could not be used as the first was is left out, and the first stays.
#[test]
fn what_would_break_a_menu_takes_no_place() {
    let used =
        r#"(kind: Component(of: "first", texts: {"word": "a.b"}, images: {"back": "rest"}))"#;
    let by_hand = r#"(kind: Panel, image: "rest", children: [(kind: Text(text: "a.b"))])"#;
    for (src, words) in [
        (
            r#"(images: {"icon": Optional(None), "back": Required}, root: (kind: Panel))"#,
            "it lacks `word` among its `texts`",
        ),
        (
            r#"(
                texts: ["word", "other"],
                images: {"icon": Optional(None), "back": Required},
                root: (kind: Panel, children: [(kind: Text(text: "$word")), (kind: Text(text: "$other"))]),
            )"#,
            "nothing gives it `other` of its `texts`",
        ),
        (
            r#"(
                texts: ["word"],
                images: {"back": Required},
                root: (kind: Text(text: "$word")),
            )"#,
            "it lacks `icon` among its `images`",
        ),
        (
            r#"(
                texts: ["word"],
                images: {"icon": Required, "back": Required},
                root: (kind: Text(text: "$word")),
            )"#,
            "`icon` of its `images` has to be optional",
        ),
        (
            r#"(
                texts: ["word"],
                images: {"icon": Optional(None), "back": Required},
                styles: {"look": Required},
                root: (kind: Text(text: "$word")),
            )"#,
            "`look` of its `styles` has to be optional",
        ),
        // Sound alone, but it comes back to the one it takes the place of.
        (
            r#"(
                texts: ["word"],
                images: {"icon": Optional(None), "back": Required},
                root: (kind: Component(of: "a:first", texts: {"word": "$word"}, images: {"back": "$back"})),
            )"#,
            "comes back to itself: a:first > a:first",
        ),
        ("(root: (kind: Panel, image: \"lost\"))", "unknown texture"),
    ] {
        let (components, errors) = replaced(src);
        assert_tells(&errors, &["b/a/first.ron", words]);
        assert_same(&components, used, by_hand);
    }
    let panel = "(root: (kind: Panel))";
    let (_, errors) = read(&[
        ("a", "", "a/first.ron", panel),
        ("b", "a", "a/lost.ron", panel),
        ("c", "", "a/first.ron", panel),
    ]);
    assert_tells(
        &errors,
        &[
            "a/a/first.ron: a pack's own components are not in a folder",
            "no component `a:lost`",
            "c/a/first.ron",
            "does not depend on",
        ],
    );
}

/// The whole way a menu is read: what goes through a component counts as written in the menu, and the
/// checks say which component is at fault.
#[test]
fn a_menu_is_checked_with_its_components_in_place() {
    let [title, ..] = &MENUS;
    let quit = r#"kind: Button(on_click: [Do("quit")])"#;
    assert!(title.built_in.contains(quit));
    let components = sound(&[
        (
            "a",
            "",
            "leave.ron",
            r#"(
                actions: ["does"],
                parts: ["in"],
                root: (kind: Button(on_click: [Do("$does")]), style: "sheet", children: [(kind: Part(of: "in"))]),
            )"#,
        ),
        (
            "a",
            "",
            "wide.ron",
            r#"(root: (kind: Panel, name: "same", layout: (width: Percent(101))))"#,
        ),
        (
            "a",
            "",
            "measured.ron",
            r#"(root: (kind: Panel, children: [
                (kind: Panel, layout: (responsive: [(when: (max_width: 300), gap: 4)])),
            ]))"#,
        ),
        (
            "a",
            "",
            "said.ron",
            r#"(root: (kind: Panel, name: "same", children: [(kind: Text(text: "a.b"), name: "inner")]))"#,
        ),
    ]);
    let read = |element: &str| {
        // The Button with its words, in the engine's own title.
        let at = title.built_in.find(quit).expect("quit");
        let open = title.built_in[..at].rfind('(').expect("open");
        let mut depth = 0_usize;
        let end = title.built_in[open..]
            .char_indices()
            .find_map(|(index, found)| {
                match found {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                (depth == 0).then_some(open + index + 1)
            })
            .expect("close");
        let src = format!(
            "{}{element}{}",
            &title.built_in[..open],
            &title.built_in[end..]
        );
        let (manifest, textures) = (manifest("a", ""), textures());
        check_menu(
            title,
            "menu.ron",
            &src,
            &manifest,
            &textures,
            &components,
            &styles(),
        )
        .map_err(|error| error.to_string())
    };
    let leave = |does: &str| {
        format!(
            r#"(kind: Component(of: "leave", actions: {{"does": "{does}"}}, parts: {{"in": [
                (kind: Component(of: "said")),
                (kind: Component(of: "said")),
            ]}}))"#
        )
    };
    read(&leave("quit")).expect("the way out is there");
    let lost = read(&leave("nothing")).expect_err("no way out");
    assert_tells(
        &lost,
        &[
            "in a:leave: unknown menu action `nothing`",
            "nothing offers `quit`",
        ],
    );
    // Told alone: the rest would be of a look that is not the file's.
    let unplaced = read(r#"(kind: Component(of: "leave"))"#).expect_err("not given");
    assert_tells(&unplaced, &["menu.ron", "`actions` need `does`"]);
    assert!(!unplaced.contains("offers"), "{unplaced}");

    let with = |more: &str| read(&format!("{}, {more}", leave("quit"))).expect_err("refused");
    let wide = with(r#"(kind: Component(of: "wide"))"#);
    assert_tells(&wide, &["in a:wide: 101 percent"]);
    let measured = with(r#"(kind: Component(of: "measured"))"#);
    assert_tells(&measured, &["in a:measured: responsive rule 1"]);
    // Only the loader writes such a name.
    let forged = with(r#"(kind: Panel, name: "9/same")"#);
    assert_tells(&forged, &["`9/same`"]);
}

/// The survival pack's own, against the menus as they were written before.
#[test]
fn the_shipped_components_are_what_the_menus_had_written_out() {
    const QUESTION: &str =
        include_str!("../../../../../content/mossholm_survival/assets/ui/components/question.ron");
    const ROW: &str =
        include_str!("../../../../../content/mossholm_survival/assets/ui/components/row.ron");
    const SHIPPED_STYLES: &str =
        include_str!("../../../../../content/mossholm_survival/assets/ui/styles.ron");
    let manifest = manifest("mossholm_survival", "");
    let textures: BTreeSet<String> = ["page", "trash"]
        .into_iter()
        .map(str::to_owned)
        .chain(["action", "soft"].iter().flat_map(|name| {
            ["", "_hover", "_pressed", "_disabled"].map(|state| format!("{name}{state}"))
        }))
        .map(|name| format!("mossholm_survival:mh_{name}"))
        .collect();
    let (styles, errors) = Styles::read(
        &[StylePack {
            file: "styles.ron",
            manifest: &manifest,
            src: SHIPPED_STYLES,
        }],
        &textures,
    );
    assert!(errors.is_empty(), "{errors:?}");
    let sources =
        [("question.ron", QUESTION), ("row.ron", ROW)].map(|(name, src)| ComponentSource {
            file: name,
            name,
            manifest: &manifest,
            src,
        });
    let (components, errors) = Components::read(&sources, &textures, &styles);
    assert!(errors.is_empty(), "{errors:?}");
    let shown = |elements: &str| {
        let author = Author::new(&manifest, &textures);
        let mut look = look(elements);
        let placed = components.place(&author, &mut look).expect("sound");
        let author = author.vouching(placed.vouched);
        let (_, problems) = styles.dress(&author, &placed.origins, &mut look);
        assert_eq!(problems, Vec::<String>::new());
        look
    };

    let question = |icon: &str, color: &str| {
        format!(
            r#"(
                kind: Panel,
                visible_if: "ask",
                layout: (direction: Column, gap: 7),
                children: [
                    (
                        kind: List(of: "question"),
                        layout: (direction: Column, gap: 7),
                        children: [(kind: Text(value: "line", color: "notice_text"))],
                    ),
                    (
                        kind: Panel,
                        layout: (gap: 14),
                        children: [
                            (
                                kind: Button(on_click: [Do("confirm")]),
                                layout: (width: Px(132), gap: 8),
                                children: [{icon} (kind: Text(text: "a.sure", {color}))],
                            ),
                            (
                                kind: Button(on_click: [Do("cancel")]),
                                layout: (width: Px(132), gap: 8),
                                children: [(kind: Text(text: "mossholm.menu.cancel"))],
                            ),
                        ],
                    ),
                ],
            )"#
        )
    };
    let used = |more: &str| {
        format!(
            r#"(
                kind: Component(
                    of: "question",
                    texts: {{"yes": "a.sure"}},
                    actions: {{"yes": "confirm", "no": "cancel"}},
                    {more}
                ),
                visible_if: "ask",
            )"#
        )
    };
    assert_eq!(shown(&used("")), look(&question("", "")));
    assert_eq!(
        shown(&used(
            r#"images: {"icon": "mh_trash"}, styles: {"yes": "danger"}"#
        )),
        look(&question(&picture("mh_trash", 16), r#"color: "ffb5af""#))
    );
    assert_eq!(
        shown(
            r#"(kind: Component(of: "row", parts: {
                "words": [(kind: Text(value: "label", size: 20)), (kind: Text(value: "error"))],
                "controls": [(kind: Setting(of: "value"))],
            }))"#
        ),
        look(
            r#"(
                kind: Panel,
                image: "mossholm_survival:mh_page", slice: 8, layout: (gap: 12, center: true, padding: 12, width: Percent(100), responsive: [
                    (when: (max_width: 760), direction: Column),
                ]),
                children: [
                    (
                        kind: Panel,
                        layout: (direction: Column, width: Percent(100), grow: true),
                        children: [(kind: Text(value: "label", size: 20)), (kind: Text(value: "error"))],
                    ),
                    (
                        kind: Panel,
                        layout: (gap: 12, center: true),
                        children: [(kind: Setting(of: "value"))],
                    ),
                ],
            )"#
        )
    );
}

/// What is said of an element of a component is given as its other words are.
#[test]
fn a_component_is_given_what_its_tips_say() {
    let src = r#"(
        texts: ["why"],
        root: (kind: Panel, tip: Text("$why"), children: [(kind: Text(text: "a.b"), tip: Text("a.c"))]),
    )"#;
    let components = sound(&[("a", "", "one.ron", src)]);
    assert_same(
        &components,
        r#"(kind: Component(of: "one", texts: {"why": "a.why"}))"#,
        r#"(kind: Panel, tip: Text("a.why"), children: [(kind: Text(text: "a.b"), tip: Text("a.c"))])"#,
    );
    let unknown = refused(r#"(root: (kind: Panel, tip: Text("$why")))"#);
    assert_tells(&unknown, &["$why"]);
    let astray = r#"(kind: Component(of: "one", texts: {"why": "a.why"}), tip: Text("a.c"))"#;
    assert_tells(&problems(&components, astray), &["says nothing else"]);
}
