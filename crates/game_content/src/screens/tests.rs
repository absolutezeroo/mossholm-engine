use super::*;
use crate::{
    LoadError,
    pack::{PackManifest, parse_manifest},
};

fn manifest(id: &str, depends: &str) -> PackManifest {
    parse_manifest(&format!(
        r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#
    ))
    .expect("test manifest")
}

struct Files {
    manifest: PackManifest,
    definitions: Vec<(String, String)>,
    looks: Vec<(String, String)>,
    textures: Vec<String>,
}

impl Files {
    fn new(id: &str, depends: &str) -> Self {
        Self {
            manifest: manifest(id, depends),
            definitions: Vec::new(),
            looks: Vec::new(),
            textures: Vec::new(),
        }
    }
}

fn load(packs: &[Files]) -> Result<BTreeMap<String, Screen>, LoadError> {
    let sources: Vec<ScreenPack<'_, String>> = packs
        .iter()
        .map(|pack| ScreenPack {
            dir: "dir",
            manifest: &pack.manifest,
            definitions: &pack.definitions,
            looks: &pack.looks,
            textures: &pack.textures,
        })
        .collect();
    load_screens(&sources)
}

const DEFINITION: &str = r#"(
    slots: [(name: "input", count: 4)],
    values: [
        (name: "progress", kind: Number(min: 0, max: 100)),
        (name: "lit", kind: Flag),
        (name: "label", kind: Text(max_length: 32)),
    ],
    actions: ["start"],
)"#;

const LOOK: &str = r#"(
    root: (
        kind: Panel,
        image: "back",
        layout: (width: Px(176), height: Percent(50), direction: Column, gap: 2),
        children: [
            (kind: Text(text: "ns.screen.title")),
            (kind: Text(value: "label")),
            (kind: Image(texture: "ns:back", fill: (value: "progress", toward: Right)),
                layout: (width: Px(24), height: Px(16))),
            (kind: Button(on_click: [Action("start"), Toggle("more")]), visible_if: "lit"),
            (name: "more", kind: Panel, children: [
                (kind: Slot(group: "input", index: 0), layout: (at: (x: 4, y: 8))),
                (kind: SlotGrid(group: "input", columns: 2, first: 1, count: 3,
                    slot: (border: "ff0000", wear_edge: Left))),
            ]),
        ],
    ),
    backdrop: "00000080",
    slot: (side: 20, image: "back", background: "202020", picked: "ffffff", count_at: (x: 2, y: 12)),
)"#;

fn good() -> Files {
    let mut pack = Files::new("ns", "");
    pack.definitions
        .push(("press.ron".into(), DEFINITION.into()));
    pack.looks.push(("press.ron".into(), LOOK.into()));
    pack.textures.push("back.png".into());
    pack
}

/// The errors of a pack whose `from` in the look (or the definition) is `to`.
fn errors_with(from: &str, to: &str) -> String {
    let mut pack = good();
    let mut found = false;
    for (_, src) in pack.definitions.iter_mut().chain(&mut pack.looks) {
        if src.contains(from) {
            *src = src.replacen(from, to, 1);
            found = true;
        }
    }
    assert!(found, "`{from}` is in neither file");
    load(&[pack]).expect_err("must be refused").to_string()
}

#[test]
fn a_definition_and_its_look_load() {
    let screens = load(&[good()]).expect("loads");
    let screen = &screens["ns:press"];
    assert_eq!(screen.definition.actions, ["start"]);
    assert_eq!(screen.definition.slots[0].count, 4);
    assert!(screen.look.is_some());
    assert_eq!(screen.text_keys(), ["ns.screen.title"]);
}

#[test]
fn a_definition_needs_no_look() {
    let mut pack = good();
    pack.looks.clear();
    assert!(load(&[pack]).expect("loads")["ns:press"].look.is_none());
}

#[test]
fn a_look_needs_its_definition() {
    let mut pack = good();
    pack.definitions.clear();
    let error = load(&[pack]).expect_err("refused").to_string();
    assert!(error.contains("no definition"), "{error}");
}

