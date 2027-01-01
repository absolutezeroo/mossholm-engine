//! What is worked out is what many draws come to, and the cases one works out by hand.

use super::*;
use crate::loot::tests::{choice, giving, item, one_of};
use crate::world::BlockBiomes;
use game_content::blocks::{LoadedPacks, LootCount, LootEntry, LootWhen, Way};
use game_voxel::BlockId;

const GEM: &str = "mossholm_survival:amethyst_block";
const LAMP: &str = "mossholm_survival:amber_lamp";
const STONE: &str = "mossholm_survival:cobblestone";

/// What one that `went` so has worked out, and what each of its outcomes is, by name.
struct Worked {
    loaded: LoadedPacks,
    rules: LootRules,
}

impl Worked {
    fn of(entries: Vec<LootEntry>, shared: Vec<LootEntry>) -> Self {
        let (loaded, rules) = giving(entries, shared);
        Self { loaded, rules }
    }

    fn asked<T>(&self, with: impl FnOnce(&Asked<'_>) -> T) -> T {
        let registry = &self.loaded.registry;
        let block: BlockId = registry.id_of(GEM).unwrap();
        with(&Asked {
            registry,
            block,
            way: Way::Broken,
            tool: None,
            more: 0,
            biomes: &BlockBiomes::default,
        })
    }

    fn odds(&self) -> Odds {
        self.asked(|asked| self.rules.odds(asked, None))
    }

    fn outcomes(&self) -> Option<Vec<(Drawn, f64)>> {
        self.asked(|asked| self.rules.outcomes(asked, None))
    }

    fn id(&self, name: &str) -> ItemTypeId {
        self.loaded.items.id_of(name).unwrap()
    }
}

fn near(one: f64, other: f64) -> bool {
    (one - other).abs() < 1e-9
}

fn half(name: &str) -> LootEntry {
    LootEntry {
        chance: 500,
        ..item(name)
    }
}

/// Two entries of one time in two: one in four gives nothing, one in four gives both.
#[test]
fn two_entries_apart_give_nothing_one_time_in_four() {
    let worked = Worked::of(vec![half(LAMP), half(LAMP)], Vec::new());
    let odds = worked.odds();
    let lamp = worked.id(LAMP);
    assert!(near(odds.nothing, 0.25), "{odds:?}");
    let share = odds.items[&lamp];
    assert!(near(share.mean, 1.0) && near(share.any, 0.75), "{odds:?}");
    let outcomes: BTreeMap<Drawn, f64> = worked.outcomes().unwrap().into_iter().collect();
    for (count, often) in [(None, 0.25), (Some(1), 0.5), (Some(2), 0.25)] {
        let drawn: Drawn = count.map(|count| (lamp, count)).into_iter().collect();
        assert!(near(outcomes[&drawn], often), "{outcomes:?}");
    }
}

/// One of two that weigh 3 and 1, and never none.
#[test]
fn one_of_several_is_never_none() {
    let worked = Worked::of(
        vec![one_of(vec![choice(LAMP, 3), choice(STONE, 1)])],
        vec![],
    );
    let odds = worked.odds();
    assert!(near(odds.nothing, 0.0), "{odds:?}");
    assert!(near(odds.items[&worked.id(LAMP)].any, 0.75), "{odds:?}");
    assert!(near(odds.items[&worked.id(STONE)].any, 0.25), "{odds:?}");
    let outcomes = worked.outcomes().unwrap();
    assert_eq!(outcomes.len(), 2);
    assert!(
        near(outcomes[0].1, 0.75),
        "the most frequent first: {outcomes:?}"
    );
}

/// What follows a `last` is read only when it did not give.
#[test]
fn a_last_hides_what_follows_as_often_as_it_gives() {
    let last = LootEntry {
        last: true,
        ..half(LAMP)
    };
    let worked = Worked::of(vec![last, half(STONE)], Vec::new());
    let odds = worked.odds();
    assert!(near(odds.nothing, 0.25), "{odds:?}");
    assert!(near(odds.items[&worked.id(STONE)].mean, 0.25), "{odds:?}");
    assert!(near(odds.items[&worked.id(LAMP)].mean, 0.5), "{odds:?}");
    assert!(
        worked
            .outcomes()
            .unwrap()
            .iter()
            .all(|(drawn, _)| drawn.len() < 2),
        "never both"
    );
}

/// A table read a number of times drawn between two, `itself` in it, and an entry that asks for another way.
fn mixed() -> (Vec<LootEntry>, Vec<LootEntry>) {
    let several = LootEntry {
        item: None,
        table: Some("ns:shared".to_owned()),
        count: LootCount { least: 0, most: 3 },
        chance: 700,
        ..item(LAMP)
    };
    let washed = LootEntry {
        when: Some(LootWhen {
            by: vec![Way::Washed],
            ..LootWhen::default()
        }),
        ..item(STONE)
    };
    let itself = LootEntry {
        item: None,
        itself: true,
        chance: 300,
        last: true,
        ..item(LAMP)
    };
    let few = LootEntry {
        count: LootCount { least: 1, most: 2 },
        ..half(LAMP)
    };
    (vec![several, washed], vec![itself, few])
}

/// Drawn a great many times, what comes is what was worked out: the two read one list in one way.
#[test]
fn many_draws_come_to_what_is_worked_out() {
    const TIMES: u32 = 200_000;
    let (entries, shared) = mixed();
    let worked = Worked::of(entries, shared);
    let odds = worked.odds();
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut draw = |under: u32| {
        seed = game_worldgen::splitmix64(seed);
        u32::try_from(seed % u64::from(under)).unwrap()
    };
    let (mut empty, mut sums) = (0_u32, BTreeMap::<ItemTypeId, (u32, u32)>::new());
    for _ in 0..TIMES {
        let mut drawn = Drawn::new();
        worked.asked(|asked| worked.rules.draw(asked, None, &mut draw, &mut drawn));
        empty += u32::from(drawn.is_empty());
        for (item, count) in drawn {
            let sum = sums.entry(item).or_default();
            *sum = (sum.0 + count, sum.1 + 1);
        }
    }
    let part = |count: u32| f64::from(count) / f64::from(TIMES);
    // Of so many draws, a share is off by 0.0011 at the most, give or take: ten times that is never met.
    assert!((part(empty) - odds.nothing).abs() < 0.012, "{odds:?}");
    assert_eq!(sums.len(), odds.items.len());
    for (item, share) in &odds.items {
        let (sum, any) = sums[item];
        assert!((part(any) - share.any).abs() < 0.012, "{share:?}");
        assert!((part(sum) - share.mean).abs() < 0.03, "{share:?}");
    }
    // The outcomes are all there is, and agree with the averages.
    let outcomes = worked.outcomes().unwrap();
    let all: f64 = outcomes.iter().map(|(_, often)| often).sum();
    assert!(near(all, 1.0), "{all}");
    for (item, share) in &odds.items {
        let each = outcomes
            .iter()
            .map(|(drawn, often)| f64::from(drawn.get(item).copied().unwrap_or(0)) * often);
        assert!(near(each.sum(), share.mean));
    }
}

/// Past what is told apart, the averages are still worked out.
#[test]
fn too_many_outcomes_leave_the_averages() {
    let many = |name: &str| LootEntry {
        count: LootCount { least: 0, most: 40 },
        ..item(name)
    };
    let worked = Worked::of(vec![many(LAMP), many(STONE)], Vec::new());
    assert_eq!(worked.outcomes(), None);
    assert!(near(worked.odds().items[&worked.id(LAMP)].mean, 20.0));
}

/// What a block without `drops` gives is its own item, always; a table that is not there gives nothing.
#[test]
fn a_block_that_says_nothing_gives_itself() {
    let worked = Worked::of(Vec::new(), Vec::new());
    let registry = &worked.loaded.registry;
    let asked = Asked {
        registry,
        block: registry.id_of("mossholm_survival:oak_planks").unwrap(),
        way: Way::Broken,
        tool: None,
        more: 0,
        biomes: &BlockBiomes::default,
    };
    let odds = worked.rules.odds(&asked, None);
    assert!(near(odds.nothing, 0.0) && odds.items.len() == 1, "{odds:?}");
    let none = worked.rules.odds(&asked, Some("ns:none"));
    assert!(near(none.nothing, 1.0) && none.items.is_empty(), "{none:?}");
}
