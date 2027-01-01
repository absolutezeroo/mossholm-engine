//! What an update takes out of reach, on ways written by hand; then the ways of the shipped packs.

use super::*;
use crate::report::{Change, ContentReport, compare_reports};
use crate::test_support::{
    GAME_DIR, GAME_LOOT_FILES, GAME_LOOT_TAG_FILES, GAME_MANIFEST, shipped, shipped_item_tags,
    shipped_recipes,
};

fn way(by: &str, takes: &[&[&str]], gives: &[&str]) -> WayReport {
    let owned = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    WayReport {
        by: by.to_owned(),
        takes: takes.iter().map(|any| owned(any)).collect(),
        gives: owned(gives),
    }
}

fn making(ways: Vec<WayReport>) -> Making {
    let items = [
        "m:log",
        "m:other_log",
        "m:plank",
        "m:other_plank",
        "m:stick",
        "m:tool",
        "m:coin",
    ];
    Making {
        items: items.map(str::to_owned).to_vec(),
        ways,
        scripted: false,
    }
}

/// A log of the land, planks of it, sticks of any plank, a tool of planks and sticks.
fn woods() -> Vec<WayReport> {
    vec![
        way(
            "recipe `m:tool`",
            &[&["m:plank", "m:other_plank"], &["m:stick"]],
            &["m:tool"],
        ),
        way(
            "recipe `m:stick`",
            &[&["m:plank", "m:other_plank"]],
            &["m:stick"],
        ),
        way("recipe `m:plank`", &[&["m:log"]], &["m:plank"]),
        way("breaking `m:trunk`", &[&["block m:trunk"]], &["m:log"]),
        way("the land", &[], &["block m:trunk"]),
    ]
}

/// The only recipe of the planks goes: it is named, with all that was made of them. Another wood that the same tag
/// accepts brings the rest back.
#[test]
fn a_recipe_that_goes_is_told_with_what_it_led_to() {
    let old = making(woods());
    let mut ways = woods();
    ways.remove(2);
    let cut = making(ways.clone());
    assert_eq!(
        lost(&old, &cut),
        [Lost {
            name: "m:plank".to_owned(),
            because: "it came by recipe `m:plank`, which is gone".to_owned(),
            with: vec!["m:stick".to_owned(), "m:tool".to_owned()],
        }]
    );
    ways.extend([
        way("the land", &[], &["block m:other_trunk"]),
        way(
            "breaking `m:other_trunk`",
            &[&["block m:other_trunk"]],
            &["m:other_log"],
        ),
        way(
            "recipe `m:other_plank`",
            &[&["m:other_log"]],
            &["m:other_plank"],
        ),
    ]);
    let mended = making(ways);
    let still: Vec<Lost> = lost(&old, &mended);
    assert_eq!(still.len(), 1);
    assert!(still[0].with.is_empty(), "{still:?}");
    assert_eq!(
        now_had(&cut, &mended),
        ["m:other_log", "m:other_plank", "m:stick", "m:tool"]
    );
}

/// What is asked now and is not to be had is named; a thing of the world is told as one.
#[test]
fn why_something_is_lost_is_the_first_thing_that_lacks() {
    let old = making(woods());
    let mut ways = woods();
    ways[2] = way("recipe `m:plank`", &[&["m:log"], &["m:coin"]], &["m:plank"]);
    let dear = lost(&old, &making(ways));
    assert_eq!(dear[0].name, "m:plank");
    assert_eq!(
        dear[0].because,
        "recipe `m:plank` asks for `m:coin`, which nothing gives"
    );

    let mut ways = woods();
    ways.pop();
    let bare = lost(&old, &making(ways));
    assert_eq!(
        bare.len(),
        1,
        "one cause, however much it takes away: {bare:?}"
    );
    assert_eq!(bare[0].name, "block m:trunk");
    assert_eq!(bare[0].with, ["m:log", "m:plank", "m:stick", "m:tool"]);
}

/// Two things that are made of one another keep nobody from seeing that neither is to be had.
#[test]
fn things_made_of_one_another_are_not_had() {
    let round = || {
        vec![
            way("recipe `m:log`", &[&["m:plank"]], &["m:log"]),
            way("recipe `m:plank`", &[&["m:log"]], &["m:plank"]),
        ]
    };
    let mut ways = round();
    ways.push(way("the table `m:chest`", &[], &["m:log"]));
    let (old, new) = (making(ways), making(round()));
    assert!(new.not_had().contains(&"m:plank"));
    let gone = lost(&old, &new);
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(
        (gone[0].name.as_str(), gone[0].with.as_slice()),
        ("m:log", &["m:plank".to_owned()][..])
    );
}

/// An item no pack has any more is no broken chain; and a report without its ways tells of none.
#[test]
fn an_item_that_is_gone_or_ways_unknown_are_no_surprise() {
    let old = making(woods());
    let mut ways = woods();
    ways.remove(0);
    let mut new = making(ways);
    new.items.retain(|item| item != "m:tool");
    assert_eq!(lost(&old, &new)[0].because, "no pack has it any more");
    assert!(lost(&old, &Making::default()).is_empty());
    assert!(lost(&Making::default(), &new).is_empty());
    assert!(now_had(&Making::default(), &new).is_empty());
}

fn shipped_making(loaded: &LoadedPacks, recipes: &RecipeTable) -> Making {
    let manifest = crate::pack::parse_manifest(GAME_MANIFEST).unwrap();
    let source = crate::loot::LootSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_LOOT_FILES,
        tags: &GAME_LOOT_TAG_FILES,
    };
    let loot = crate::loot::load_loot(&[source], loaded, shipped_item_tags(loaded)).unwrap();
    let land = include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");
    let land = land_blocks(&[land], &loaded.registry);
    assert!(land.contains("mossholm_survival:stone"), "{land:?}");
    Making::of(loaded, recipes, &loot, &land, false)
}

/// From the first tree to gold with the survival pack; without the recipe of its workbench, hardly anything.
#[test]
fn the_shipped_game_goes_from_a_tree_to_gold() {
    let loaded = shipped();
    let all = shipped_recipes();
    let making = shipped_making(&loaded, &all);
    let not = making.not_had();
    for item in [
        "workbench",
        "wooden_pickaxe",
        "stone_pickaxe",
        "iron_pickaxe",
        "gold_ingot",
        "furnace",
    ] {
        let item = format!("mossholm_survival:{item}");
        assert!(!not.contains(&item.as_str()), "{item}: {not:?}");
    }

    let rest = all
        .recipes()
        .iter()
        .filter(|recipe| recipe.name != "mossholm_survival:workbench");
    let without = RecipeTable::new(all.kinds().to_vec(), rest.cloned().collect(), &loaded.items)
        .unwrap()
        .with_worked(all.worked().clone());
    let mut old = ContentReport::of_packs(&loaded, None);
    let mut new = old.clone();
    old.making = making;
    new.making = shipped_making(&loaded, &without);
    let changes = compare_reports(&old, &new);
    let [Change::NoLongerHad { name, with, .. }] = changes.as_slice() else {
        panic!("{changes:?}");
    };
    assert_eq!(name, "mossholm_survival:workbench");
    assert!(
        with.iter()
            .any(|item| item == "mossholm_survival:iron_pickaxe"),
        "{with:?}"
    );
    assert!(changes[0].is_risk());
    let told = changes[0].to_string();
    assert!(
        told.starts_with("nobody can have `mossholm_survival:workbench` any more: it came by recipe `mossholm_survival:workbench`, which is gone; lost with it: "),
        "{told}"
    );
}