#[test]
fn unknown_and_wrong_references_are_refused() {
    for (from, to, expected) in [
        (
            r#"Action("start")"#,
            r#"Action("stop")"#,
            "unknown action `stop`",
        ),
        (
            r#"value: "label""#,
            r#"value: "none""#,
            "unknown value `none`",
        ),
        (
            r#"value: "label""#,
            r#"value: "lit""#,
            "not a text or a number",
        ),
        (r#"value: "progress""#, r#"value: "lit""#, "not a number"),
        (
            r#"visible_if: "lit""#,
            r#"visible_if: "label""#,
            "not a flag",
        ),
        (
            r#"Toggle("more")"#,
            r#"Toggle("gone")"#,
            "unknown element `gone`",
        ),
        (
            r#"group: "input", index: 0"#,
            r#"group: "out", index: 0"#,
            "unknown slot group `out`",
        ),
        ("index: 0", "index: 4", "4 slots"),
        ("first: 1, count: 3", "first: 1, count: 4", "4 slots"),
        ("first: 1, count: 3", "first: 0, count: 3", "placed twice"),
        ("columns: 2", "columns: 0", "columns"),
        (r#""ns:back""#, r#""ns:gone""#, "unknown texture `ns:gone`"),
        (r#""ns:back""#, r#""other:back""#, "does not depend on"),
        (
            "Text(text: \"ns.screen.title\")",
            "Text()",
            "exactly one of",
        ),
        ("ns.screen.title", "A title", "a key of the language files"),
        ("Percent(50)", "Percent(101)", "0 to 100"),
        (
            r#"(name: "more", kind: Panel"#,
            r#"(name: "No Good", kind: Panel"#,
            "[a-z0-9_]",
        ),
        ("min: 0, max: 100", "min: 5, max: 5", "min below max"),
        ("count: 4", "count: 0", "1 to 256"),
        ("max_length: 32", "max_length: 0", "1 to 256"),
        (
            r#"actions: ["start"]"#,
            r#"actions: ["start", "start"]"#,
            "already used",
        ),
    ] {
        let error = errors_with(from, to);
        assert!(error.contains(expected), "`{to}`: {error}");
    }
}

#[test]
fn every_error_is_collected() {
    let mut pack = good();
    pack.looks[0].1 = LOOK
        .replace(r#"Action("start")"#, r#"Action("stop")"#)
        .replace("index: 0", "index: 9");
    let error = load(&[pack]).expect_err("refused").to_string();
    assert!(
        error.contains("`stop`") && error.contains("4 slots"),
        "{error}"
    );
}

#[test]
fn a_syntax_error_names_its_file_and_line_and_nothing_else() {
    let mut pack = good();
    pack.definitions[0].1 = "(\n  slots: [),\n)".into();
    let error = load(&[pack]).expect_err("refused").to_string();
    assert!(error.contains("dir/screens/press.ron:2:"), "{error}");
    assert!(!error.contains("no definition"), "{error}");
}

#[test]
fn file_names_and_sizes_are_checked_before_parsing() {
    let mut pack = good();
    pack.definitions.push(("Bad.ron".into(), String::new()));
    pack.looks[0].1 = " ".repeat(MAX_SCREEN_FILE_BYTES + 1);
    let error = load(&[pack]).expect_err("refused").to_string();
    assert!(error.contains("invalid file name"), "{error}");
    assert!(error.contains("bytes, at most"), "{error}");
}

#[test]
fn the_tree_is_capped() {
    let element = "(kind: Panel)";
    let many = vec![element; MAX_SCREEN_ELEMENTS].join(",");
    let error = errors_with("children: [", &format!("children: [{many},"));
    assert!(error.contains("elements"), "{error}");

    let mut deep = element.to_owned();
    for _ in 0..MAX_SCREEN_DEPTH {
        deep = format!("(kind: Panel, children: [{deep}])");
    }
    let error = errors_with("children: [", &format!("children: [{deep},"));
    assert!(error.contains("deep"), "{error}");
}

#[test]
fn a_texture_of_a_dependency_is_named_in_full() {
    let mut base = Files::new("base", "");
    base.textures.push("frame.png".into());
    let mut pack = good();
    pack.manifest = manifest("ns", r#"(id: "base", version: "^0.1")"#);
    pack.looks[0].1 = LOOK.replace(r#""ns:back""#, r#""base:frame""#);
    load(&[base, pack]).expect("loads");
}

#[test]
fn drawing_a_look_needs_sizes_and_textures() {
    for (from, to, said) in [
        (
            r#"Toggle("more")])"#,
            r#"Toggle("more")], textures: (normal: "back"))"#,
            "needs a width and a height",
        ),
        (
            r#"toward: Right))"#,
            r#"toward: Right), fit: Cover)"#,
            "a `fill` or `fit: Cover`",
        ),
        (
            r#"fill: (value: "progress", toward: Right))"#,
            r#"focus: (x: 0, y: 0))"#,
            "`focus` needs `fit: Cover`",
        ),
        (
            r#"fill: (value: "progress", toward: Right))"#,
            r#"fit: Cover, focus: (x: 0, y: 101))"#,
            "expected 0 to 100",
        ),
        (
            r#"fill: (value: "progress", toward: Right)),"#,
            r#"fit: Cover), slice: 2,"#,
            "a `slice` or `fit: Cover`",
        ),
        (
            "layout: (width: Px(24), height: Px(16))",
            "layout: (width: Percent(10), height: Px(16))",
            "a width and a height in Px",
        ),
        (
            r#"(name: "more", kind: Panel,"#,
            r#"(name: "more", kind: Panel, slice: 4,"#,
            "`slice` needs a texture",
        ),
        (
            r#"image: "back","#,
            r#"image: "back", slice: 0,"#,
            "at least 1",
        ),
        (
            r#"Text(text: "ns.screen.title")"#,
            r#"Text(text: "ns.screen.title", size: 65)"#,
            "size: expected",
        ),
        (
            r#"Text(text: "ns.screen.title")"#,
            r#"Text(text: "ns.screen.title", color: "red")"#,
            "color `red`",
        ),
    ] {
        let errors = errors_with(from, to);
        assert!(errors.contains(said), "{to}: {errors}");
    }
}

#[test]
fn a_misspelt_field_is_refused() {
    for (from, to, field) in [
        ("index: 0", "index: 0, colunm: 2", "colunm"),
        (
            r#"group: "input", columns: 2"#,
            r#"group: "input", columns: 2, cuont: 1"#,
            "cuont",
        ),
        (
            r#"texture: "ns:back""#,
            r#"texture: "ns:back", fil: 1"#,
            "fil",
        ),
        ("max_length: 32", "max_length: 32, mn: 1", "mn"),
        ("max: 100", "max: 100, stpe: 1", "stpe"),
    ] {
        let error = errors_with(from, to);
        assert!(error.contains(field), "`{to}`: {error}");
    }
}

#[test]
fn an_oversized_definition_is_one_error() {
    let mut pack = good();
    pack.definitions[0].1 = " ".repeat(MAX_SCREEN_FILE_BYTES + 1);
    let error = load(&[pack]).expect_err("refused").to_string();
    assert!(error.contains("bytes, at most"), "{error}");
    assert!(!error.contains("no definition"), "{error}");
}

#[test]
fn a_slots_look_is_checked_and_falls_back_on_the_screens() {
    let screens = load(&[good()]).expect("loads");
    let look = screens["ns:press"].look.as_ref().expect("a look");
    assert_eq!(look.slot.side, Some(20));
    let own = SlotLook {
        border: Some("ff0000".to_owned()),
        side: Some(8),
        ..SlotLook::default()
    };
    let merged = own.over(&look.slot);
    assert_eq!(merged.side, Some(8));
    assert_eq!(merged.border.as_deref(), Some("ff0000"));
    assert_eq!(merged.background.as_deref(), Some("202020"));
    let hovered = |color: &str| SlotLook {
        hover: Some(color.to_owned()),
        ..SlotLook::default()
    };
    let screen = hovered("ffffff30");
    assert_eq!(own.over(&screen).hover.as_deref(), Some("ffffff30"));
    let none = hovered("00000000").over(&screen);
    assert_eq!(none.hover.as_deref(), Some("00000000"));
    assert_eq!(merged.hover, None);
    for (from, to, expected) in [
        (r#"border: "ff0000""#, r#"border: "red""#, "color `red`"),
        (r#"backdrop: "00000080""#, r#"backdrop: "0""#, "color `0`"),
        ("side: 20", "side: 0", "side: expected 1 to"),
        (
            "side: 20",
            r#"side: 20, hover: "ffffff3""#,
            "color `ffffff3`",
        ),
        (
            "side: 20",
            "side: 20, tip_facts: [Uses, Cooldown, Uses]",
            "tip_facts: each at most once",
        ),
        (
            r#"image: "back", background"#,
            r#"image: "none", background"#,
            "unknown texture `none`",
        ),
    ] {
        let errors = errors_with(from, to);
        assert!(errors.contains(expected), "{expected}: {errors}");
    }
}

/// A grid says its columns and what it makes, fills whole rows, and is alone; what is made is shown where
/// there is one.
#[test]
fn a_grid_is_whole_and_says_what_it_makes() {
    let grid =
        |rest: &str| format!(r#"slots: [(name: "input", count: 4), (name: "laid", {rest})]"#);
    let with = |rest: &str| {
        let mut pack = good();
        let (_, definition) = pack.definitions.first_mut().expect("one definition");
        *definition = definition.replace(r#"slots: [(name: "input", count: 4)]"#, &grid(rest));
        let (_, look) = pack.looks.first_mut().expect("one look");
        *look = look.replace(r#"(kind: Text(value: "label")),"#, "(kind: Made()),");
        pack
    };
    let screens = load(&[with(
        r#"count: 6, from: Grid, columns: 3, makes: ["ns:hand"]"#,
    )])
    .expect("loads");
    let laid = screens["ns:press"].definition.grid().expect("a grid");
    assert_eq!((laid.count, laid.columns), (6, 3));
    for (rest, expected) in [
        (
            r#"count: 5, from: Grid, columns: 3, makes: ["ns:hand"]"#,
            "rows",
        ),
        (r#"count: 6, from: Grid, makes: ["ns:hand"]"#, "rows"),
        (
            r#"count: 20, from: Grid, columns: 2, makes: ["ns:hand"]"#,
            "rows",
        ),
        (
            r#"count: 10, from: Grid, columns: 10, makes: ["ns:hand"]"#,
            "rows",
        ),
        ("count: 6, from: Grid, columns: 3", "kinds of place"),
        (
            r#"count: 6, from: Grid, columns: 3, makes: ["hand"]"#,
            "kinds of place",
        ),
        (
            r#"count: 6, from: Grid, columns: 3, makes: ["ns:hand", "ns:hand"]"#,
            "each once",
        ),
        (r#"count: 6, columns: 3"#, "from: Grid"),
        (r#"count: 6"#, "a Made shows"),
        (
            r#"count: 1, from: Grid, columns: 1, makes: ["ns:hand"]), (name: "other", count: 1,
                from: Grid, columns: 1, makes: ["ns:hand"]"#,
            "at most 1",
        ),
    ] {
        let error = load(&[with(rest)]).expect_err("refused").to_string();
        assert!(error.contains(expected), "{rest}: {error}");
    }
}

/// The recipe book is of a grid, whole, and in one piece.
#[test]
fn a_recipe_book_goes_with_a_grid() {
    let with = |grid: bool, elements: &str| {
        let mut pack = good();
        if grid {
            let (_, definition) = pack.definitions.first_mut().expect("one definition");
            *definition = definition.replace(
                r#"slots: [(name: "input", count: 4)]"#,
                r#"slots: [(name: "input", count: 4),
                    (name: "laid", count: 4, from: Grid, columns: 2, makes: ["ns:hand"])]"#,
            );
        }
        let (_, look) = pack.looks.first_mut().expect("one look");
        *look = look.replace(r#"(kind: Text(value: "label")),"#, elements);
        pack
    };
    let search =
        r#"(kind: RecipeSearch(hint: "ns.find"), layout: (width: Px(60), height: Px(12))),"#;
    let book = r#"(kind: Recipes(columns: 5, rows: 6, veil: "00000080")),"#;
    let whole = format!("(kind: RecipeTabs(columns: 5)),{search}{book}");
    assert!(load(&[with(true, &whole)]).is_ok());
    for (grid, elements, expected) in [
        (false, book.to_owned(), "a Recipes shows"),
        (true, search.to_owned(), "goes with a Recipes"),
        (true, format!("{book}{book}"), "at most"),
        (
            true,
            "(kind: Recipes(columns: 0, rows: 6)),".to_owned(),
            "places",
        ),
        (
            true,
            "(kind: Recipes(columns: 99, rows: 99)),".to_owned(),
            "places",
        ),
        (
            true,
            format!("{book}(kind: RecipeSearch()),"),
            "needs a width",
        ),
        (true, book.replace("00000080", "see-through"), "see-through"),
    ] {
        let error = load(&[with(grid, &elements)])
            .expect_err("refused")
            .to_string();
        assert!(error.contains(expected), "{elements}: {error}");
    }
}

/// The player's character is in a mod's screen, at a size the look says.
#[test]
fn a_look_may_show_the_players_character() {
    let with = |element: &str| {
        let mut pack = good();
        let (_, look) = pack.looks.first_mut().expect("one look");
        *look = look.replace(r#"(kind: Text(value: "label")),"#, element);
        pack
    };
    let sized = "layout: (width: Px(64), height: Px(120))";
    for turn in ["", "turn: 20", "turn: -180"] {
        let element = format!("(kind: Figure({turn}), {sized}),");
        assert!(load(&[with(&element)]).is_ok(), "{element}");
    }
    for (element, expected) in [
        ("(kind: Figure()),".to_owned(), "needs a width and a height"),
        (
            format!("(kind: Figure(turn: 181), {sized}),"),
            "expected -180 to 180",
        ),
    ] {
        let error = load(&[with(&element)]).expect_err("refused").to_string();
        assert!(error.contains(expected), "{element}: {error}");
    }
}

/// The catalogue is in any screen, whole and once.
#[test]
fn a_look_has_one_catalogue_at_most() {
    let with = |elements: &str| {
        let mut pack = good();
        let (_, look) = pack.looks.first_mut().expect("one look");
        *look = look.replace(r#"(kind: Text(value: "label")),"#, elements);
        pack
    };
    let search = r#"(kind: CatalogueSearch(), layout: (width: Px(60), height: Px(12))),"#;
    let items = "(kind: Catalogue(columns: 9, rows: 6)),";
    let discard = "(kind: Discard()),";
    let whole = format!("(kind: CatalogueTabs(columns: 5)),{search}{items}{discard}");
    assert!(load(&[with(&whole)]).is_ok());
    for (elements, expected) in [
        (search.to_owned(), "goes with a Catalogue"),
        (format!("{items}{items}"), "at most"),
        (format!("{discard}{discard}"), "one Discard at most"),
        (
            "(kind: Catalogue(columns: 0, rows: 6)),".to_owned(),
            "places",
        ),
        (
            format!("{items}(kind: CatalogueSearch()),"),
            "needs a width",
        ),
    ] {
        let error = load(&[with(&elements)]).expect_err("refused").to_string();
        assert!(error.contains(expected), "{elements}: {error}");
    }
}
