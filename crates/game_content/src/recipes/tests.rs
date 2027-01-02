use std::collections::BTreeSet;

use super::*;
use crate::LoadError;
use crate::blocks::{LoadedPacks, PackSource, load_packs};
use crate::pack::parse_manifest;
use crate::pack_rules::{ItemTagSource, load_item_tags};
use crate::test_support::{
    ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, shipped, shipped_recipes,
};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;

/// What the pack `m` has beside its recipes: `a` to `e`, of which `d` wears, and a tag of two of them.
const ITEMS: [(&str, &str); 5] = [
    ("a.ron", r#"(tags: ["m:ab"])"#),
    ("b.ron", r#"(tags: ["m:ab"])"#),
    ("c.ron", "(stack: (max: 4))"),
    ("d.ron", "(durability: (max: 10))"),
    ("e.ron", "()"),
];
const TAGS: [(&str, &str); 2] = [("ab.ron", "()"), ("none.ron", "()")];

fn content() -> LoadedPacks {
    content_of(&ITEMS)
}

fn content_of(items: &[(&str, &str)]) -> LoadedPacks {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES[..],
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    };
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[],
        item_files: items,
        item_change_files: &[],
        ..engine
    };
    load_packs(&[engine, pack]).unwrap()
}

/// The recipes of the pack `m`, that has the kinds `m:hand` and `m:bench`; or every error, one a line.
fn load(recipes: &[(&str, &str)]) -> Result<RecipeTable, String> {
    load_on(&content(), recipes)
}

