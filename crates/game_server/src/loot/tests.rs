//! What comes out of blocks: of the shipped packs, and of tables written for the test.

use std::cell::Cell;

use game_content::blocks::{Condition, LoadedPacks, LootCount, ToolOfClass};
use game_content::loot::{LootSource, LootTable, load_loot};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{ItemTagSource, load_item_tags};
use game_content::test_support::{
    GAME_DIR, GAME_ITEM_TAG_FILES, GAME_LOOT_FILES, GAME_LOOT_TAG_FILES, GAME_MANIFEST, shipped,
};

use game_content::worldgen::WorldgenSettings;

use super::*;

const GEM: &str = "mossholm_survival:amethyst_block";
const LAMP: &str = "mossholm_survival:amber_lamp";
const DOOR: &str = "mossholm_survival:oak_door";

/// The shipped packs, and what they say that blocks give.
fn packs() -> (LoadedPacks, PackLoot) {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let tags = ItemTagSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_ITEM_TAG_FILES,
    };
    let tags = load_item_tags(&[tags], &loaded).unwrap();
    let files = LootSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_LOOT_FILES,
        tags: &GAME_LOOT_TAG_FILES,
    };
    let loot = load_loot(&[files], &loaded, tags).unwrap();
    (loaded, loot)
}

/// The shipped land.
pub(super) fn land(loaded: &LoadedPacks) -> WorldgenSettings {
    let file = include_str!("../../../../content/mossholm_survival/world/worldgen.ron");
    game_content::worldgen::load_worldgen(file, &loaded.registry).unwrap()
}

fn rules(loaded: &LoadedPacks, loot: &PackLoot) -> LootRules {
    LootRules::new(
        loot,
        &loaded.registry,
        &loaded.items,
        &WorldBiomes::of(&land(loaded)),
    )
}

/// What `loot` says, on the shipped blocks and items.
pub(crate) fn rules_of(loot: &PackLoot) -> LootRules {
    rules(&shipped(), loot)
}

/// What the shipped packs say.
pub(crate) fn shipped_rules() -> LootRules {
    let (loaded, loot) = packs();
    rules(&loaded, &loot)
}

/// The block `block` gives `count` of `item`, to the tool `tool` alone if it is given, and the others
/// themselves, on the shipped packs.
pub(crate) fn rules_giving(block: &str, name: &str, count: u16, tool: Option<&str>) -> LootRules {
    let when = tool.map(|tool| LootWhen {
        tool: Some(LootTool::Item(tool.to_owned())),
        ..LootWhen::default()
    });
    let entry = LootEntry {
        count: LootCount {
            least: count,
            most: count,
        },
        when,
        ..item(name)
    };
    let gives = Drops::Entries(vec![entry]);
    let loot = PackLoot {
        blocks: BTreeMap::from([(block.to_owned(), gives)]),
        ..PackLoot::default()
    };
    rules(&shipped(), &loot)
}

/// The table `name` gives one of `item`, to who has `tool` in hand alone.
pub(crate) fn rules_with_table(name: &str, one: &str, tool: &str) -> LootRules {
    let when = LootWhen {
        tool: Some(LootTool::Item(tool.to_owned())),
        ..LootWhen::default()
    };
    let entry = LootEntry {
        when: Some(when),
        improved: true,
        ..item(one)
    };
    // The item of a block that is none, first: it gives nothing.
    let itself = LootEntry {
        item: None,
        itself: true,
        ..item(one)
    };
    let table = LootTable {
        entries: vec![itself, entry],
    };
    let loot = PackLoot {
        tables: BTreeMap::from([(name.to_owned(), table)]),
        ..PackLoot::default()
    };
    rules(&shipped(), &loot)
}

/// An item that is always given, once.
pub(crate) fn item(name: &str) -> LootEntry {
    LootEntry {
        item: Some(name.to_owned()),
        chance: ALWAYS,
        count: LootCount { least: 1, most: 1 },
        ..LootEntry::default()
    }
}

struct Asks<'a> {
    way: Way,
    tool: Option<&'a str>,
    biomes: BlockBiomes,
}

const BY_HAND: Asks<'static> = Asks {
    way: Way::Broken,
    tool: None,
    biomes: BlockBiomes {
        surface: None,
        cave: None,
    },
};

