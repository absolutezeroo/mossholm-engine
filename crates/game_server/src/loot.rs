//! What comes out of a block that goes (ADR 0092): the packs' `drops` and `crafting/loot/` on the world's blocks and
//! items ([`LootRules`]), and the drawing of one block's. Nothing is made here: `inventory` says which blocks
//! went, with which tool in the hand, and makes the stacks. It gives the numbers drawn too, so that no client
//! can tell or try them again.
//!
//! Whoever writes a table may see how it is read, entry by entry ([`explain`]): the same reading, told
//! step by step ([`Step`]).

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::Resource;
use game_content::blocks::{ALWAYS, Drops, LootChoice, LootEntry, LootTool, LootWhen, Way};
use game_content::items::ItemRegistry;
use game_content::loot::PackLoot;
use game_content::worldgen::WorldgenSettings;
use game_sim::placements_in;
use game_voxel::{BlockId, BlockRegistry, ItemTypeId, registry::BlockType};

use crate::world::BlockBiomes;

pub mod explain;
mod odds;
pub mod yields;

/// How deep a table may name another as it is read: the content's loader holds them far under it.
const MAX_DEPTH: u32 = 16;

/// What each block of the world gives.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct LootRules {
    blocks: BTreeMap<BlockType, Given>,
    /// The item of each block that has one.
    itself: BTreeMap<BlockType, ItemTypeId>,
    /// The lists of the tables, then those of the blocks and of what gives one of several.
    lists: Vec<Vec<Entry>>,
    /// The tables, each by its list.
    tables: BTreeMap<String, usize>,
}

/// What a block says it gives; its own item when it says nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Given {
    Nothing,
    List(usize),
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Entry {
    what: What,
    least: u16,
    most: u16,
    /// In a thousand.
    chance: u16,
    /// Among the choices it is one of; 0 for an entry read by itself.
    weight: u16,
    when: Option<When>,
    last: bool,
    /// What the tool carries has it give more.
    improved: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum What {
    Itself,
    Item(ItemTypeId),
    List(usize),
    /// One entry of this list.
    OneOf(usize),
}

/// What an entry asks: all of it.
#[derive(Clone, PartialEq, Eq, Debug)]
struct When {
    /// Any of these in the hand that broke it.
    tools: Option<BTreeSet<ItemTypeId>>,
    /// The values that each of these properties may have, by name: the blocks that share a table do not
    /// number theirs alike.
    state: BTreeMap<String, Vec<String>>,
    /// Empty: any way.
    by: Vec<Way>,
    places: Option<Places>,
    not: Option<Box<When>>,
}

/// Some biomes, by their numbers in the world's settings.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Places {
    surface: BTreeSet<u8>,
    caves: BTreeSet<u8>,
}

impl Places {
    /// Those of `biomes`, by their names in `land` or by the tags they have there: none of a cave has any.
    pub(crate) fn of(biomes: &[String], land: &WorldgenSettings) -> Self {
        let numbers = |named: &mut dyn Iterator<Item = bool>| -> BTreeSet<u8> {
            (0..=u8::MAX)
                .zip(named)
                .filter_map(|(number, named)| named.then_some(number))
                .collect()
        };
        let caves = land.caves.iter().flat_map(|caves| &caves.biomes);
        Self {
            surface: numbers(
                &mut (land.biomes.iter())
                    .map(|biome| biomes.iter().any(|wanted| biome.is_named(wanted))),
            ),
            caves: numbers(&mut caves.map(|biome| biomes.contains(&biome.name))),
        }
    }

    /// Those of the land, not of the caves.
    pub(crate) fn of_the_land(&self) -> impl Iterator<Item = u8> {
        self.surface.iter().copied()
    }

    /// Whether a place whose biomes are these is in one of them.
    pub(crate) fn has(&self, BlockBiomes { surface, cave }: BlockBiomes) -> bool {
        surface.is_some_and(|biome| self.surface.contains(&biome))
            || cave.is_some_and(|biome| self.caves.contains(&biome))
    }
}

