//! What is told of a draw is what is drawn, and names what a pack's writer looks for.

use super::*;
use crate::loot::tests::{choice, giving, item, land, one_of};
use game_content::blocks::{LootChoice, LootCount, LootEntry, LootTool, LootWhen};

const GEM: &str = "mossholm_survival:amethyst_block";
const LAMP: &str = "mossholm_survival:amber_lamp";
const PICK: &str = "mossholm_survival:wooden_pickaxe";

/// `block` goes with what held it: whatever tool it requires is not asked then.
fn of(block: &str) -> Question {
    Question {
        block: block.to_owned(),
        way: "unsupported".to_owned(),
        tool: None,
        biome: None,
        table: None,
        seed: 7,
        times: 1,
    }
}

/// What `question` is answered where [`GEM`] gives `entries`, and the table `ns:shared` gives `shared`.
fn told(
    entries: Vec<LootEntry>,
    shared: Vec<LootEntry>,
    question: &Question,
) -> Result<String, String> {
    told_changed(entries, shared, &BTreeMap::new(), question)
}

/// The same, where these files `changed` tables.
fn told_changed(
    entries: Vec<LootEntry>,
    shared: Vec<LootEntry>,
    changed: &BTreeMap<String, Vec<String>>,
    question: &Question,
) -> Result<String, String> {
    let (loaded, rules) = giving(entries, shared);
    Told {
        rules: &rules,
        changed,
        registry: &loaded.registry,
        items: &loaded.items,
        biomes: &WorldBiomes::of(&land(&loaded)),
    }
    .explain(question)
}

fn when(when: LootWhen) -> LootEntry {
    LootEntry {
        when: Some(when),
        ..item(LAMP)
    }
}

#[test]
fn each_entry_passed_over_says_what_it_asked() {
    let biome = land(&game_content::test_support::shipped()).biomes[0]
        .name
        .clone();
    let entries = vec![
        when(LootWhen {
            by: vec![Way::Washed, Way::Landed],
            ..LootWhen::default()
        }),
        when(LootWhen {
            tool: Some(LootTool::Item(PICK.to_owned())),
            ..LootWhen::default()
        }),
        when(LootWhen {
            biomes: vec![biome.clone()],
            ..LootWhen::default()
        }),
        when(LootWhen {
            not: Some(Box::new(LootWhen {
                by: vec![Way::Unsupported],
                ..LootWhen::default()
            })),
            ..LootWhen::default()
        }),
    ];
    let text = told(entries.clone(), Vec::new(), &of(GEM)).unwrap();
    for line in [
        format!("  1. `{LAMP}`: passed over: only washed or landed"),
        format!("  2. `{LAMP}`: passed over: asks for {PICK}"),
        format!("  3. `{LAMP}`: passed over: only in {biome}"),
        format!("  4. `{LAMP}`: passed over: what its `not` says is so"),
        "gives nothing (seed 7)".to_owned(),
    ] {
        assert!(text.lines().any(|told| told == line), "{line}\n{text}");
    }
    // Asked with what the second and the third want, by the ends of their names.
    let question = Question {
        tool: Some("wooden_pickaxe".to_owned()),
        biome: Some(biome),
        ..of("amethyst_block")
    };
    let text = told(entries, Vec::new(), &question).unwrap();
    assert!(
        text.contains(&format!("gives 2 `{LAMP}` (seed 7)")),
        "{text}"
    );
}

#[test]
fn a_table_is_told_inside_what_names_it_and_the_last_says_what_it_leaves() {
    let shared = LootEntry {
        item: None,
        table: Some("ns:shared".to_owned()),
        count: LootCount { least: 2, most: 2 },
        ..item(LAMP)
    };
    let last = LootEntry {
        last: true,
        ..item(GEM)
    };
    let text = told(vec![shared], vec![last, item(LAMP)], &of(GEM)).unwrap();
    let expected = format!(
        "{GEM}, unsupported, nothing in hand, in no biome\nits `drops`:\n  1. table `ns:shared`: gives 2\n    1. `{GEM}`: gives 1\n       it is the `last`: 1 after it not read\n    1. `{GEM}`: gives 1\n       it is the `last`: 1 after it not read\ngives 2 `{GEM}` (seed 7)\nworked out, nothing drawn:\n  2 `{GEM}` a block, at least one from 100 %\n  nothing from 0 %\n"
    );
    assert_eq!(text, expected);
}

/// A table that another pack changed says so, wherever it is named.
#[test]
fn a_changed_table_names_the_files_that_changed_it() {
    let file = "content/other/crafting/loot/more.ron".to_owned();
    let changed = BTreeMap::from([("ns:shared".to_owned(), vec![file])]);
    let by = "`ns:shared`, changed by content/other/crafting/loot/more.ron:";
    let shared = LootEntry {
        item: None,
        table: Some("ns:shared".to_owned()),
        ..item(LAMP)
    };
    let text = told_changed(vec![shared], vec![item(LAMP)], &changed, &of(GEM)).unwrap();
    assert!(text.contains(&format!("  1. table {by} gives 1")), "{text}");
    let question = Question {
        table: Some("ns:shared".to_owned()),
        ..of(GEM)
    };
    let text = told_changed(Vec::new(), vec![item(LAMP)], &changed, &question).unwrap();
    assert!(text.contains(&format!("the table {by}\n")), "{text}");
}