/// What the block `key` (a state as commands name it) gives, `draws` being the numbers drawn, then 0s:
/// the items by name.
fn given(
    loaded: &LoadedPacks,
    rules: &LootRules,
    key: &str,
    asks: &Asks<'_>,
    draws: &[u32],
) -> Vec<(String, u32)> {
    let registry = &loaded.registry;
    let block = registry
        .resolve_name(key)
        .and_then(|full| registry.id_of(&full))
        .unwrap_or_else(|| panic!("no {key}"));
    let asked = Asked {
        registry,
        block,
        way: asks.way,
        tool: asks.tool.map(|name| loaded.items.id_of(name).unwrap()),
        more: 0,
        biomes: &|| asks.biomes,
    };
    let mut draws = draws.iter();
    let mut draw = |under: u32| {
        let drawn = draws.next().copied().unwrap_or(0);
        assert!(drawn < under, "{drawn} is not under {under}");
        drawn
    };
    let mut drawn = Drawn::new();
    rules.draw(&asked, None, &mut draw, &mut drawn);
    drawn
        .into_iter()
        .map(|(item, count)| (loaded.items.get(item).unwrap().name.clone(), count))
        .collect()
}

/// Only what says so, and never the item that the block itself is: placed and broken again it would come out of nothing.
/// Less than one whole thing more comes that often.
#[test]
fn what_says_so_is_given_more_of_for_an_improved_tool() {
    let loaded = shipped();
    let block = loaded.registry.id_of(GEM).unwrap();
    let count = |name: &str, improved, more, draw: u32| {
        let entry = LootEntry {
            count: LootCount { least: 2, most: 2 },
            improved,
            ..item(name)
        };
        let loot = PackLoot {
            blocks: BTreeMap::from([(GEM.to_owned(), Drops::Entries(vec![entry]))]),
            ..PackLoot::default()
        };
        let asked = Asked {
            registry: &loaded.registry,
            block,
            way: Way::Broken,
            tool: None,
            more,
            biomes: &BlockBiomes::default,
        };
        let mut drawn = Drawn::new();
        let mut draw = |_| draw;
        rules(&loaded, &loot).draw(&asked, None, &mut draw, &mut drawn);
        drawn.into_values().sum::<u32>()
    };
    assert_eq!(count(LAMP, true, 0, 0), 2);
    assert_eq!(count(LAMP, true, WHOLE, 0), 4);
    assert_eq!(count(LAMP, false, WHOLE, 0), 2);
    assert_eq!(count(GEM, true, WHOLE, 0), 2, "its own item");
    // A quarter of two is a half.
    let quarter = WHOLE / 4;
    assert_eq!(count(LAMP, true, quarter, WHOLE / 2 - 1), 3);
    assert_eq!(count(LAMP, true, quarter, WHOLE / 2), 2);
}

fn one(name: &str) -> Vec<(String, u32)> {
    vec![(name.to_owned(), 1)]
}

#[test]
fn the_shipped_blocks_give_what_their_files_say() {
    let (loaded, loot) = packs();
    let rules = rules(&loaded, &loot);
    let gives = |key: &str, tool: Option<&str>, draws: &[u32]| {
        let asks = Asks { tool, ..BY_HAND };
        let key = format!("mossholm_survival:{key}");
        given(&loaded, &rules, &key, &asks, draws)
    };
    assert_eq!(gives("amethyst_block", None, &[]), one(GEM));
    assert_eq!(
        gives("stone", None, &[]),
        one("mossholm_survival:cobblestone")
    );
    assert_eq!(gives("glass", None, &[]), []);
    let sword = Some("mossholm_survival:wooden_sword");
    assert_eq!(gives("cobweb", None, &[]), []);
    assert_eq!(gives("cobweb", sword, &[]), one("mossholm_survival:cobweb"));
    // First the stick of every leaves, 20 in a thousand, then the apple, 5: 4 gives, 5 does not.
    assert_eq!(
        gives("oak_leaves", None, &[20, 4]),
        one("mossholm_survival:apple")
    );
    assert_eq!(gives("oak_leaves", None, &[20, 5]), []);
    assert_eq!(
        gives("oak_leaves", None, &[19, 0, 5]),
        one("mossholm_survival:stick")
    );
    // Two were placed to make the one that fills its cell.
    let slab = "mossholm_survival:oak_planks_slab";
    let [half, double] = ["bottom", "double"]
        .map(|half| gives(&format!("oak_planks_slab[half_cell={half}]"), None, &[]));
    assert_eq!(half, one(slab));
    assert_eq!(double, [(slab.to_owned(), 2)]);
}

