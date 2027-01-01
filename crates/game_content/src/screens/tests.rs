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
            r#"side: 20, refused_color: "dark""#,
            "color `dark`",
        ),
        (
            "side: 20",
            "side: 20, tip_facts: [Uses, Cooldown, Uses]",
            "tip_facts: each at most once",
        ),
        (
            "side: 20",
            "side: 20, tip_width: 9999",
            "tip_width: expected 16 to",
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

/// A screen that asks how many, and commits the player to it and to a price.
const ASKS: &str = r#"(
    values: [(name: "price", kind: Number(min: 0, max: 100)), (name: "open", kind: Flag)],
    actions: ["buy", "leave"],
    inputs: [(
        name: "quantity",
        kind: Choice(options: ["one", "five", "ten"], start: "five"),
        reasons: ["sold_out"],
    )],
    confirms: [(action: "buy", of: ["quantity", "price"])],
)"#;

const ASKED: &str = r#"(root: (kind: Panel, children: [
    (kind: Radio(of: "quantity")),
    (kind: Text(value: "quantity.choice")),
    (kind: Text(value: "quantity.why"), visible_if: "quantity.refused"),
    (kind: Panel, visible_if: "buy.due"),
    (kind: Button(on_click: [Action("buy")]), enabled_if: "open"),
]))"#;

fn asks(definition: &str, look: &str) -> Result<Screen, String> {
    let mut pack = Files::new("ns", "");
    pack.definitions.push(("ask.ron".into(), definition.into()));
    pack.looks.push(("ask.ron".into(), look.into()));
    let loaded = load(&[pack]).map_err(|error| error.to_string())?;
    loaded.into_values().next().ok_or_else(|| "none".to_owned())
}

#[test]
fn a_screen_asks_for_a_choice_drawn_by_either_widget() {
    let screen = asks(ASKS, ASKED).expect("radio buttons");
    let (at, input) = screen.definition.input("quantity").expect("there");
    assert_eq!((at, input.start(), input.options().len()), (0, 1, 3));
    let action = |name| screen.definition.action(name).expect("there");
    assert!(screen.definition.confirms(action("buy")));
    assert!(!screen.definition.confirms(action("leave")));
    assert_eq!(
        input_text_key("ns:ask", "quantity", "five"),
        "ns.screen.ask.quantity.five"
    );
    assert_eq!(
        screen.input_keys("ns:ask"),
        [
            "ns.screen.ask.quantity.one",
            "ns.screen.ask.quantity.five",
            "ns.screen.ask.quantity.ten",
            "ns.screen.ask.quantity.sold_out",
        ]
    );
    let listed = ASKED.replace("Radio", "Dropdown");
    let other = asks(ASKS, &listed).expect("a list");
    assert_eq!(other.definition, screen.definition);
    let own = ASKED.replace(
        r#"Radio(of: "quantity")"#,
        r#"Radio(of: "quantity"), children: [
            (kind: Button(on_click: [Do("choose")]), children: [
                (kind: Text(value: "choice")),
                (kind: Text(value: "why"), visible_if: "refused"),
            ]),
        ]"#,
    );
    asks(ASKS, &own).expect("drawn by the look");
    let first = ASKS.replace(r#", start: "five""#, "");
    let first = asks(&first, ASKED).expect("starts on the first");
    assert_eq!(first.definition.inputs[0].start(), 0);
}