/// A chance is told in both units, and over many blocks what comes out is near it: the same each time it is asked.
#[test]
fn a_chance_is_told_with_its_unit_and_over_many_blocks() {
    let rare = || {
        vec![LootEntry {
            chance: 50,
            count: LootCount { least: 1, most: 3 },
            ..item(LAMP)
        }]
    };
    let question = Question {
        times: 10_000,
        ..of(GEM)
    };
    let text = told(rare(), Vec::new(), &question).unwrap();
    assert!(text.contains("gives under 50 of 1000 (5.0 %)"), "{text}");
    assert_eq!(told(rare(), Vec::new(), &question).unwrap(), text);
    let nothing = text.lines().last().unwrap();
    let empty: u32 = (nothing.trim().strip_prefix("nothing from "))
        .and_then(|rest| rest.split(' ').next()?.parse().ok())
        .unwrap();
    // 9,500 is expected, give or take 22: ten times that is never met.
    assert!((9_280..=9_720).contains(&empty), "{text}");
}

/// Two entries of one time in two: what is worked out is told beside what was drawn, each outcome with how often.
#[test]
fn what_is_worked_out_is_told_with_each_outcome() {
    let half = || LootEntry {
        chance: 500,
        ..item(LAMP)
    };
    let text = told(vec![half(), half()], Vec::new(), &of(GEM)).unwrap();
    let (_, worked) = text.split_once("worked out, nothing drawn:\n").unwrap();
    let expected = format!(
        "  1 `{LAMP}` a block, at least one from 75 %\n  nothing from 25 %\n  50 %: 1 `{LAMP}`\n  25 %: nothing\n  25 %: 2 `{LAMP}`\n"
    );
    assert_eq!(worked, expected);
}

/// What was drawn among the choices is told, with those that were not among them; over many blocks each comes as
/// often as it weighs, and never none.
#[test]
fn the_one_chosen_is_told_with_what_it_weighs() {
    let washed = LootChoice {
        when: Some(LootWhen {
            by: vec![Way::Washed],
            ..LootWhen::default()
        }),
        ..choice(PICK, 9)
    };
    let entries = vec![one_of(vec![washed, choice(LAMP, 1)])];
    let text = told(entries, Vec::new(), &of(GEM)).unwrap();
    let expected = format!(
        "{GEM}, unsupported, nothing in hand, in no biome\nits `drops`:\n  1. one of 2: gives 1\n    1. `{PICK}`: passed over: only washed\n    2. `{LAMP}`: the one: drew 0 of 1, it weighs 1\n    2. `{LAMP}`: gives 1\ngives 1 `{LAMP}` (seed 7)\nworked out, nothing drawn:\n  1 `{LAMP}` a block, at least one from 100 %\n  nothing from 0 %\n"
    );
    assert_eq!(text, expected);

    let question = Question {
        times: 10_000,
        ..of(GEM)
    };
    let entries = vec![one_of(vec![choice(GEM, 3), choice(LAMP, 1)])];
    let text = told(entries, Vec::new(), &question).unwrap();
    assert!(text.contains("nothing from 0 blocks"), "{text}");
    let lamps = text
        .lines()
        .skip_while(|line| *line != "over 10000 blocks:");
    let lamps: u32 = (lamps.map(str::trim))
        .find(|line| line.contains(LAMP))
        .and_then(|line| line.split(' ').next()?.parse().ok())
        .unwrap();
    // 2,500 is expected, give or take 43: ten times that is never met.
    assert!((2_070..=2_930).contains(&lamps), "{text}");
}

/// What breaks a block that requires a tool gives nothing without it, whatever its file says: told before all.
#[test]
fn the_wrong_tool_is_told_before_any_entry() {
    let broken = Question {
        way: "broken".to_owned(),
        ..of("iron_ore")
    };
    let text = told(Vec::new(), Vec::new(), &broken).unwrap();
    assert!(text.contains("it requires a tool of the class"), "{text}");
    assert!(!text.contains("`drops`"), "{text}");
    let text = told(Vec::new(), Vec::new(), &of("iron_ore")).unwrap();
    assert!(text.contains("`drops`"), "{text}");
}

#[test]
fn a_name_there_is_not_is_refused() {
    let base = || of(GEM);
    let some = |name: &str| Some(name.to_owned());
    for (question, expected) in [
        (of("nothing_such"), "no block `nothing_such`"),
        (of("oak_door[open=maybe]"), "has no state `[open=maybe]`"),
        (
            Question {
                way: "eaten".to_owned(),
                ..base()
            },
            "no way `eaten`: broken",
        ),
        (
            Question {
                tool: some("spoon"),
                ..base()
            },
            "no item `spoon`",
        ),
        (
            Question {
                biome: some("moon"),
                ..base()
            },
            "no biome `moon`",
        ),
        (
            Question {
                table: some("ns:gone"),
                ..base()
            },
            "no table `ns:gone`",
        ),
        (Question { times: 0, ..base() }, "0 times"),
    ] {
        let refused = told(Vec::new(), Vec::new(), &question).unwrap_err();
        assert!(refused.contains(expected), "{refused}");
    }
    // A table asked for is read in place of what the block says.
    let question = Question {
        table: some("ns:shared"),
        ..base()
    };
    let text = told(Vec::new(), vec![item(LAMP)], &question).unwrap();
    assert!(text.contains("the table `ns:shared`:"), "{text}");
    assert!(text.contains(&format!("gives 1 `{LAMP}`")), "{text}");
}