/// The content with the block [`GEM`] giving these, and the table `ns:shared`.
pub(super) fn giving(entries: Vec<LootEntry>, shared: Vec<LootEntry>) -> (LoadedPacks, LootRules) {
    let (loaded, mut loot) = packs();
    loot.blocks.insert(GEM.to_owned(), Drops::Entries(entries));
    let shared = LootTable { entries: shared };
    loot.tables.insert("ns:shared".to_owned(), shared);
    let rules = rules(&loaded, &loot);
    (loaded, rules)
}

#[test]
fn a_count_is_drawn_between_its_two_ends() {
    let several = LootEntry {
        count: LootCount { least: 2, most: 4 },
        ..item(LAMP)
    };
    let (loaded, rules) = giving(vec![several], Vec::new());
    for (drawn, count) in [(0, 2), (2, 4)] {
        let found = given(&loaded, &rules, GEM, &BY_HAND, &[drawn]);
        assert_eq!(found, [(LAMP.to_owned(), count)]);
    }
}

/// A table is read once for each of its count, `itself` is the block that goes, and what a `last` leaves
/// out is of its own list only.
#[test]
fn a_table_is_read_as_often_as_asked_and_stops_only_itself() {
    let shared = LootEntry {
        item: None,
        table: Some("ns:shared".to_owned()),
        count: LootCount { least: 3, most: 3 },
        ..item(LAMP)
    };
    let itself = LootEntry {
        item: None,
        itself: true,
        last: true,
        ..item(LAMP)
    };
    let never = item("mossholm_survival:cobblestone");
    let (loaded, rules) = giving(vec![shared, item(LAMP)], vec![itself, never]);
    let found = given(&loaded, &rules, GEM, &BY_HAND, &[]);
    let expected = [(LAMP.to_owned(), 1), (GEM.to_owned(), 3)];
    let sorted: BTreeMap<String, u32> = found.into_iter().collect();
    assert_eq!(sorted, BTreeMap::from(expected));
}

/// One whose `last` entry does not give goes on.
#[test]
fn a_last_that_does_not_give_stops_nothing() {
    let rare = LootEntry {
        chance: 500,
        last: true,
        ..item(GEM)
    };
    let (loaded, rules) = giving(vec![rare, item(LAMP)], Vec::new());
    assert_eq!(given(&loaded, &rules, GEM, &BY_HAND, &[499]), one(GEM));
    assert_eq!(given(&loaded, &rules, GEM, &BY_HAND, &[500]), one(LAMP));
}

/// A choice of an item, once, of this weight.
pub(super) fn choice(name: &str, weight: u16) -> LootChoice {
    LootChoice {
        item: Some(name.to_owned()),
        weight,
        ..LootChoice::default()
    }
}

/// One of `choices`, always.
pub(super) fn one_of(choices: Vec<LootChoice>) -> LootEntry {
    LootEntry {
        item: None,
        one_of: choices,
        ..item(LAMP)
    }
}

/// Exactly one comes, whatever is drawn, as often as it weighs, and drawn anew for each of the count.
#[test]
fn one_of_several_gives_exactly_one() {
    let choices = || vec![choice(LAMP, 3), choice(GEM, 1)];
    let (loaded, rules) = giving(vec![one_of(choices())], Vec::new());
    let of = |number| given(&loaded, &rules, GEM, &BY_HAND, &[number]);
    let found = [0, 1, 2, 3].map(of);
    assert_eq!(found, [one(LAMP), one(LAMP), one(LAMP), one(GEM)]);

    let twice = LootEntry {
        count: LootCount { least: 2, most: 2 },
        ..one_of(choices())
    };
    let (loaded, rules) = giving(vec![twice], Vec::new());
    let found = given(&loaded, &rules, GEM, &BY_HAND, &[0, 3]);
    let sorted: BTreeMap<String, u32> = found.into_iter().collect();
    let expected = [(LAMP.to_owned(), 1), (GEM.to_owned(), 1)];
    assert_eq!(sorted, BTreeMap::from(expected));
}

/// One whose `when` is not so leaves its place to the others, and none left gives nothing, without a draw.
#[test]
fn a_choice_that_may_not_be_is_drawn_among_no_others() {
    let washed = |name: &str| LootChoice {
        when: Some(LootWhen {
            by: vec![Way::Washed],
            ..LootWhen::default()
        }),
        ..choice(name, 100)
    };
    let (loaded, rules) = giving(vec![one_of(vec![washed(LAMP), choice(GEM, 1)])], Vec::new());
    // `given` checks that 0 is under what is left: 1.
    assert_eq!(given(&loaded, &rules, GEM, &BY_HAND, &[0]), one(GEM));
    let by_water = Asks {
        way: Way::Washed,
        ..BY_HAND
    };
    assert_eq!(given(&loaded, &rules, GEM, &by_water, &[99]), one(LAMP));
    assert_eq!(given(&loaded, &rules, GEM, &by_water, &[100]), one(GEM));

    let (loaded, rules) = giving(vec![one_of(vec![washed(LAMP)])], Vec::new());
    assert_eq!(given(&loaded, &rules, GEM, &BY_HAND, &[]), []);
}