/// All there is, in thousandths of a percent: what [`Asked::more`] is counted in.
pub(crate) const WHOLE: u32 = 100_000;

/// A block that goes, as its list is asked.
pub(crate) struct Asked<'a> {
    pub registry: &'a BlockRegistry,
    pub block: BlockId,
    pub way: Way,
    /// What the player who broke it holds.
    pub tool: Option<ItemTypeId>,
    /// How much more the entries that say so give, for what that tool carries, in thousandths of a percent.
    pub more: u32,
    /// The biomes of its place: worked out when an entry asks.
    pub biomes: &'a dyn Fn() -> BlockBiomes,
}

/// What came out of some blocks: how many of each item.
pub(crate) type Drawn = BTreeMap<ItemTypeId, u32>;

/// Where an entry is: the list it is in, how deep that one was named, and its place there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Place {
    list: usize,
    depth: u32,
    entry: usize,
}

impl Place {
    fn came(self, came: Came<'_>) -> Step<'_> {
        Step { at: self, came }
    }
}

/// An entry read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Step<'a> {
    at: Place,
    came: Came<'a>,
}

/// What came of an entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Came<'a> {
    /// Passed over: this, that it asks first, is not so.
    Barred(Unmet<'a>),
    /// Its chance missed, on this number.
    Missed { drawn: u32 },
    /// Of the choices left it is the one, on this number of all they weigh.
    Chosen { drawn: u32, of: u32 },
    /// It gives `count`, and what its table does is read next. The numbers drawn for its chance and its count,
    /// where one was.
    Gave {
        chance: Option<u32>,
        more: Option<u32>,
        count: u32,
    },
    /// It gave and is the `last`: these after it are not read.
    Stopped { left: usize },
}

