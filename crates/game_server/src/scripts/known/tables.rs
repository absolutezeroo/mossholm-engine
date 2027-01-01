//! The loot tables as scripts read them and draw from them (ADR 0092): what the packs say once they changed each other's,
//! and what comes out of one. Nothing is made here: what a script draws it gives itself, by the commands there are.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher as _, BuildHasherDefault, DefaultHasher, RandomState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy::prelude::Resource;
use game_content::blocks::{LootChoice as SaidChoice, LootEntry as Said, Way};
use game_content::items::ItemRegistry;
use game_content::loot::{LootTable, PackLoot};
use game_script::{LootChoice, LootDrawn, LootEntry};
use game_voxel::{BlockId, BlockPos, BlockRegistry};

use super::PAGE;
use crate::loot::{Asked, Drawn, LootRules};
use crate::world::{BlockBiomes, ChunkGenerator, PackWorldgen};

/// The choices that one page of entries holds at most, unless one entry has more: a script writes a table for each.
const CHOICES: usize = 256;

/// The tables of a world's packs.
#[derive(Default)]
pub struct LootTables {
    tables: BTreeMap<String, LootTable>,
    groups: BTreeMap<String, BTreeSet<String>>,
    rules: LootRules,
    /// From a seed no client knows, a new one at each start; without it, the same numbers each time.
    chances: Option<RandomState>,
    /// How many numbers were drawn: counted though a script only reads, as a world is asked through a shared reference.
    calls: AtomicU64,
}

/// Those of the world that runs, as its scripts are lent them.
#[derive(Resource, Clone)]
pub(crate) struct WorldTables(pub Arc<LootTables>);

impl LootTables {
    /// `loot`, whose `rules` are on the blocks and the items of the world.
    pub(crate) fn new(loot: &PackLoot, rules: LootRules) -> Self {
        Self {
            chances: Some(RandomState::new()),
            ..Self::certain(loot, rules)
        }
    }

    /// Those of the packs of `content` on the blocks of `registry`, which give the same each time they are drawn from: for
    /// the tests of mods.
    #[must_use]
    pub fn of_packs(registry: &BlockRegistry, content: &PackWorldgen) -> Self {
        let land = content.merged.as_ref().unwrap_or(&content.settings);
        let loot = &content.content.loot;
        let rules = LootRules::new(loot, registry, &content.content.items, land);
        Self::certain(loot, rules)
    }

    fn certain(loot: &PackLoot, rules: LootRules) -> Self {
        Self {
            tables: loot.tables.clone(),
            groups: loot.groups.clone(),
            rules,
            chances: None,
            calls: AtomicU64::new(0),
        }
    }

    /// The names of the tables, those after `after`.
    #[must_use]
    pub fn all(&self, after: Option<&str>) -> Vec<String> {
        page(self.tables.keys(), after)
    }

    /// Those of the group `group`, after `after`.
    #[must_use]
    pub fn in_group(&self, group: &str, after: Option<&str>) -> Vec<String> {
        page(self.groups.get(group).into_iter().flatten(), after)
    }

    /// The entries of `table` past the first `after`: one at least where any is left.
    #[must_use]
    pub fn entries(&self, table: &str, after: u32) -> Option<Vec<LootEntry>> {
        let entries = self.tables.get(table)?.entries.iter();
        let after = usize::try_from(after).unwrap_or(usize::MAX);
        let mut choices = 0;
        let held = entries.skip(after).take(PAGE).take_while(|said| {
            let is_first = choices == 0;
            // One that has none counts too, so that the first is the first alone.
            choices += said.one_of.len().max(1);
            is_first || choices <= CHOICES
        });
        Some(held.map(entry).collect())
    }

    /// What comes out of `table` this time, in the biomes that `land` has at the cell `at` and with `tool` in hand, and how
    /// many entries were looked at for it.
    #[must_use]
    pub fn draw(
        &self,
        table: &str,
        (registry, items): (&BlockRegistry, &ItemRegistry),
        (at, land): (Option<(i32, i32, i32)>, Option<&ChunkGenerator>),
        tool: Option<&str>,
    ) -> Option<(Vec<LootDrawn>, u32)> {
        if !self.tables.contains_key(table) {
            return None;
        }
        let cell = at.map(|(x, y, z)| BlockPos { x, y, z });
        let place = cell.filter(|cell| cell.is_in_world()).zip(land);
        let found = OnceCell::new();
        let biomes = || {
            *found.get_or_init(|| {
                place.map_or_else(BlockBiomes::default, |(cell, land)| land.biomes_at(cell))
            })
        };
        let asked = Asked {
            registry,
            // No block goes: what asks for one gives nothing.
            block: BlockId::AIR,
            way: Way::Changed,
            tool: tool.and_then(|tool| items.id_of(tool)),
            more: 0,
            biomes: &biomes,
        };
        let mut drawn = Drawn::new();
        let mut number = |under: u32| self.number(under);
        let looked = (self.rules).draw_counted(&asked, table, &mut number, &mut drawn);
        let named = drawn.into_iter().filter(|&(_, count)| count > 0);
        let named = named.filter_map(|(item, count)| {
            let item = items.get(item)?.name.clone();
            Some(LootDrawn { item, count })
        });
        Some((named.collect(), looked))
    }

