//! What a later version of the packs gives otherwise, on tables written for the test.

use game_content::blocks::{Condition, Drops, LootTool, LootWhen};
use game_content::loot::{LootTable, PackLoot};
use game_content::test_support::shipped;

use super::*;
use crate::loot::tests::{item, land};

const GEM: &str = "mossholm_survival:amethyst_block";
const LAMP: &str = "mossholm_survival:amber_lamp";
const PLANKS: &str = "mossholm_survival:oak_planks";
const COBBLE: &str = "mossholm_survival:cobblestone";
const PICK: &str = "mossholm_survival:wooden_pickaxe";
const AXE: &str = "mossholm_survival:wooden_axe";

/// The yields where the blocks give so, and the table `ns:shared` holds `shared`.
fn yields(blocks: &[(&str, Vec<LootEntry>)], shared: Vec<LootEntry>) -> Yields {
    let loaded = shipped();
    let given = blocks
        .iter()
        .map(|(block, entries)| ((*block).to_owned(), Drops::Entries(entries.clone())));
    let shared = LootTable { entries: shared };
    let says = digest(&shared.entries);
    let loot = PackLoot {
        blocks: given.collect(),
        tables: BTreeMap::from([("ns:shared".to_owned(), shared)]),
        ..PackLoot::default()
    };
    let biomes = WorldBiomes::of(&land(&loaded));
    let rules = LootRules::new(&loot, &loaded.registry, &loaded.items, &biomes);
    let mut yields = Yields::of(&rules, &loaded.registry, &loaded.items, &biomes);
    yields.tables.get_mut("ns:shared").unwrap().says = says;
    yields
}

fn from_shared(when: Option<LootWhen>) -> Vec<LootEntry> {
    vec![LootEntry {
        item: None,
        table: Some("ns:shared".to_owned()),
        when,
        ..item(LAMP)
    }]
}

fn rare(chance: u16) -> Vec<LootEntry> {
    vec![LootEntry {
        chance,
        ..item(LAMP)
    }]
}

/// All but the tool `name`.
fn but(name: &str) -> LootWhen {
    LootWhen {
        not: Some(Box::new(LootWhen {
            tool: Some(LootTool::Item(name.to_owned())),
            ..LootWhen::default()
        })),
        ..LootWhen::default()
    }
}

/// A chance raised in a table is told once, with each block that gives from it, and not for the tool it leaves out.
#[test]
fn a_shared_change_is_told_under_its_table() {
    let blocks = || {
        [
            (PLANKS, from_shared(None)),
            (GEM, from_shared(Some(but(AXE)))),
        ]
    };
    let old = yields(&blocks(), rare(50));
    let new = yields(&blocks(), rare(100));
    let text = changes(&old, &new);
    let change = format!("however it goes: `{LAMP}` 50 -> 100\n");
    assert!(
        text.starts_with(&format!(
            "of 1000 that go:\nthe table `ns:shared`\n  {change}"
        )),
        "{text}"
    );
    assert!(
        text.contains(&format!("  through it, `{PLANKS}`\n    {change}")),
        "{text}"
    );
    let (_, gem) = text.split_once(&format!("through it, `{GEM}`")).unwrap();
    assert!(gem.contains(&format!("`{LAMP}` 50 -> 100")), "{text}");
    assert!(
        !gem.contains(AXE),
        "the tool left out gets nothing of either: {text}"
    );
    assert_eq!(text.matches("the table").count(), 1, "{text}");
}

/// What one version alone tells apart is asked of the other too.
#[test]
fn a_tool_or_a_state_only_one_version_names_is_compared() {
    let lamp = |when| {
        vec![LootEntry {
            when: Some(when),
            ..item(LAMP)
        }]
    };
    let all = yields(&[(PLANKS, vec![item(LAMP)])], Vec::new());
    let fewer = yields(&[(PLANKS, lamp(but(PICK)))], Vec::new());
    let text = changes(&all, &fewer);
    assert!(
        text.contains(&format!("broken, by {PICK}: `{LAMP}` 1000 -> 0\n")),
        "{text}"
    );
    assert!(
        changes(&fewer, &all).contains(&format!("broken, by {PICK}: `{LAMP}` 0 -> 1000\n")),
        "the same the other way"
    );

    let slab = "mossholm_survival:oak_planks_slab";
    let double = LootWhen {
        state: BTreeMap::from([("half_cell".to_owned(), Condition(vec!["double".to_owned()]))]),
        ..LootWhen::default()
    };
    let (any, double) = (
        yields(&[(slab, vec![item(LAMP)])], Vec::new()),
        yields(&[(slab, lamp(double))], Vec::new()),
    );
    let text = changes(&any, &double);
    assert!(text.contains("as half_cell="), "{text}");
    assert!(!text.contains("half_cell=double"), "{text}");
}

/// A block whose own list changed is told by its name alone; the same packs give nothing otherwise; and the file reads
/// back, but for one of another form.
#[test]
fn a_file_reads_back_and_the_same_packs_change_nothing() {
    let old = yields(&[(PLANKS, rare(500))], Vec::new());
    assert_eq!(changes(&old, &old), "nothing gives otherwise\n");
    let new = yields(&[(PLANKS, vec![item(COBBLE)])], Vec::new());
    let text = changes(&old, &new);
    let change = format!("`{LAMP}` 500 -> 0, `{COBBLE}` 0 -> 1000\n");
    assert!(
        text.starts_with(&format!("of 1000 that go:\n`{PLANKS}`\n")),
        "{text}"
    );
    assert!(text.ends_with(&change), "{text}");

    let written = old.to_ron().unwrap();
    assert_eq!(Yields::from_ron(&written).unwrap(), old);
    let other = written.replacen("format: 1", "format: 9", 1);
    assert!(Yields::from_ron(&other).unwrap_err().starts_with("form 9"));
}

/// Breaking what asks for a tool gives nothing to the bare hand, whatever its list says.
#[test]
fn the_tool_a_block_requires_is_told_apart() {
    let ore = "mossholm_survival:iron_ore";
    let yields = yields(&[(ore, vec![item(LAMP)])], Vec::new());
    let of = |tool: &str| {
        let situation = Situation {
            way: "broken".to_owned(),
            tool: tool.to_owned(),
            biome: String::new(),
            state: String::new(),
        };
        yields.blocks[ore].items_in(&situation).unwrap().len()
    };
    assert_eq!(of(""), 0);
    assert_eq!(of("mossholm_survival:iron_pickaxe"), 1);
    assert_eq!(of(AXE), 0, "one that is not named is as none");
}