/// The lists of choices do not take the numbers of the tables: one in a table, named by a choice of a block.
#[test]
fn a_choice_names_a_table_that_has_choices() {
    let shared = LootChoice {
        item: None,
        table: Some("ns:shared".to_owned()),
        ..choice(LAMP, 1)
    };
    let inner = one_of(vec![choice(LAMP, 1), choice(GEM, 1)]);
    let (loaded, rules) = giving(vec![one_of(vec![shared])], vec![inner]);
    assert_eq!(given(&loaded, &rules, GEM, &BY_HAND, &[0, 0]), one(LAMP));
    assert_eq!(given(&loaded, &rules, GEM, &BY_HAND, &[0, 1]), one(GEM));
    // The shipped tables are still at their names: no stick (20), then an apple (4).
    let leaves = "mossholm_survival:oak_leaves";
    let found = given(&loaded, &rules, leaves, &BY_HAND, &[20, 4]);
    assert_eq!(found, one("mossholm_survival:apple"));
}

/// Whether [`GEM`], or the block `key` when given, gives under `when`.
fn holds(when: LootWhen, key: Option<&str>, asks: &Asks<'_>) -> bool {
    let entry = LootEntry {
        when: Some(when),
        ..item(LAMP)
    };
    let (loaded, mut loot) = packs();
    let block = key.map_or(GEM, |key| key.split('[').next().unwrap());
    let entries = Drops::Entries(vec![entry]);
    loot.blocks.insert(block.to_owned(), entries);
    let rules = rules(&loaded, &loot);
    !given(&loaded, &rules, key.unwrap_or(GEM), asks, &[]).is_empty()
}

#[test]
fn an_entry_asks_for_a_tool() {
    let pick = "mossholm_survival:wooden_pickaxe";
    let class = |class: &str, tier| {
        LootTool::Class(ToolOfClass {
            class: format!("mossholm_survival:{class}"),
            tier,
        })
    };
    for (tool, holding, gives) in [
        (LootTool::Item(pick.to_owned()), Some(pick), true),
        (LootTool::Item(pick.to_owned()), None, false),
        (LootTool::Item(GEM.to_owned()), Some(pick), false),
        (class("pickaxe", 0), Some(pick), true),
        (class("pickaxe", 200), Some(pick), false),
        (class("axe", 0), Some(pick), false),
        (
            LootTool::Tag("mossholm_survival:swords".to_owned()),
            Some("mossholm_survival:wooden_sword"),
            true,
        ),
        (
            LootTool::Tag("mossholm_survival:swords".to_owned()),
            Some(pick),
            false,
        ),
    ] {
        let when = LootWhen {
            tool: Some(tool.clone()),
            ..LootWhen::default()
        };
        let asks = Asks {
            tool: holding,
            ..BY_HAND
        };
        assert_eq!(holds(when, None, &asks), gives, "{tool:?} for {holding:?}");
    }
}

#[test]
fn an_entry_asks_for_a_state_a_way_and_what_is_not() {
    let open = || LootWhen {
        state: BTreeMap::from([("open".to_owned(), Condition(vec!["true".to_owned()]))]),
        ..LootWhen::default()
    };
    let (loaded, _) = packs();
    let registry = &loaded.registry;
    let door = registry.type_of(DOOR).unwrap();
    let property = registry.property_id(door, "open").unwrap();
    let shut = registry.default_state(door).unwrap();
    // `false`, then `true`.
    let states = [0, 1].map(|value| registry.with_property(shut, property, value).unwrap());
    let key = |open: bool| registry.name(states[usize::from(open)]).unwrap().to_owned();
    assert!(holds(open(), Some(&key(true)), &BY_HAND));
    assert!(!holds(open(), Some(&key(false)), &BY_HAND));
    assert!(!holds(open(), None, &BY_HAND), "it has no such property");
    let shut = || LootWhen {
        not: Some(Box::new(open())),
        ..LootWhen::default()
    };
    assert!(!holds(shut(), Some(&key(true)), &BY_HAND));
    assert!(holds(shut(), Some(&key(false)), &BY_HAND));

    let washed = || LootWhen {
        by: vec![Way::Washed, Way::Landed],
        ..LootWhen::default()
    };
    assert!(!holds(washed(), None, &BY_HAND));
    let asks = Asks {
        way: Way::Landed,
        ..BY_HAND
    };
    assert!(holds(washed(), None, &asks));
}