fn load_on(loaded: &LoadedPacks, recipes: &[(&str, &str)]) -> Result<RecipeTable, String> {
    let manifest = parse_manifest(MANIFEST).unwrap();
    let tags = ItemTagSource {
        dir: "content/m",
        manifest: &manifest,
        files: &TAGS,
    };
    let tags = load_item_tags(&[tags], loaded).unwrap();
    let source = RecipeSource {
        dir: "content/m",
        manifest: &manifest,
        recipes,
        kinds: &[("hand.ron", "()"), ("bench.ron", r#"(icon: "m:e")"#)],
    };
    load_recipes(&[source], loaded, &tags).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

/// As [`load`], with `d` whose file is `item`.
fn load_with(item: &str, recipes: &[(&str, &str)]) -> Result<RecipeTable, String> {
    let mut items = ITEMS;
    items[3].1 = item;
    load_on(&content_of(&items), recipes)
}

/// What mends an item is a recipe as any other: found, laid with a worn one alone, and replaced.
#[test]
fn what_mends_an_item_is_a_recipe() {
    let item = r##"(durability: (max: 10, mends: [
        (with: "#m:ab", percent: 25, at: ["m:hand"]),
        (with: "m:d", percent: 100, at: ["m:bench"]),
    ]))"##;
    let recipes = load_with(item, &[]).unwrap();
    let names: Vec<&str> = recipes
        .recipes()
        .iter()
        .map(|one| one.name.as_str())
        .collect();
    assert_eq!(names, ["m:d_mended", "m:d_mended_2"]);
    let mended = &recipes.recipes()[0];
    assert_eq!(mended.group.as_deref(), Some("mending"));
    assert_eq!(mended.at, [recipes.kind("m:hand").unwrap()]);
    let one = &mended.ingredients[0];
    assert_eq!((one.keeps_data, one.mends), (true, 25));

    // Two and a half of ten are three; never below none; one that lost more than there is has them all lost.
    assert_eq!(
        [0, 2, 7, 10, 40].map(|wear| one.hands_on(wear, Some(10))),
        [0, 0, 4, 7, 7]
    );

    let items = content().items;
    let laid = |name: &str, worn| {
        let item = items.id_of(name).unwrap();
        let uses = items.get(item).unwrap().uses();
        Some(Laid {
            item,
            count: 1,
            uses,
            worn,
        })
    };
    let fits = |worn| {
        let places = [laid("m:b", false), laid("m:d", worn)];
        let grid = Grid {
            columns: 2,
            places: &places,
        };
        mended.fits(grid).map(|fit| fit.times)
    };
    assert_eq!(fits(true), Some(1));
    assert_eq!(fits(false), None, "there is nothing to mend");
    // Two of the same: the one that is worn is mended, wherever it lies.
    for (first, second, kept) in [(false, true, 1), (true, false, 0), (true, true, 0)] {
        let places = [laid("m:d", first), laid("m:d", second)];
        let grid = Grid {
            columns: 2,
            places: &places,
        };
        let fit = recipes.recipes()[1].fits(grid).unwrap();
        assert!(fit.taken.contains(&(kept, 0)), "{first} {second}: {fit:?}");
    }

    let gone = load_with(item, &[("no.ron", r#"(replaces: ["m:d_mended"])"#)]).unwrap();
    assert_eq!(gone.recipes().len(), 1);
}

#[test]
fn what_mends_nothing_is_told_with_the_item() {
    let mends = |with: &str, at: &str| {
        format!(r##"(durability: (max: 10, mends: [(with: "{with}", percent: 25, at: [{at}])]))"##)
    };
    for (item, expected) in [
        (
            mends("m:gone", "\"m:hand\""),
            "no loaded pack has the item `m:gone`",
        ),
        (mends("m:a", "\"m:away\""), "the kind of place `m:away`"),
        (mends("m:a", ""), "no place it is made in"),
    ] {
        let told = load_with(&item, &[]).unwrap_err();
        assert!(
            told.contains(expected) && told.contains("items/d.ron"),
            "{told}"
        );
    }
    let file = hand(r#"takes: [(item: "m:a")], gives: [(item: "m:e")]"#);
    let told = load_with(&mends("m:a", "\"m:hand\""), &[("d_mended.ron", &file)]).unwrap_err();
    assert!(told.contains("which has a file"), "{told}");
    // Written by hand, it is for one that hands on its wear.
    for wrong in ["mends: 25", "keeps_data: true, mends: 101"] {
        let file = hand(&format!(
            r#"takes: [(item: "m:d", {wrong}), (item: "m:a")], gives: [(item: "m:d")]"#
        ));
        assert!(
            load(&[("one.ron", &file)])
                .unwrap_err()
                .contains("`mends` is 1 to 100")
        );
    }
}

/// Recipes of every sort on the first items of `items`, for the snapshot's tests.
pub(crate) fn sample(items: &ItemRegistry) -> RecipeTable {
    let one = |items: &[u16]| Ingredient {
        items: items.iter().copied().map(ItemTypeId).collect(),
        count: 1,
        wears: 0,
        leaves: None,
        keeps_data: false,
        mends: 0,
        improves: None,
    };
    let kind = |name: &str, icon| RecipeKind {
        name: name.to_owned(),
        icon,
    };
    let kinds = vec![kind("a:bench", Some(ItemTypeId(2))), kind("a:hand", None)];
    let shaped = Recipe {
        name: "a:shaped".to_owned(),
        at: vec![0, 1],
        ingredients: vec![
            one(&[0, 1, 200]),
            Ingredient {
                leaves: Some(ItemTypeId(4)),
                ..one(&[3])
            },
        ],
        shape: Some(RecipeShape {
            columns: 2,
            places: vec![1, 1, 0, 2],
            mirrored: true,
        }),
        gives: vec![(ItemTypeId(5), 1), (ItemTypeId(6), 1)],
        group: Some("tools".to_owned()),
        takes_ms: None,
        chances: Vec::new(),
    };
    let loose = Recipe {
        name: "a:loose".to_owned(),
        at: vec![1],
        ingredients: vec![one(&[1]), one(&[2])],
        shape: None,
        gives: vec![(ItemTypeId(0), 1)],
        group: None,
        takes_ms: None,
        chances: Vec::new(),
    };
    RecipeTable::new(kinds, vec![loose, shaped], items).unwrap()
}

/// A recipe of the hand, of `rest`.
fn hand(rest: &str) -> String {
    format!("(at: [\"m:hand\"], {rest})")
}

/// Places row by row: a letter for one of its item, a space for none.
fn grid(rows: &[&str], items: &ItemRegistry) -> (usize, Vec<Option<Laid>>) {
    let laid = |letter: char| {
        let item = items.id_of(&format!("m:{letter}"))?;
        let uses = items.get(item)?.uses();
        Some(Laid {
            item,
            count: 1,
            uses,
            worn: false,
        })
    };
    let places = rows.iter().flat_map(|row| row.chars()).map(laid);
    (rows[0].len(), places.collect())
}

/// The name of what `rows` make in the hand, and how many times.
fn made(recipes: &RecipeTable, rows: &[&str]) -> Option<(String, u16)> {
    let items = content().items;
    let (columns, places) = grid(rows, &items);
    let grid = Grid {
        columns,
        places: &places,
    };
    let hand = recipes.kind("m:hand").unwrap();
    let (number, fit) = recipes.made_in(&[hand], grid, |_, _| true)?;
    let filled = places.iter().filter(|place| place.is_some()).count();
    assert_eq!(fit.taken.len(), filled);
    Some((recipes.get(number)?.name.clone(), fit.times))
}

#[test]
fn a_shape_fits_anywhere_and_mirrored() {
    let text = hand(
        r#"pattern: ["AA ", "  C", "   "], keys: { "A": (item: "m:a"), "C": (item: "m:c") },
        gives: [(item: "m:e", count: 3)]"#,
    );
    let recipes = load(&[("one.ron", &text)]).unwrap();
    let recipe = &recipes.recipes()[0];
    // The empty row is cut.
    let shape = recipe.shape.as_ref().unwrap();
    assert_eq!((shape.columns, shape.rows()), (3, 2));
    let found = Some(("m:one".to_owned(), 1));
    assert_eq!(made(&recipes, &["aa ", "  c", "   "]), found);
    assert_eq!(made(&recipes, &["   ", " aa", "c  "]), found);
    assert_eq!(made(&recipes, &["    ", "    ", " aa ", "   c"]), found);
    for other in [
        &["aa ", "  c", "b  "][..],
        &["aa ", "   ", "  c"],
        &["  c", "aa ", "   "],
        &["ab ", "  c", "   "],
        &["aa", "  "],
        &["   ", "   ", "   "],
    ] {
        assert_eq!(made(&recipes, other), None, "{other:?}");
    }

    let text = text.replace("pattern", "mirrored: false, pattern");
    let recipes = load(&[("one.ron", &text)]).unwrap();
    assert_eq!(made(&recipes, &["aa ", "  c", "   "]), found);
    assert_eq!(made(&recipes, &[" aa", "c  ", "   "]), None);
}

/// Of a tag's items and one of them, each has its place whatever the order they are laid in.
#[test]
fn any_order_gives_each_its_place() {
    let text = hand(r##"takes: [(item: "#m:ab"), (item: "m:a")], gives: [(item: "m:e")]"##);
    let recipes = load(&[("one.ron", &text)]).unwrap();
    let found = Some(("m:one".to_owned(), 1));
    for fits in [["ab", "  "], ["ba", "  "], ["a ", " b"], ["a ", "a "]] {
        assert_eq!(made(&recipes, &fits), found, "{fits:?}");
    }
    for other in [["bb", "  "], ["a ", "  "], ["ab", "a "], ["ac", "  "]] {
        assert_eq!(made(&recipes, &other), None, "{other:?}");
    }
}

#[test]
fn how_many_times_is_what_the_least_allows() {
    let text = hand(
        r#"takes: [(item: "m:a", count: 2), (item: "m:d", wears: 3)], gives: [(item: "m:e")]"#,
    );
    let recipes = load(&[("one.ron", &text)]).unwrap();
    let items = content().items;
    let times = |count: u16, uses: u16| {
        let laid = |name: &str, count, uses| Laid {
            item: items.id_of(name).unwrap(),
            count,
            uses,
            worn: false,
        };
        let places = [
            Some(laid("m:d", 1, Some(uses))),
            Some(laid("m:a", count, None)),
        ];
        let grid = Grid {
            columns: 2,
            places: &places,
        };
        Some(recipes.recipes()[0].fits(grid)?.times)
    };
    assert_eq!(times(99, 9), Some(3));
    // The last use serves, though less is left than it takes.
    assert_eq!(times(99, 10), Some(4));
    assert_eq!(times(99, 1), Some(1));
    assert_eq!(times(5, 9), Some(2));
    assert_eq!(times(1, 9), None);
    assert_eq!(times(99, 0), None);
}

/// One with a shape first, then the one that accepts fewer items, then by name; only of the place asked.
#[test]
fn of_several_the_most_precise_is_made() {
    let recipe = |takes: &str| hand(&format!("{takes}, gives: [(item: \"m:e\")]"));
    let loose = recipe(r#"takes: [(item: "m:a")]"#);
    let tag = recipe(r##"pattern: ["A"], keys: { "A": (item: "#m:ab") }"##);
    let item = recipe(r#"pattern: ["A"], keys: { "A": (item: "m:a") }"#);
    let bench = item.replace("m:hand", "m:bench");
    let all = [
        ("a_loose.ron", loose.as_str()),
        ("b_bench.ron", &bench),
        ("c_tag.ron", &tag),
        ("d_item.ron", &item),
        ("e_item.ron", &item),
    ];
    let name = |files: &[(&str, &str)]| made(&load(files).unwrap(), &["a"]).unwrap().0;
    assert_eq!(name(&all), "m:d_item");
    assert_eq!(name(&all[..3]), "m:c_tag");
    assert_eq!(name(&all[..2]), "m:a_loose");
}

#[test]
fn a_recipe_takes_the_place_of_others() {
    let one = hand(r#"takes: [(item: "m:a")], gives: [(item: "m:e")]"#);
    let two = one.replace("(at", r#"(replaces: ["m:one"], at"#);
    let names = |files: &[(&str, &str)]| {
        let recipes = load(files)?;
        let names = recipes.recipes().iter().map(|recipe| recipe.name.clone());
        Ok::<_, String>(names.collect::<Vec<_>>())
    };
    assert_eq!(
        names(&[("one.ron", &one), ("two.ron", &two)]).unwrap(),
        ["m:two"]
    );
    let gone = r#"(replaces: ["m:one"])"#;
    assert!(
        names(&[("one.ron", &one), ("two.ron", gone)])
            .unwrap()
            .is_empty()
    );
    let error = names(&[("two.ron", gone)]).unwrap_err();
    assert!(error.contains("has the recipe `m:one`"), "{error}");
}

#[test]
fn what_cannot_be_is_told_at_its_file() {
    let gives = r#"gives: [(item: "m:e")]"#;
    let takes = r#"takes: [(item: "m:a")]"#;
    let both = |rest: &str| hand(&format!("{rest}, {gives}"));
    let letters: String = ('\u{4e00}'..='\u{4f2b}')
        .map(|letter| format!(r#""{letter}": (item: "m:a"), "#))
        .collect();
    let cases = [
        (format!("({takes}, {gives})"), "no place it is made in"),
        (
            format!("(at: [\"m:x\"], {takes}, {gives})"),
            "kind of place `m:x`",
        ),
        (
            format!("(at: [\"m:hand\", \"m:hand\"], {takes}, {gives})"),
            "twice",
        ),
        (hand(gives), "or else `takes`"),
        (hand(takes), "gives nothing"),
        (
            both(&format!(
                r#"{takes}, pattern: ["A"], keys: {{ "A": (item: "m:a") }}"#
            )),
            "or else `takes`",
        ),
        (both(r#"takes: [(item: "m:x")]"#), "the item `m:x`"),
        (both(r#"takes: [(item: "other:x")]"#), "does not depend on"),
        (both(r##"takes: [(item: "#m:x")]"##), "the tag `m:x`"),
        (both(r##"takes: [(item: "#m:none")]"##), "holds no item"),
        (both(r#"takes: [(item: "m:a", count: 0)]"#), "`count`"),
        (both(r#"takes: [(item: "m:a", wears: 1)]"#), "`durability`"),
        (
            both(r#"takes: [(item: "m:d", wears: 1, leaves: "m:a")]"#),
            "leaves nothing else",
        ),
        (
            both(r#"takes: [(item: "m:a", leaves: "m:x")]"#),
            "the item `m:x`",
        ),
        (
            both(r#"takes: [(item: "m:a", keeps_data: true), (item: "m:b", keeps_data: true)]"#),
            "`keeps_data`",
        ),
        (
            both(r#"pattern: ["AA"], keys: { "A": (item: "m:a", keeps_data: true) }"#),
            "`keeps_data`",
        ),
        (
            both(r#"pattern: ["AB"], keys: { "A": (item: "m:a") }"#),
            "`B`, which `keys` does not",
        ),
        (
            both(r#"pattern: ["A"], keys: { "A": (item: "m:a"), "B": (item: "m:b") }"#),
            "nowhere in `pattern`",
        ),
        (
            both(r#"pattern: ["A", "AA"], keys: { "A": (item: "m:a") }"#),
            "as long as each other",
        ),
        (
            both(r#"pattern: ["A"], keys: { "AB": (item: "m:a") }"#),
            "not one letter",
        ),
        (
            both(&format!(
                r#"pattern: ["\u{{4e00}}"], keys: {{ {letters} }}"#
            )),
            "more than 81 letters",
        ),
        (both(r#"pattern: [" "], keys: {}"#), "is empty"),
        (
            both(r#"pattern: ["AAAAAAAAAA"], keys: { "A": (item: "m:a") }"#),
            "larger than 9 by 9",
        ),
        (
            hand(&format!(r#"{takes}, gives: [(item: "m:c", count: 5)]"#)),
            "more than one stack",
        ),
        (
            hand(&format!(r#"{takes}, gives: [(item: "m:c", chance: 500)]"#)),
            "the first thing given always is",
        ),
        (
            hand(&format!(
                r#"{takes}, gives: [(item: "m:c"), (item: "m:b", chance: 1001)]"#
            )),
            "`chance: 1001`",
        ),
        (both(&format!("{takes}, takes_s: 0.01")), "0.05"),
        (both(&format!(r#"{takes}, group: "No""#)), "`group`"),
        (both(&format!("{takes}, takse: []")), "takse"),
    ];
    for (text, told) in cases {
        let error = load(&[("one.ron", &text)]).unwrap_err();
        assert!(error.contains(told), "{text}\n{error}");
        assert!(
            error.contains("content/m/crafting/recipes/one.ron"),
            "{error}"
        );
    }
    let error = load(&[("No.ron", "()")]).unwrap_err();
    assert!(error.contains("No.ron"), "{error}");
}

/// What only the server reads: how long a recipe takes, and how often it gives what comes after the first.
#[test]
fn a_recipe_says_its_time_and_its_chances() {
    let timed = hand(
        r#"takes: [(item: "m:a")], takes_s: 2.5,
        gives: [(item: "m:e"), (item: "m:b", count: 2, chance: 250)]"#,
    );
    let plain = hand(r#"takes: [(item: "m:b")], gives: [(item: "m:e"), (item: "m:a")]"#);
    let recipes = load(&[("plain.ron", &plain), ("timed.ron", &timed)]).unwrap();
    let [plain, timed] = recipes.recipes() else {
        panic!("two recipes");
    };
    assert_eq!((plain.takes_ms, &plain.chances), (None, &Vec::new()));
    assert_eq!((plain.chance(0), plain.chance(1)), (ALWAYS, ALWAYS));
    assert_eq!(timed.takes_ms, Some(2_500));
    assert_eq!((timed.chance(0), timed.chance(1)), (ALWAYS, 250));
}

/// Of the recipes named alone, the one a grid of their kinds would make.
#[test]
fn the_recipes_named_are_looked_at_alone() {
    let text = hand(r#"takes: [(item: "m:a")], gives: [(item: "m:e")]"#);
    let recipes = load(&[("one.ron", &text), ("two.ron", &text)]).unwrap();
    let places = [Some(Laid {
        item: content().items.id_of("m:a").unwrap(),
        count: 1,
        uses: None,
        worn: false,
    })];
    let grid = Grid {
        columns: 1,
        places: &places,
    };
    let made = |numbers: &[u16]| {
        let made = recipes.made_among(numbers, grid, |_, _| true);
        made.map(|(number, _)| number)
    };
    assert_eq!(made(&[0, 1]), Some(0));
    assert_eq!(made(&[1]), Some(1));
    assert_eq!(made(&[]), None);
    assert_eq!(made(&[7]), None);
}

/// What may be made goes before what may not, whatever its shape; where none may be, the one that would be is told.
#[test]
fn the_recipe_that_may_be_made_goes_first() {
    let shaped = hand(r#"pattern: ["A"], keys: { "A": (item: "m:a") }, gives: [(item: "m:e")]"#);
    let loose = hand(r#"takes: [(item: "m:a")], gives: [(item: "m:c")]"#);
    let recipes = load(&[("loose.ron", &loose), ("shaped.ron", &shaped)]).unwrap();
    let number = |name| {
        let named = (recipes.recipes().iter()).position(|recipe| recipe.name == name);
        u16::try_from(named.unwrap()).unwrap()
    };
    let (loose, shaped) = (number("m:loose"), number("m:shaped"));
    let places = [Some(Laid {
        item: content().items.id_of("m:a").unwrap(),
        count: 1,
        uses: None,
        worn: false,
    })];
    let grid = Grid {
        columns: 1,
        places: &places,
    };
    for (refused, expected) in [
        (&[][..], shaped),
        (&["m:shaped"], loose),
        (&["m:loose"], shaped),
        (&["m:loose", "m:shaped"], shaped),
    ] {
        let may = |recipe: &Recipe, _: &Fit| !refused.contains(&recipe.name.as_str());
        let here = recipes.made_in(&recipes.recipes()[0].at, grid, may);
        assert_eq!(
            here.map(|(number, _)| number),
            Some(expected),
            "{refused:?}"
        );
        let among = recipes.made_among(&[loose, shaped], grid, may);
        assert_eq!(among.map(|(number, _)| number), Some(expected));
    }
}

/// A recipe is made nowhere when no grid is one of its places, or none is large enough.
#[test]
fn a_recipe_no_grid_makes_is_found() {
    use crate::screens::{Accepts, ScreenDef, ScreenDefs, SlotGroup, SlotHolder};
    let gives = r#"gives: [(item: "m:e")]"#;
    let wide = hand(&format!(
        r#"pattern: ["AAA"], keys: {{ "A": (item: "m:a") }}, {gives}"#
    ));
    let small = hand(&format!(
        r#"pattern: ["A"], keys: {{ "A": (item: "m:a") }}, {gives}"#
    ));
    let bench = small.replace("m:hand", "m:bench");
    let recipes = load(&[
        ("bench.ron", &bench),
        ("small.ron", &small),
        ("wide.ron", &wide),
    ]);
    let recipes = recipes.unwrap();
    let grid = SlotGroup {
        name: "grid".to_owned(),
        count: 4,
        from: SlotHolder::Grid,
        columns: 2,
        makes: vec!["m:hand".to_owned(), "m:gone".to_owned()],
        accepts: Accepts::default(),
        slots: Vec::new(),
        worn: Vec::new(),
    };
    assert_eq!(recipes.kinds_of(&grid), [recipes.kind("m:hand").unwrap()]);
    let screen = ScreenDef {
        slots: vec![grid],
        ..ScreenDef::default()
    };
    let screens = ScreenDefs::new([("m:hand".to_owned(), screen)].into());
    assert_eq!(recipes.made_nowhere(&screens), ["m:bench", "m:wide"]);
}

/// The recipes of the survival pack load, and each is one that a grid of what it takes makes.
#[test]
fn the_shipped_recipes_load_and_are_made() {
    let loaded = shipped();
    let recipes = shipped_recipes();
    assert!(recipes.made_nowhere(&loaded.screens).is_empty());
    for (number, recipe) in (0..).zip(recipes.recipes()) {
        let laid = |ingredient: &Ingredient| Laid {
            item: ingredient.items[0],
            count: ingredient.count,
            uses: loaded.items.get(ingredient.items[0]).unwrap().uses(),
            worn: ingredient.mends > 0,
        };
        let (columns, places): (usize, Vec<Option<Laid>>) = match &recipe.shape {
            Some(shape) => {
                let places = shape.places.iter().map(|&laid_there| {
                    let one = usize::from(laid_there).checked_sub(1)?;
                    Some(laid(&recipe.ingredients[one]))
                });
                (usize::from(shape.columns), places.collect())
            }
            None => (
                3,
                recipe
                    .ingredients
                    .iter()
                    .map(|one| Some(laid(one)))
                    .collect(),
            ),
        };
        let grid = Grid {
            columns,
            places: &places,
        };
        let made = recipes
            .made_in(&recipe.at, grid, |_, _| true)
            .map(|(number, _)| number);
        assert_eq!(made, Some(number), "{}", recipe.name);
    }
}

/// Each rock of the survival pack is broken, cooked, dressed and cut into shapes as stone is: the same
/// recipes, places, numbers and drops, but for its name. One forgotten for one rock alone would be met
/// only by who builds with it.
#[test]
fn every_shipped_rock_is_dressed_alike() {
    let loaded = shipped();
    let table = shipped_recipes();
    let named = |id: &ItemTypeId| loaded.items.get(*id).unwrap().name.as_str();
    // Every recipe and the drops that name `rock`, with ROCK for it; stone's cobbles are `cobblestone`.
    let dressed = |rock: &str| -> BTreeMap<String, String> {
        let any = |text: &str| {
            let text = text.replace("cobblestone", "cobbled_stone");
            text.replace(rock, "ROCK")
        };
        let recipes = table.recipes().iter().map(|recipe| {
            let takes: Vec<_> = (recipe.ingredients.iter())
                .map(|one| (one.items.iter().map(named).collect::<Vec<_>>(), one.count))
                .collect();
            let gives: Vec<_> = (recipe.gives.iter())
                .map(|(id, count)| (named(id), *count))
                .collect();
            let said = format!("{:?} {takes:?} {:?} {gives:?}", recipe.at, recipe.shape);
            (any(&recipe.name), any(&said))
        });
        let drops = loaded.drops.iter().map(|(block, drops)| {
            let said = format!("{:?}", drops.gives);
            (format!("drops of {}", any(block)), any(&said))
        });
        let all = recipes.chain(drops);
        // An ore is not dressed.
        all.filter(|(name, _)| name.contains("ROCK") && !name.ends_with("_ore"))
            .collect()
    };
    let stone = dressed("stone");
    for rock in ["andesite", "diorite", "granite", "calcite", "tuff"] {
        let mine = dressed(rock);
        for (name, said) in &mine {
            assert_eq!(stone.get(name), Some(said), "{name} of {rock}");
        }
        // Its cobbles cooked and made mossy, polished, in bricks, cracked, mossy, chiseled; four
        // shapes of three of them; and what it drops.
        assert_eq!(mine.len(), 7 + 4 * 3 + 1, "{rock}: {:?}", mine.keys());
    }
}

/// Whatever country of rock one begins in, what one breaks there makes the first tools and the furnace, and mends
/// them.
#[test]
fn the_first_tools_are_made_of_any_rock() {
    let loaded = shipped();
    let table = shipped_recipes();
    let id = |name: &str| {
        let name = format!("mossholm_survival:{name}");
        loaded.items.id_of(&name).unwrap()
    };
    let cobbles = ["andesite", "diorite", "granite", "calcite", "tuff"];
    let cobbles = cobbles.map(|rock| id(&format!("cobbled_{rock}")));
    let tools = ["pickaxe", "axe", "shovel", "hoe", "sword"].map(|tool| format!("stone_{tool}"));
    let mended = tools.iter().map(|tool| format!("{tool}_mended"));
    for name in (tools.iter().cloned())
        .chain(mended)
        .chain(["furnace".to_owned()])
    {
        let name = format!("mossholm_survival:{name}");
        let recipe = table.recipes().iter().find(|recipe| recipe.name == name);
        let mut ingredients = recipe.unwrap().ingredients.iter();
        let rock = ingredients.find(|one| one.items.contains(&id("cobblestone")));
        let rock = rock.unwrap();
        assert!(cobbles.iter().all(|one| rock.items.contains(one)), "{name}");
    }
}

/// What the content report says of these recipes, all made by hand.
fn notes(recipes: &[(&str, &str)]) -> Vec<String> {
    let texts: Vec<(&str, String)> = recipes
        .iter()
        .map(|&(name, text)| (name, hand(text)))
        .collect();
    let texts: Vec<(&str, &str)> = texts
        .iter()
        .map(|(name, text)| (*name, text.as_str()))
        .collect();
    load(&texts).unwrap().rival_notes(&content().items)
}

/// Two recipes that one grid fits are told, with that grid, the one that is made and the one that is not.
#[test]
fn recipes_that_one_grid_fits_are_told() {
    // A tag against one of its items: the more precise is made, the other still is of the rest.
    let tag = r##"takes: [(item: "#m:ab", count: 2)], gives: [(item: "m:e")]"##;
    let one = r#"takes: [(item: "m:b")], gives: [(item: "m:c")]"#;
    assert_eq!(
        notes(&[("a_tag.ron", tag), ("one.ron", one)]),
        ["the grid [2 m:b] fits two recipes: `m:one` is made, `m:a_tag` is not"]
    );
    // The same twice: the second by name never is.
    assert_eq!(
        notes(&[("one.ron", one), ("two.ron", one)]),
        ["the grid [m:b] fits two recipes: `m:one` is made, `m:two` never is"]
    );
    // One side is the other's mirror.
    let left = r#"pattern: ["AB", "A "], keys: { "A": (item: "m:a"), "B": (item: "m:b") },
        gives: [(item: "m:e")]"#;
    let right = r#"pattern: ["BA", " A"], keys: { "A": (item: "m:a"), "B": (item: "m:b") },
        gives: [(item: "m:c")]"#;
    assert_eq!(
        notes(&[("left.ron", left), ("right.ron", right)]),
        ["the grid [m:a m:b / m:a -] fits two recipes: `m:left` is made, `m:right` never is"]
    );
    // A shape is made before the same things in any order, which other grids still make.
    let loose = r#"takes: [(item: "m:b"), (item: "m:a"), (item: "m:a")], gives: [(item: "m:c")]"#;
    assert_eq!(
        notes(&[("left.ron", left), ("loose.ron", loose)]),
        ["the grid [m:a m:b / m:a -] fits two recipes: `m:left` is made, `m:loose` is not"]
    );
}

/// One that improves hides no other for good: of what it can improve no more, the other is made.
#[test]
fn a_recipe_that_improves_never_hides_another() {
    let files = [("keen.ron", r#"(on: ["mossholm_survival:stone_sword"])"#)];
    let items = crate::test_support::improving(shipped(), &files).items;
    let sword = items.id_of("mossholm_survival:stone_sword").unwrap();
    let of = |name: &str, keeps_data, improves| Recipe {
        name: name.to_owned(),
        at: vec![0],
        ingredients: vec![Ingredient {
            items: vec![sword],
            count: 1,
            wears: 0,
            leaves: None,
            keeps_data,
            mends: 0,
            improves,
        }],
        shape: None,
        gives: vec![(sword, 1)],
        group: None,
        takes_ms: None,
        chances: Vec::new(),
    };
    let kind = RecipeKind {
        name: "t:here".to_owned(),
        icon: None,
    };
    for (improves, never) in [(None, true), (Some((0, None)), false)] {
        let both = vec![of("t:first", true, improves), of("t:second", false, None)];
        let recipes = RecipeTable::new(vec![kind.clone()], both, &items).unwrap();
        let rivals = recipes.rivals(&items);
        let told: Vec<_> = (rivals.iter())
            .map(|rivals| (rivals.made, rivals.lost, rivals.never))
            .collect();
        assert_eq!(told, [(0, 1, never)]);
    }
}

#[test]
fn recipes_that_no_grid_fits_both_are_not_told() {
    let one = r#"takes: [(item: "m:a"), (item: "m:b")], gives: [(item: "m:e")]"#;
    let twice = r#"takes: [(item: "m:a"), (item: "m:a")], gives: [(item: "m:c")]"#;
    let row = r#"pattern: ["AA"], keys: { "A": (item: "m:a") }, gives: [(item: "m:e")]"#;
    let column = r#"pattern: ["A", "A"], keys: { "A": (item: "m:a") }, gives: [(item: "m:c")]"#;
    assert!(notes(&[("one.ron", one), ("twice.ron", twice)]).is_empty());
    assert!(notes(&[("one.ron", one), ("row.ron", row)]).is_empty());
    assert!(notes(&[("column.ron", column), ("row.ron", row)]).is_empty());
    // Made in two places.
    let here = hand(row);
    let there = here.replace("m:hand", "m:bench");
    let apart = load(&[("here.ron", &here), ("there.ron", &there)]).unwrap();
    assert!(apart.rivals(&content().items).is_empty());
    // Those of the survival pack leave each other alone.
    assert!(shipped_recipes().rivals(&shipped().items).is_empty());
}

/// What the content report says of these recipes, each made by hand, that give back more than they take.
fn gains(recipes: &[(&str, &str)]) -> Vec<String> {
    let texts: Vec<(&str, String)> = recipes
        .iter()
        .map(|&(name, text)| (name, hand(text)))
        .collect();
    let texts: Vec<(&str, &str)> = texts
        .iter()
        .map(|(name, text)| (*name, text.as_str()))
        .collect();
    let none = BTreeSet::new();
    load(&texts).unwrap().gain_notes(&content().items, &none)
}

/// Nine for one and one for eight make one out of nothing; one for nine does not.
#[test]
fn a_loop_that_gives_more_than_it_takes_is_told() {
    let split = r#"takes: [(item: "m:a")], gives: [(item: "m:b", count: 9)]"#;
    let eight = r#"takes: [(item: "m:b", count: 8)], gives: [(item: "m:a")]"#;
    let nine = r#"takes: [(item: "m:b", count: 9)], gives: [(item: "m:a")]"#;
    assert_eq!(
        gains(&[("join.ron", eight), ("split.ron", split)]),
        ["`m:join`, then `m:split`: 1 `m:b` more than it takes"]
    );
    assert!(gains(&[("join.ron", nine), ("split.ron", split)]).is_empty());
    // The places of a shape are counted.
    let shape =
        r#"pattern: ["BBB", "BBB", "BB "], keys: { "B": (item: "m:b") }, gives: [(item: "m:a")]"#;
    assert_eq!(gains(&[("join.ron", shape), ("split.ron", split)]).len(), 1);
}

/// Each recipe is made as often as the next one needs, and a loop is told once whatever a tag lets in.
#[test]
fn a_loop_is_balanced_and_told_once() {
    let one = r#"takes: [(item: "m:a")], gives: [(item: "m:b", count: 3)]"#;
    let two = r#"takes: [(item: "m:b")], gives: [(item: "m:c")]"#;
    let three = r#"takes: [(item: "m:c", count: 2)], gives: [(item: "m:a")]"#;
    assert_eq!(
        gains(&[("one.ron", one), ("three.ron", three), ("two.ron", two)]),
        ["`m:two` 2 times, then `m:three`, then `m:one`: 1 `m:b` more than it takes"]
    );
    let any = r##"takes: [(item: "#m:ab")], gives: [(item: "m:c", count: 2)]"##;
    let back = r#"takes: [(item: "m:c")], gives: [(item: "m:a")]"#;
    assert_eq!(gains(&[("any.ron", any), ("back.ron", back)]).len(), 1);
}

/// What is only given now and then counts on average; what else is taken is the price of the gain, and a tool worn is
/// told beside it.
#[test]
fn what_a_gain_hangs_on_is_told() {
    let back = r#"takes: [(item: "m:b")], gives: [(item: "m:a")]"#;
    let chance = r#"takes: [(item: "m:a")], gives: [(item: "m:b"), (item: "m:b", chance: 500)]"#;
    assert_eq!(
        gains(&[("back.ron", back), ("chance.ron", chance)]),
        ["`m:back`, then `m:chance`: 0.5 `m:b` more than it takes on average"]
    );
    let price = r#"takes: [(item: "m:a"), (item: "m:e")], gives: [(item: "m:b", count: 2)]"#;
    assert_eq!(
        gains(&[("back.ron", back), ("price.ron", price)]),
        ["`m:back`, then `m:price`: 1 `m:b` more than it takes, for 1 `m:e`"]
    );
    let worn =
        r#"takes: [(item: "m:a"), (item: "m:d", wears: 1)], gives: [(item: "m:b", count: 2)]"#;
    assert_eq!(
        gains(&[("back.ron", back), ("worn.ron", worn)]),
        ["`m:back`, then `m:worn`: 1 `m:b` more than it takes, and it wears `m:d`"]
    );
    // What is left in the place of what was taken is given back: alone, this one is made of nothing.
    let left = r#"takes: [(item: "m:a", leaves: "m:a")], gives: [(item: "m:c")]"#;
    let over = r#"takes: [(item: "m:c")], gives: [(item: "m:a")]"#;
    let told = ["`m:left`: 1 `m:c` more than it takes"];
    assert_eq!(gains(&[("left.ron", left)]), told);
    assert_eq!(gains(&[("left.ron", left), ("over.ron", over)]), told);
}

/// The search ends however many recipes follow one another, and says that it did not see them all.
#[test]
fn too_many_chains_stop_the_search() {
    let split = hand(r#"takes: [(item: "m:a")], gives: [(item: "m:b", count: 9)]"#);
    let join = hand(r#"takes: [(item: "m:b", count: 8)], gives: [(item: "m:a")]"#);
    let recipes = load(&[("join.ron", &join), ("split.ron", &split)]).unwrap();
    let none = BTreeSet::new();
    assert!(!recipes.gains(&none).cut);
    let cut = recipes.gains_within(&none, 1);
    assert!(cut.cut && cut.found.is_empty(), "{cut:?}");
}

/// A kind of place burns when every place of it does.
#[test]
fn what_is_only_made_with_fuel_says_so() {
    let shipped = shipped();
    let recipes = shipped_recipes();
    let burning = recipes.burning_kinds(&shipped.screens, shipped.rules.works.values());
    let named: Vec<&str> = (burning.iter())
        .filter_map(|&kind| Some(recipes.kinds().get(usize::from(kind))?.name.as_str()))
        .collect();
    assert_eq!(named, ["mossholm_survival:smelting"]);
    // No loop of the survival pack gives anything for nothing.
    assert_eq!(
        recipes.gain_notes(&shipped.items, &burning),
        Vec::<String>::new()
    );
}