#[test]
fn a_definition_whose_inputs_cannot_be_is_refused() {
    for (from, to, expected) in [
        (
            r#"["one", "five", "ten"]"#,
            r#"["five"]"#,
            "expected 2 to 32",
        ),
        (r#""one", "five""#, r#""five", "five""#, "already used"),
        (r#"start: "five""#, r#"start: "six""#, "none of its options"),
        (r#"["sold_out"]"#, r#"["ten"]"#, "already used"),
        (r#""one""#, r#""One""#, "[a-z0-9_]"),
        (r#"name: "open""#, r#"name: "quantity""#, "already used"),
        (
            r#"action: "buy""#,
            r#"action: "sell""#,
            "unknown action `sell`",
        ),
        (
            r#""quantity", "price"]"#,
            r#""quantity", "cost"]"#,
            "`cost`",
        ),
        (
            r#""quantity", "price"]"#,
            r#""price", "price"]"#,
            "each once",
        ),
        (r#"["quantity", "price"]"#, "[]", "at least one"),
        (
            r#"confirms: ["#,
            r#"confirms: [(action: "buy", of: ["price"]), "#,
            "twice",
        ),
    ] {
        assert!(ASKS.contains(from), "{from}");
        let error = asks(&ASKS.replacen(from, to, 1), ASKED).expect_err(expected);
        assert!(error.contains(expected), "`{to}`: {error}");
    }
}

#[test]
fn a_look_draws_each_input_once_and_names_only_what_there_is() {
    for (from, to, expected) in [
        ("(kind: Radio(of: \"quantity\")),", "", "drawn 0 times"),
        (
            "(kind: Radio(of: \"quantity\")),",
            "(kind: Radio(of: \"quantity\")), (kind: Dropdown(of: \"quantity\")),",
            "drawn 2 times",
        ),
        ("of: \"quantity\"", "of: \"size\"", "unknown input `size`"),
        ("quantity.refused", "quantity.ready", "`quantity.ready`"),
        ("quantity.refused", "price.refused", "`price.refused`"),
        ("buy.due", "leave.due", "`leave.due`"),
        ("quantity.why", "price.why", "`price.why`"),
        (
            "Radio(of: \"quantity\")",
            "Switch(of: \"quantity\")",
            "no Switch in a mod's screen",
        ),
        (
            "Radio(of: \"quantity\")",
            "Radio(of: \"quantity\"), children: [(kind: Button(on_click: [Do(\"choose\")]), visible_if: \"chosen\")]",
            "does `choose`",
        ),
    ] {
        assert!(ASKED.contains(from), "{from}");
        let error = asks(ASKS, &ASKED.replacen(from, to, 1)).expect_err(expected);
        assert!(error.contains(expected), "`{to}`: {error}");
    }
}

/// A screen that shows offers, and commits the player to the one chosen.
const LISTS: &str = r#"(
    values: [(name: "open", kind: Flag)],
    actions: ["buy"],
    inputs: [(name: "offer", kind: Row(of: "offers"))],
    confirms: [(action: "buy", of: ["offer"])],
    lists: [(
        name: "offers",
        columns: [
            (name: "ware", kind: Item),
            (name: "price", kind: Number(min: 0, max: 9999)),
            (name: "seller", kind: Text(max_length: 64)),
        ],
        reasons: ["sold_out"],
    )],
)"#;

fn defined(definition: &str) -> Result<Screen, String> {
    let mut pack = Files::new("ns", "");
    pack.definitions.push(("ask.ron".into(), definition.into()));
    let loaded = load(&[pack]).map_err(|error| error.to_string())?;
    loaded.into_values().next().ok_or_else(|| "none".to_owned())
}

#[test]
fn a_screen_has_lists_and_asks_for_a_row_of_one() {
    let screen = defined(LISTS).expect("a list");
    let (at, input) = screen.definition.input("offer").expect("there");
    assert_eq!((at, input.start(), input.options().len()), (0, 0, 0));
    let of = "offers".to_owned();
    assert_eq!(input.kind, InputKind::Row { of });
    assert_eq!(
        screen.input_keys("ns:ask"),
        ["ns.screen.ask.offers.sold_out"]
    );
    let shown_only = LISTS
        .replace(r#"(name: "offer", kind: Row(of: "offers"))"#, "")
        .replace(r#"(action: "buy", of: ["offer"])"#, "");
    assert!(defined(&shown_only).is_ok(), "nothing to be chosen in it");
}

/// A look for [`LISTS`], with all that a row may show.
const LISTED: &str = r#"(root: (kind: Panel, children: [
    (kind: Scroll, layout: (height: Px(120)), children: [
        (kind: List(of: "offers"), children: [
            (kind: Button(on_click: [Do("choose"), Show("details")]), children: [
                (kind: Icon(of: "ware"), layout: (width: Px(16), height: Px(16))),
                (kind: Text(value: "ware.name")),
                (kind: Text(value: "price")),
                (kind: Text(value: "seller"), visible_if: "open"),
                (kind: Text(value: "why"), visible_if: "refused"),
                (kind: Panel, visible_if: "chosen"),
            ]),
        ]),
    ]),
    (kind: Text(text: "ns.loading"), visible_if: "offers.loading"),
    (kind: Text(text: "ns.none"), visible_if: "offers.empty"),
    (kind: Text(value: "offer.why"), visible_if: "offer.refused"),
    (name: "details", kind: Panel, visible: false),
    (kind: Button(on_click: [Action("buy")])),
]))"#;

#[test]
fn a_look_draws_the_rows_of_a_list() {
    asks(LISTS, LISTED).expect("rows");
    let grid = LISTED.replace(
        r#"(kind: List(of: "offers"),"#,
        r#"(kind: List(of: "offers"), layout: (direction: Row),"#,
    );
    asks(LISTS, &grid).expect("side by side");
}

/// A sentence of a row takes its columns, an item too; one outside it the values of the screen.
#[test]
fn a_sentence_names_what_is_put_in_it() {
    let price = r#"Text(value: "price")"#;
    let with = |names: &str| {
        let sentence = format!(r#"Text(text: "ns.sale", with: [{names}])"#);
        asks(LISTS, &LISTED.replacen(price, &sentence, 1))
    };
    with(r#""ware", "price", "seller""#).expect("columns");
    for (names, expected) in [
        (r#""open""#, "`open` is not a text"),
        (r#""gone""#, "`gone`"),
    ] {
        let error = with(names).expect_err(names);
        assert!(error.contains(expected), "{error}");
    }
    let loading = r#"text: "ns.loading""#;
    let outside = LISTED.replacen(loading, &format!(r#"{loading}, with: ["price"]"#), 1);
    let error = asks(LISTS, &outside).expect_err("no row there");
    assert!(error.contains("`price`"), "{error}");
}

#[test]
fn a_look_of_a_list_names_only_what_there_is() {
    let scroll = r#"Scroll, layout: (height: Px(120))"#;
    let picture = r#"Icon(of: "ware")"#;
    let button = r#"[Do("choose"), Show("details")]"#;
    for (from, to, expected) in [
        (r#"List(of: "offers")"#, "Panel", "drawn 0 times"),
        (r#"of: "offers""#, r#"of: "wares""#, "unknown list `wares`"),
        (scroll, "Panel", "goes in a Scroll"),
        (scroll, "Scroll", "needs a `height`"),
        (
            r#"(kind: List(of: "offers"),"#,
            r#"(kind: Scroll, layout: (grow: true)), (kind: List(of: "offers"),"#,
            "a Scroll in a Scroll",
        ),
        // What a row has no use for: there are as many as rows.
        (
            r#"(kind: Panel, visible_if: "chosen")"#,
            r#"(kind: Panel, name: "mark")"#,
            "neither `name`",
        ),
        (
            r#"(kind: Panel, visible_if: "chosen")"#,
            r#"(kind: Panel, visible: false)"#,
            "neither `name`",
        ),
        (
            r#"(kind: Panel, visible_if: "chosen")"#,
            r#"(kind: Slot(group: "bag", index: 0))"#,
            "no Slot in a row",
        ),
        (
            r#"(kind: Panel, visible_if: "chosen")"#,
            r#"(kind: List(of: "offers"))"#,
            "no List in a row",
        ),
        // Columns, each shown as what it is.
        (picture, r#"Icon(of: "price")"#, "columns that are items"),
        (picture, "Icon()", "columns that are items"),
        (picture, r#"Icon(of: "ware", blinks_s: 3)"#, "`blinks_s`"),
        (
            r#"value: "price""#,
            r#"value: "ware""#,
            "not a text or a number",
        ),
        (
            r#"value: "ware.name""#,
            r#"value: "price.name""#,
            "`price.name`",
        ),
        (
            r#"visible_if: "open""#,
            r#"visible_if: "price""#,
            "not a flag",
        ),
        // A row is chosen, and what is done with it is beside the list.
        (button, r#"[Action("buy")]"#, "beside the list"),
        (button, r#"[Do("drop")]"#, "unknown menu action `drop`"),
        (button, r#"[Show("details")]"#, "does `choose`"),
        // Outside it, nothing says which row.
        (r#""offers.empty""#, r#""chosen""#, "`chosen`"),
        (r#""offers.empty""#, r#""offers.none""#, "`offers.none`"),
        (r#""offers.empty""#, r#""offer.empty""#, "`offer.empty`"),
        (r#"value: "offer.why""#, r#"value: "price""#, "`price`"),
        (
            r#"value: "offer.why""#,
            r#"value: "offer.choice""#,
            "`offer.choice`",
        ),
    ] {
        assert!(LISTED.contains(from), "{from}");
        let error = asks(LISTS, &LISTED.replacen(from, to, 1)).expect_err(expected);
        assert!(error.contains(expected), "`{to}`: {error}");
    }
    let twice = LISTED.replace(
        "(name: \"details\"",
        r#"(kind: Scroll, layout: (grow: true), children: [(kind: List(of: "offers"))]), (name: "details""#,
    );
    let error = asks(LISTS, &twice).expect_err("twice");
    assert!(error.contains("drawn 2 times"), "{error}");
}

/// [`LISTS`], with what the player may look for in it and put it in the order of.
fn arranged() -> String {
    LISTS.replacen(
        r#"reasons: ["sold_out"],"#,
        r#"reasons: ["sold_out"], search: ["ware", "seller"], orders: ["price", "ware", "seller"],"#,
        1,
    )
}

/// [`LISTED`], with all that goes with a search and an order.
fn arranged_look() -> String {
    LISTED.replacen(
        r#"(name: "details""#,
        r#"(kind: TextField(of: "offers.search", hint: "ns.hint"), layout: (width: Px(80), padding: 2)),
    (kind: Cycler(of: "offers.order")),
    (kind: Button(on_click: [Do("offers.clear")])),
    (kind: Button(on_click: [Do("offers.reverse")]), children: [
        (kind: Panel, visible_if: "offers.reversed"),
    ]),
    (kind: Text(value: "offers.found"), visible_if: "offers.searching"),
    (kind: Text(text: "ns.no_match"), visible_if: "offers.no_match"),
    (name: "details""#,
        1,
    )
}

#[test]
fn a_list_may_be_searched_and_put_in_order() {
    let screen = defined(&arranged()).expect("columns");
    let word = |word: &str| format!("ns.screen.ask.offers.{word}");
    assert_eq!(
        screen.input_keys("ns:ask"),
        [
            "sold_out",
            "order.given",
            "order.price",
            "order.ware",
            "order.seller"
        ]
        .map(word)
    );
    let definition = &screen.definition;
    assert!(
        definition
            .searched("offers.search")
            .is_some_and(|(at, _)| at == 0)
    );
    assert!(definition.ordered("offers.order").is_some());
    for name in [
        "offers",
        "offers.order",
        "search",
        ".search",
        "wares.search",
    ] {
        assert!(definition.searched(name).is_none(), "{name}");
    }
    asks(&arranged(), &arranged_look()).expect("the kit's");
    for kind in ["Dropdown", "Radio"] {
        let look = arranged_look().replace("Cycler(", &format!("{kind}("));
        asks(&arranged(), &look).expect(kind);
    }
    // None has to be drawn.
    asks(&arranged(), LISTED).expect("as before");
}

#[test]
fn a_search_and_an_order_are_of_columns() {
    let search = r#"search: ["ware", "seller"]"#;
    let orders = r#"orders: ["price", "ware", "seller"]"#;
    for (from, to, expected) in [
        (search, r#"search: ["price"]"#, "neither a text nor an item"),
        (search, r#"search: ["wares"]"#, "unknown column `wares`"),
        (search, r#"search: ["ware", "ware"]"#, "there twice"),
        (orders, r#"orders: ["wares"]"#, "unknown column `wares`"),
        (orders, r#"orders: ["price", "price"]"#, "there twice"),
    ] {
        let error = defined(&arranged().replacen(from, to, 1)).expect_err(expected);
        assert!(error.contains(expected), "`{to}`: {error}");
    }
    let given = arranged()
        .replace(r#"name: "price""#, r#"name: "given""#)
        .replace(r#"["price", "#, r#"["given", "#);
    let error = defined(&given).expect_err("its word is another's");
    assert!(error.contains("a column called `given`"), "{error}");
}

#[test]
fn a_look_searches_only_what_the_definition_says() {
    let (definition, look) = (arranged(), arranged_look());
    // Without them in the definition, nothing of them in the look.
    let error = asks(LISTS, &look).expect_err("none");
    for expected in [
        "unknown search `offers.search`",
        "unknown order `offers.order`",
        "`offers.clear`",
        "`offers.reverse`",
        "`offers.reversed`",
        "`offers.found`",
        "`offers.searching`",
        "`offers.no_match`",
    ] {
        assert!(error.contains(expected), "{expected}: {error}");
    }
    let field = r#"(kind: TextField(of: "offers.search", hint: "ns.hint"), layout: (width: Px(80), padding: 2)),"#;
    let cycler = r#"(kind: Cycler(of: "offers.order")),"#;
    for (from, to, expected) in [
        (
            field,
            format!("{field}{field}"),
            "search of `offers` is drawn 2 times",
        ),
        (
            cycler,
            format!(r#"{cycler}(kind: Radio(of: "offers.order")),"#),
            "order of `offers` is drawn 2 times",
        ),
        (
            cycler,
            r#"(kind: Cycler(of: "offer")),"#.to_owned(),
            "unknown order `offer`",
        ),
        (
            cycler,
            r#"(kind: Cycler(of: "offers.order"), enabled_if: "open"),"#.to_owned(),
            "no `enabled_if`",
        ),
        // In a row, a button chooses it.
        (
            r#"Do("choose"), Show"#,
            r#"Do("offers.clear"), Do("choose"), Show"#.to_owned(),
            "unknown menu action `offers.clear`",
        ),
    ] {
        assert!(look.contains(from), "{from}");
        let error = asks(&definition, &look.replacen(from, &to, 1)).expect_err(expected);
        assert!(error.contains(expected), "`{to}`: {error}");
    }
}

/// A list nobody chooses in: its rows are read, and have no button for it.
#[test]
fn rows_may_only_be_read() {
    let read_only = LISTS
        .replace(r#"(name: "offer", kind: Row(of: "offers"))"#, "")
        .replace(r#"(action: "buy", of: ["offer"])"#, "");
    let error = asks(&read_only, LISTED).expect_err("no input");
    assert!(error.contains("no input is a `Row`"), "{error}");
    let look = LISTED.replace(r#"Do("choose"), "#, "").replace(
        r#"(kind: Text(value: "offer.why"), visible_if: "offer.refused"),"#,
        "",
    );
    asks(&read_only, &look).expect("read only");
}

#[test]
fn a_definition_whose_lists_cannot_be_is_refused() {
    let columns = |count: usize| {
        let each = (0..count).map(|at| format!(r#"(name: "c{at}", kind: Flag),"#));
        format!(
            r#"lists: [(name: "more", columns: [{}]), ("#,
            each.collect::<String>()
        )
    };
    let lists = |count: usize| {
        let each = (0..count)
            .map(|at| format!(r#"(name: "l{at}", columns: [(name: "c", kind: Flag)]), "#));
        format!("lists: [{}(", each.collect::<String>())
    };
    let first = "lists: [(";
    assert!(defined(&LISTS.replacen(first, &columns(MAX_LIST_COLUMNS), 1)).is_ok());
    assert!(defined(&LISTS.replacen(first, &lists(MAX_SCREEN_LISTS - 1), 1)).is_ok());
    for (from, to, expected) in [
        (first, columns(0).as_str(), "expected 1 to 8"),
        (
            first,
            columns(MAX_LIST_COLUMNS + 1).as_str(),
            "expected 1 to 8",
        ),
        (first, lists(MAX_SCREEN_LISTS).as_str(), "at most 4"),
        (r#"name: "price""#, r#"name: "ware""#, "already used"),
        (r#"name: "price""#, r#"name: "Price""#, "[a-z0-9_]"),
        // Names that a row has already.
        (r#"name: "price""#, r#"name: "why""#, "its own `why`"),
        (r#"name: "price""#, r#"name: "chosen""#, "its own `chosen`"),
        (r#"name: "price""#, r#"name: "id""#, "its own `id`"),
        ("max: 9999", "max: 0", "min below max"),
        ("max_length: 64", "max_length: 65", "1 to 64"),
        (r#""sold_out""#, r#""sold_out", "sold_out""#, "already used"),
        // The list, an input and a value go by their names in the same places.
        (r#"name: "offers""#, r#"name: "open""#, "already used"),
        (r#"name: "offers""#, r#"name: "offer""#, "already used"),
        (r#"of: "offers""#, r#"of: "wares""#, "unknown list `wares`"),
        (
            r#"Row(of: "offers")"#,
            r#"Row(of: "offers"), reasons: ["sold_out"]"#,
            "go in the list",
        ),
        (
            r#"inputs: ["#,
            r#"inputs: [(name: "other", kind: Row(of: "offers")), "#,
            "at most 1",
        ),
        (r#"of: ["offer"]"#, r#"of: ["offers"]"#, "`offers`"),
    ] {
        assert!(LISTS.contains(from), "{from}");
        let error = defined(&LISTS.replacen(from, to, 1)).expect_err(expected);
        assert!(error.contains(expected), "`{to}`: {error}");
    }
}