    /// A number under `under`, a new one at each call.
    fn number(&self, under: u32) -> u32 {
        let call = self.calls.fetch_add(1, Ordering::Relaxed);
        let drawn = match &self.chances {
            Some(chances) => chances.hash_one(call),
            None => BuildHasherDefault::<DefaultHasher>::default().hash_one(call),
        };
        u32::try_from(drawn % u64::from(under.max(1))).unwrap_or(0)
    }
}

/// A page of `names`, in their order: those after `after`.
fn page<'a>(names: impl Iterator<Item = &'a String>, after: Option<&str>) -> Vec<String> {
    let past = names.skip_while(|name| after.is_some_and(|after| name.as_str() <= after));
    past.take(PAGE).cloned().collect()
}

fn entry(said: &Said) -> LootEntry {
    LootEntry {
        name: said.name.clone(),
        item: said.item.clone(),
        table: said.table.clone(),
        itself: said.itself,
        choices: said.one_of.iter().map(choice).collect(),
        least: said.count.least.into(),
        most: said.count.most.into(),
        chance: said.chance.into(),
        conditional: said.when.is_some(),
        improved: said.improved,
        last: said.last,
    }
}

fn choice(said: &SaidChoice) -> LootChoice {
    LootChoice {
        item: said.item.clone(),
        table: said.table.clone(),
        itself: said.itself,
        least: said.count.least.into(),
        most: said.count.most.into(),
        weight: said.weight.into(),
        conditional: said.when.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use game_content::blocks::{LootCount, LootTool, LootWhen};
    use game_content::test_support::shipped;

    use super::*;
    use crate::loot::tests::{item, rules_of};

    const STONE: &str = "mossholm_survival:stone";
    const PICK: &str = "mossholm_survival:wooden_pickaxe";

    /// `ns:chest` gives three stones, one more to who holds a pick, and from `ns:more`; `ns:more` is empty. `ns:chest` is in
    /// the group `ns:found`.
    fn tables() -> LootTables {
        let with_pick = LootWhen {
            tool: Some(LootTool::Item(PICK.to_owned())),
            ..LootWhen::default()
        };
        let three = LootEntry {
            count: LootCount { least: 3, most: 3 },
            name: Some("stones".to_owned()),
            ..item(STONE)
        };
        let one_more = LootEntry {
            when: Some(with_pick),
            ..item(STONE)
        };
        let itself = LootEntry {
            item: None,
            itself: true,
            ..item(STONE)
        };
        let more = LootEntry {
            item: None,
            table: Some("ns:more".to_owned()),
            ..item(STONE)
        };
        let chest = vec![three, one_more, itself, more];
        let found = BTreeSet::from(["ns:chest".to_owned()]);
        let loot = PackLoot {
            tables: BTreeMap::from([
                ("ns:chest".to_owned(), LootTable { entries: chest }),
                (
                    "ns:more".to_owned(),
                    LootTable {
                        entries: Vec::new(),
                    },
                ),
            ]),
            groups: BTreeMap::from([("ns:found".to_owned(), found)]),
            ..PackLoot::default()
        };
        LootTables::new(&loot, rules_of(&loot))
    }

    type LootEntry = Said;
    type LootChoice = SaidChoice;

    #[test]
    fn tables_are_listed_by_name_and_by_group() {
        let tables = tables();
        assert_eq!(tables.all(None), ["ns:chest", "ns:more"]);
        assert_eq!(tables.all(Some("ns:chest")), ["ns:more"]);
        assert_eq!(tables.in_group("ns:found", None), ["ns:chest"]);
        assert!(tables.in_group("ns:found", Some("ns:chest")).is_empty());
        assert!(tables.in_group("ns:none", None).is_empty());
    }

    #[test]
    fn a_table_is_told_entry_by_entry() {
        let tables = tables();
        let entries = tables.entries("ns:chest", 0).unwrap();
        assert_eq!(entries.len(), 4);
        let stones = &entries[0];
        assert_eq!(stones.name.as_deref(), Some("stones"));
        assert_eq!(
            (stones.item.as_deref(), stones.least, stones.most),
            (Some(STONE), 3, 3)
        );
        assert_eq!((stones.chance, stones.conditional), (1000, false));
        assert!(entries[1].conditional && entries[2].itself);
        assert_eq!(entries[3].table.as_deref(), Some("ns:more"));
        assert_eq!(tables.entries("ns:chest", 3).unwrap().len(), 1);
        // Past its end, or empty, is not the same as no table.
        assert!(tables.entries("ns:chest", u32::MAX).unwrap().is_empty());
        assert!(tables.entries("ns:more", 0).unwrap().is_empty());
        assert!(tables.entries("ns:none", 0).is_none());
    }

    #[test]
    fn what_is_drawn_is_told_by_item() {
        let (tables, loaded) = (tables(), shipped());
        let content = (&loaded.registry, &loaded.items);
        let draw = |table, tool| {
            let (drawn, _) = tables.draw(table, content, (None, None), tool)?;
            Some(Vec::from_iter(
                drawn.into_iter().map(|one| (one.item, one.count)),
            ))
        };
        let stones = |count| Some(vec![(STONE.to_owned(), count)]);
        assert_eq!(draw("ns:chest", None), stones(3));
        assert_eq!(draw("ns:chest", Some(PICK)), stones(4));
        // An item that there is not is no tool.
        assert_eq!(draw("ns:chest", Some("ns:none")), stones(3));
        assert_eq!(draw("ns:more", None), Some(Vec::new()));
        assert_eq!(draw("ns:none", None), None);
    }

    /// What a draw looks at is counted, every choice of each thing it chooses too, as are the tables it reads in turn.
    #[test]
    fn a_draw_is_counted_by_what_it_looks_at() {
        let choice = || LootChoice {
            item: Some(STONE.to_owned()),
            weight: 1,
            ..LootChoice::default()
        };
        let several = LootEntry {
            item: None,
            one_of: vec![choice(), choice(), choice()],
            count: LootCount { least: 5, most: 5 },
            ..item(STONE)
        };
        let again = LootEntry {
            item: None,
            table: Some("ns:several".to_owned()),
            count: LootCount { least: 2, most: 2 },
            ..item(STONE)
        };
        let entries = |one| LootTable { entries: vec![one] };
        let loot = PackLoot {
            tables: BTreeMap::from([
                ("ns:again".to_owned(), entries(again)),
                ("ns:several".to_owned(), entries(several)),
            ]),
            ..PackLoot::default()
        };
        let (tables, loaded) = (LootTables::new(&loot, rules_of(&loot)), shipped());
        let content = (&loaded.registry, &loaded.items);
        let looked = |table| tables.draw(table, content, (None, None), None).unwrap().1;
        // The entry and its three choices, then for each of five the three and the one that gives.
        assert_eq!(looked("ns:several"), 4 + 5 * 4);
        assert_eq!(looked("ns:again"), 1 + 2 * 24);
    }

    /// A page ends before it holds more choices than a script has the steps to read, and the next goes on from there.
    #[test]
    fn a_page_of_entries_is_bounded_by_their_choices() {
        let several = LootEntry {
            item: None,
            one_of: vec![LootChoice::default(); 64],
            ..item(STONE)
        };
        let table = LootTable {
            entries: vec![several; 10],
        };
        let loot = PackLoot {
            tables: BTreeMap::from([("ns:many".to_owned(), table)]),
            ..PackLoot::default()
        };
        let tables = LootTables::certain(&loot, LootRules::default());
        let held = |after| tables.entries("ns:many", after).unwrap().len();
        assert_eq!((held(0), held(4), held(8), held(10)), (4, 4, 2, 0));
    }

    /// A chance is a new one at each draw.
    #[test]
    fn two_draws_are_two_chances() {
        let one_in_two = LootEntry {
            chance: 500,
            ..item(STONE)
        };
        let table = LootTable {
            entries: vec![one_in_two],
        };
        let loot = PackLoot {
            tables: BTreeMap::from([("ns:coin".to_owned(), table)]),
            ..PackLoot::default()
        };
        let loaded = shipped();
        let tables = LootTables::certain(&loot, rules_of(&loot));
        let content = (&loaded.registry, &loaded.items);
        let came = (0..200).filter(|_| {
            let drawn = tables.draw("ns:coin", content, (None, None), None);
            !drawn.unwrap().0.is_empty()
        });
        assert!((50..150).contains(&came.count()));
    }
}