/// What an entry asks that is not so.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Unmet<'a> {
    Way(&'a [Way]),
    Tool(&'a BTreeSet<ItemTypeId>),
    State(&'a str, &'a [String]),
    Biome(&'a Places),
    /// All that its `not` says is so.
    Not,
}

impl LootRules {
    /// The item of the block `block`, when it has one.
    pub(crate) fn own_item(&self, registry: &BlockRegistry, block: BlockId) -> Option<ItemTypeId> {
        self.itself.get(&registry.block_type(block)?).copied()
    }

    /// `loot` on the blocks of `registry`, `items` and the biomes of `land`. What these lack gives nothing:
    /// the content's loader checked its own.
    pub fn new(
        loot: &PackLoot,
        registry: &BlockRegistry,
        items: &ItemRegistry,
        land: &WorldgenSettings,
    ) -> Self {
        let tables = loot.tables.keys().cloned().zip(0..).collect();
        let mut rules = Self {
            tables,
            ..Self::default()
        };
        let names = Names { loot, items, land };
        // Theirs first, at the numbers they are known by: reading one may add the lists of its choices.
        rules.lists.resize(loot.tables.len(), Vec::new());
        for (at, table) in loot.tables.values().enumerate() {
            let list = rules.list(&table.entries, &names);
            if let Some(empty) = rules.lists.get_mut(at) {
                *empty = list;
            }
        }
        for (name, drops) in &loot.blocks {
            let Some(block) = registry.type_of(name) else {
                continue;
            };
            let given = match drops {
                Drops::Itself => continue,
                Drops::Nothing => Given::Nothing,
                Drops::Table(table) => {
                    (rules.tables.get(table)).map_or(Given::Nothing, |&list| Given::List(list))
                }
                Drops::Entries(entries) => {
                    let list = rules.list(entries, &names);
                    rules.lists.push(list);
                    Given::List(rules.lists.len() - 1)
                }
            };
            rules.blocks.insert(block, given);
        }
        let types: BTreeSet<BlockType> = (registry.ids())
            .filter_map(|id| registry.block_type(id))
            .collect();
        rules.itself = (types.into_iter())
            .filter_map(|block| Some((block, items.of_block(registry.type_name(block)?)?)))
            .collect();
        rules
    }

    /// `entries` as they are read; the lists of their choices are added to the others.
    fn list(&mut self, entries: &[LootEntry], names: &Names<'_>) -> Vec<Entry> {
        let mut list = Vec::with_capacity(entries.len());
        for entry in entries {
            let what = if entry.one_of.is_empty() {
                let (item, table) = (entry.item.as_deref(), entry.table.as_deref());
                self.what(entry.itself, item, table, names)
            } else {
                let choices = entry.one_of.iter();
                let choices = choices.filter_map(|choice| self.choice(choice, names));
                let choices: Vec<Entry> = choices.collect();
                self.lists.push(choices);
                Some(What::OneOf(self.lists.len() - 1))
            };
            let Some(what) = what else {
                continue;
            };
            list.push(Entry {
                what,
                least: entry.count.least,
                most: entry.count.most,
                chance: entry.chance,
                weight: 0,
                when: entry.when.as_ref().map(|when| names.when(when)),
                last: entry.last,
                improved: entry.improved,
            });
        }
        list
    }

    fn choice(&self, choice: &LootChoice, names: &Names<'_>) -> Option<Entry> {
        let (item, table) = (choice.item.as_deref(), choice.table.as_deref());
        Some(Entry {
            what: self.what(choice.itself, item, table, names)?,
            least: choice.count.least,
            most: choice.count.most,
            chance: ALWAYS,
            weight: choice.weight,
            when: choice.when.as_ref().map(|when| names.when(when)),
            last: false,
            improved: false,
        })
    }

    fn what(
        &self,
        itself: bool,
        item: Option<&str>,
        table: Option<&str>,
        names: &Names<'_>,
    ) -> Option<What> {
        Some(if itself {
            What::Itself
        } else if let Some(item) = item {
            What::Item(names.items.id_of(item)?)
        } else {
            What::List(*self.tables.get(table?)?)
        })
    }

    /// Adds to `drawn` what comes out of the block `asked`, as its file says or as the table `table` does.
    /// `draw(n)` gives a number under `n`, a new one at each call.
    pub(crate) fn draw(
        &self,
        asked: &Asked<'_>,
        table: Option<&str>,
        draw: &mut impl FnMut(u32) -> u32,
        drawn: &mut Drawn,
    ) {
        self.draw_told(asked, table, draw, drawn, &mut |_| {});
    }

    /// [`draw`](Self::draw), and how many entries and choices were looked at for it: what the work of it is counted by,
    /// for who may ask for it again and again.
    pub(crate) fn draw_counted(
        &self,
        asked: &Asked<'_>,
        table: &str,
        draw: &mut impl FnMut(u32) -> u32,
        drawn: &mut Drawn,
    ) -> u32 {
        let mut looked = 0_u32;
        self.draw_told(asked, Some(table), draw, drawn, &mut |step| {
            looked = looked.saturating_add(self.looked_at(step));
        });
        looked
    }

    /// How many entries and choices `step` is the end of looking at: every choice is, for one that is drawn among them.
    fn looked_at(&self, Step { at, came }: Step<'_>) -> u32 {
        let list = |list: usize| self.lists.get(list).map_or(&[][..], Vec::as_slice);
        let count = match came {
            Came::Barred(_) | Came::Missed { .. } => 1,
            Came::Chosen { .. } => list(at.list).len(),
            Came::Gave { .. } => match list(at.list).get(at.entry).map(|entry| entry.what) {
                Some(What::OneOf(choices)) => 1 + list(choices).len(),
                _ => 1,
            },
            Came::Stopped { .. } => 0,
        };
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// [`draw`](Self::draw), each entry read being told to `tell`: it changes nothing to what comes out.
    fn draw_told<'r>(
        &'r self,
        asked: &Asked<'_>,
        table: Option<&str>,
        draw: &mut impl FnMut(u32) -> u32,
        drawn: &mut Drawn,
        tell: &mut impl FnMut(Step<'r>),
    ) {
        let Some(block) = asked.registry.block_type(asked.block) else {
            return;
        };
        let given = match table {
            Some(table) => self.tables.get(table).map(|&list| Given::List(list)),
            None => match self.blocks.get(&block) {
                Some(&given) => Some(given),
                None => {
                    self.add_itself(asked, block, 1, drawn);
                    None
                }
            },
        };
        if let Some(Given::List(list)) = given {
            self.read((asked, block), (list, 0), draw, drawn, tell);
        }
    }

    fn read<'r>(
        &'r self,
        (asked, block): (&Asked<'_>, BlockType),
        (list, depth): (usize, u32),
        draw: &mut impl FnMut(u32) -> u32,
        drawn: &mut Drawn,
        tell: &mut impl FnMut(Step<'r>),
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        let entries = self.lists.get(list).map_or(&[][..], Vec::as_slice);
        for (number, entry) in entries.iter().enumerate() {
            let at = Place {
                list,
                depth,
                entry: number,
            };
            if let Some(unmet) = (entry.when.as_ref()).and_then(|when| when.unmet(asked, block)) {
                tell(at.came(Came::Barred(unmet)));
                continue;
            }
            let chance = (entry.chance < ALWAYS).then(|| draw(ALWAYS.into()));
            if let Some(drawn) = chance.filter(|&drawn| drawn >= u32::from(entry.chance)) {
                tell(at.came(Came::Missed { drawn }));
                continue;
            }
            self.give((asked, block), (entry, at, chance), draw, drawn, tell);
            if entry.last {
                let left = entries.len() - number - 1;
                tell(at.came(Came::Stopped { left }));
                break;
            }
        }
    }
}

impl LootRules {
    /// Gives what `entry` does, met and drawn.
    fn give<'r>(
        &'r self,
        (asked, block): (&Asked<'_>, BlockType),
        (entry, at, chance): (&'r Entry, Place, Option<u32>),
        draw: &mut impl FnMut(u32) -> u32,
        drawn: &mut Drawn,
        tell: &mut impl FnMut(Step<'r>),
    ) {
        let more = match u32::from(entry.most.saturating_sub(entry.least)) {
            0 => None,
            more => Some(draw(more + 1)),
        };
        let count = u32::from(entry.least).saturating_add(more.unwrap_or(0));
        let count = match entry.what {
            // Never the block's own item, whatever names it: it would be made by placing it.
            What::Item(item) if entry.improved && self.itself.get(&block) != Some(&item) => {
                with_more(count, asked.more, draw)
            }
            _ => count,
        };
        tell(at.came(Came::Gave {
            chance,
            more,
            count,
        }));
        let deeper = at.depth + 1;
        match entry.what {
            What::Itself => self.add_itself(asked, block, count, drawn),
            What::Item(item) => add(drawn, Some(&item), count),
            What::List(list) => {
                for _ in 0..count {
                    self.read((asked, block), (list, deeper), draw, drawn, tell);
                }
            }
            What::OneOf(list) => {
                self.choose((asked, block), (list, deeper), count, draw, drawn, tell);
            }
        }
    }

    /// Gives one entry of `list`, `count` times over, each drawn by what they weigh among those that what they
    /// ask lets in; nothing when none is.
    fn choose<'r>(
        &'r self,
        (asked, block): (&Asked<'_>, BlockType),
        (list, depth): (usize, u32),
        count: u32,
        draw: &mut impl FnMut(u32) -> u32,
        drawn: &mut Drawn,
        tell: &mut impl FnMut(Step<'r>),
    ) {
        if depth > MAX_DEPTH || count == 0 {
            return;
        }
        let entries = self.lists.get(list).map_or(&[][..], Vec::as_slice);
        // Asked once: the block that goes is the same each time.
        let mut left: Vec<(Place, &'r Entry)> = Vec::with_capacity(entries.len());
        for (number, entry) in entries.iter().enumerate() {
            let at = Place {
                list,
                depth,
                entry: number,
            };
            match (entry.when.as_ref()).and_then(|when| when.unmet(asked, block)) {
                Some(unmet) => tell(at.came(Came::Barred(unmet))),
                None => left.push((at, entry)),
            }
        }
        let of: u32 = left.iter().map(|(_, entry)| u32::from(entry.weight)).sum();
        if of == 0 {
            return;
        }
        for _ in 0..count {
            let number = draw(of);
            let mut under = 0;
            let chosen = left.iter().find(|(_, entry)| {
                under += u32::from(entry.weight);
                number < under
            });
            if let Some(&(at, entry)) = chosen {
                tell(at.came(Came::Chosen { drawn: number, of }));
                self.give((asked, block), (entry, at, None), draw, drawn, tell);
            }
        }
    }

    /// `count` times the item of the block that goes: as many as were placed to make it.
    fn add_itself(&self, asked: &Asked<'_>, block: BlockType, count: u32, drawn: &mut Drawn) {
        let placed = placements_in(asked.registry, asked.block);
        add(drawn, self.itself.get(&block), count.saturating_mul(placed));
    }
}

/// `count`, and `more` thousandths of a percent of it: what is under one comes that often.
fn with_more(count: u32, more: u32, draw: &mut impl FnMut(u32) -> u32) -> u32 {
    if more == 0 || count == 0 {
        return count;
    }
    let added = u64::from(count) * u64::from(more);
    let (whole, rest) = (added / u64::from(WHOLE), added % u64::from(WHOLE));
    let one = rest > 0 && u64::from(draw(WHOLE)) < rest;
    let added = u32::try_from(whole + u64::from(one)).unwrap_or(u32::MAX);
    count.saturating_add(added)
}

fn add(drawn: &mut Drawn, item: Option<&ItemTypeId>, count: u32) {
    if let Some(&item) = item.filter(|_| count > 0) {
        let sum = drawn.entry(item).or_default();
        *sum = sum.saturating_add(count);
    }
}

/// What the names of the packs' files are looked for in.
struct Names<'a> {
    loot: &'a PackLoot,
    items: &'a ItemRegistry,
    land: &'a WorldgenSettings,
}

impl Names<'_> {
    fn when(&self, when: &LootWhen) -> When {
        When {
            tools: when.tool.as_ref().map(|tool| self.tools(tool)),
            state: (when.state.iter())
                .map(|(property, values)| (property.clone(), values.0.clone()))
                .collect(),
            by: when.by.clone(),
            places: (!when.biomes.is_empty()).then(|| Places::of(&when.biomes, self.land)),
            not: when.not.as_ref().map(|not| Box::new(self.when(not))),
        }
    }

    fn tools(&self, tool: &LootTool) -> BTreeSet<ItemTypeId> {
        match tool {
            LootTool::Item(item) => self.items.id_of(item).into_iter().collect(),
            LootTool::Tag(tag) => (self.loot.tags.items(tag).into_iter().flatten())
                .filter_map(|item| self.items.id_of(item))
                .collect(),
            LootTool::Class(wanted) => (self.items.iter())
                .filter(|(_, item)| item.is_tool(&wanted.class, wanted.tier))
                .map(|(id, _)| id)
                .collect(),
        }
    }
}

impl When {
    /// The first of what it asks that is not so, the biomes last since they are worked out; `None` when all is.
    fn unmet(&self, asked: &Asked<'_>, block: BlockType) -> Option<Unmet<'_>> {
        if !self.by.is_empty() && !self.by.contains(&asked.way) {
            return Some(Unmet::Way(&self.by));
        }
        if let Some(tools) = &self.tools
            && !asked.tool.is_some_and(|tool| tools.contains(&tool))
        {
            return Some(Unmet::Tool(tools));
        }
        for (property, values) in &self.state {
            let number = asked.registry.property_id(block, property);
            let value = number.and_then(|number| asked.registry.value_name(asked.block, number));
            if !value.is_some_and(|value| values.iter().any(|wanted| wanted == value)) {
                return Some(Unmet::State(property, values));
            }
        }
        if let Some(places) = &self.places
            && !places.has((asked.biomes)())
        {
            return Some(Unmet::Biome(places));
        }
        let not = self.not.as_ref()?;
        not.unmet(asked, block).is_none().then_some(Unmet::Not)
    }
}

#[cfg(test)]
pub(crate) mod tests;