/// Each way a block goes may give something of its own, and one that no entry names gives nothing.
#[test]
fn each_way_a_block_goes_gives_its_own() {
    let ways = [
        Way::Broken,
        Way::Unsupported,
        Way::Washed,
        Way::Landed,
        Way::Crushed,
        Way::Changed,
    ];
    let entries = || {
        ways.into_iter().zip(1..).map(|(way, count)| LootEntry {
            count: LootCount {
                least: count,
                most: count,
            },
            when: Some(LootWhen {
                by: vec![way],
                ..LootWhen::default()
            }),
            ..item(LAMP)
        })
    };
    let (loaded, rules) = giving(entries().collect(), Vec::new());
    for (way, count) in ways.into_iter().zip(1..) {
        let asks = Asks { way, ..BY_HAND };
        let found = given(&loaded, &rules, GEM, &asks, &[]);
        assert_eq!(found, [(LAMP.to_owned(), count)], "{way:?}");
    }
    let (loaded, rules) = giving(entries().skip(1).collect(), Vec::new());
    assert_eq!(given(&loaded, &rules, GEM, &BY_HAND, &[]), []);
}

/// The biomes are worked out only when an entry asks for them, and of a place that has none, none is.
#[test]
fn an_entry_asks_for_a_biome() {
    let land = land(&shipped());
    let last = land.biomes.len() - 1;
    let when = || LootWhen {
        biomes: vec![land.biomes[last].name.clone()],
        ..LootWhen::default()
    };
    let on = |surface| Asks {
        biomes: BlockBiomes {
            surface,
            cave: None,
        },
        ..BY_HAND
    };
    let number = u16::try_from(last).unwrap();
    assert!(holds(when(), None, &on(Some(number))));
    assert!(!holds(when(), None, &on(Some(number - 1))));
    assert!(!holds(when(), None, &on(None)));

    let (loaded, loot) = packs();
    let rules = rules(&loaded, &loot);
    let asked = Cell::new(0);
    let biomes = || {
        asked.set(asked.get() + 1);
        BlockBiomes::default()
    };
    let asked_of = Asked {
        registry: &loaded.registry,
        block: loaded.registry.id_of(GEM).unwrap(),
        way: Way::Broken,
        tool: None,
        more: 0,
        biomes: &biomes,
    };
    rules.draw(&asked_of, None, &mut |_| 0, &mut Drawn::new());
    assert_eq!(asked.get(), 0);
}

/// Places are named one by one or by a group, which those of the caves are in none of.
#[test]
fn places_are_found_by_tag() {
    let mut land = land(&shipped());
    for i in [2, 5] {
        land.biomes[i].tags = vec!["ns:high".to_owned()];
    }
    let cave = land.caves.as_ref().unwrap().biomes[1].name.clone();
    let places = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        Places::of(&names, &WorldBiomes::of(&land))
    };
    let high = places(&["#ns:high"]);
    assert_eq!(high.surface, BTreeSet::from([2, 5]));
    assert_eq!(high.caves, BTreeSet::new());
    let both = places(&[&land.biomes[0].name, &cave, "#ns:high"]);
    assert_eq!(both.surface, BTreeSet::from([0, 2, 5]));
    assert_eq!(both.caves, BTreeSet::from([1]));
    // A group's name is no biome's, and a biome's no group's.
    assert_eq!(places(&["ns:high"]), Places::default());
    let hashed = format!("#{}", land.biomes[0].name);
    assert_eq!(places(&[&hashed]), Places::default());
}

/// A rule names a table for the block; one that no pack has gives nothing.
#[test]
fn a_table_asked_for_replaces_what_the_block_says() {
    let (loaded, rules) = giving(vec![item(GEM)], vec![item(LAMP)]);
    let asked = Asked {
        registry: &loaded.registry,
        block: loaded.registry.id_of(GEM).unwrap(),
        way: Way::Changed,
        tool: None,
        more: 0,
        biomes: &BlockBiomes::default,
    };
    for (table, gives) in [("ns:shared", Some(LAMP)), ("ns:gone", None)] {
        let mut drawn = Drawn::new();
        rules.draw(&asked, Some(table), &mut |_| 0, &mut drawn);
        let expected = gives.map(|name| (loaded.items.id_of(name).unwrap(), 1));
        assert_eq!(drawn, expected.into_iter().collect());
    }
}
