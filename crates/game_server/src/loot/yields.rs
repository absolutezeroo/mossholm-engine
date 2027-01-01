//! What every block and every table gives on average, kept in a file, and what a later version of the packs changes
//! of it ([`changes`]): a table that many blocks share is changed in one line, and felt everywhere.
//!
//! What something gives hangs on what its entries ask: only the tools, biomes and states that they name are told apart
//! ([`Situation`]), any other being as none. Two versions may name different ones, so each is asked what it gives where
//! the other tells something apart.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use game_content::blocks::{ALWAYS, LootEntry, Way};
use game_content::items::ItemRegistry;
use game_content::worldgen::WorldgenSettings;
use game_sim::mining_outcome;
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};
use game_worldgen::splitmix64;
use serde::{Deserialize, Serialize};

use super::explain::{rounded, some};
use super::{Asked, Given, LootRules, Places, What, When};
use crate::world::{BlockBiomes, PackWorldgen};

/// Version of the file's form: one of another version is refused, never misread.
pub const YIELDS_FORMAT: u32 = 1;
/// The most situations told apart for one block: what its entries ask, multiplied. Past it the states are not.
const MAX_SITUATIONS: usize = 4_096;
/// What a table is called, before its name; a block is called by its name alone.
const TABLE: &str = "the table ";
/// A change smaller than this, of 1,000 that go, is the rounding of the file.
const SAME: f64 = 0.002;

/// What all the blocks and tables of a set of packs give ([`Yields::of`]).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Yields {
    pub format: u32,
    /// Each block type, by name.
    pub blocks: BTreeMap<String, Gives>,
    /// Each table, as read for no block: what its creatures leave.
    pub tables: BTreeMap<String, Gives>,
}

/// What one of them gives.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gives {
    /// The tables it gives from, whatever their depth.
    pub through: BTreeSet<String>,
    /// A digest of a table's own entries: what tells that it was changed from one that feels another's change.
    #[serde(default)]
    pub says: String,
    pub yields: Vec<Yield>,
}

/// What comes in some situations that are all alike.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Yield {
    pub ways: BTreeSet<String>,
    /// The empty name: any tool that no other yield names, or none.
    pub tools: BTreeSet<String>,
    /// The empty name: any biome that no other yield names.
    pub biomes: BTreeSet<String>,
    /// The states, each by the properties that its entries name (`age=7`); empty when they name none.
    pub states: BTreeSet<String>,
    /// How many of each item, for 1,000 that go.
    pub items: BTreeMap<String, f64>,
}

/// One way for one of them to go.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Situation {
    way: String,
    tool: String,
    biome: String,
    state: String,
}

/// What `content` has every block and table give, on the blocks of `registry`.
#[must_use]
pub fn yields_of(registry: &BlockRegistry, content: &PackWorldgen) -> Yields {
    let land = content.merged.as_ref().unwrap_or(&content.settings);
    let items = &content.content.items;
    let rules = LootRules::new(&content.content.loot, registry, items, land);
    let mut yields = Yields::of(&rules, registry, items, land);
    for (name, table) in &content.content.loot.tables {
        if let Some(gives) = yields.tables.get_mut(name) {
            gives.says = digest(&table.entries);
        }
    }
    yields
}

/// What tells two lists of entries apart, from the words they are printed as. Two builds may print one list otherwise:
/// the table is then told as changed where it or what gives from it gives otherwise, and nowhere else.
fn digest(entries: &[LootEntry]) -> String {
    let printed = format!("{entries:?}");
    let digest = (printed.bytes()).fold(0, |digest, byte| splitmix64(digest ^ u64::from(byte)));
    format!("{digest:016x}")
}

/// What an entry of some lists asks, all of them together.
#[derive(Default)]
struct Asks {
    tools: BTreeSet<ItemTypeId>,
    surface: BTreeSet<u8>,
    caves: BTreeSet<u8>,
    properties: BTreeSet<String>,
}

impl Asks {
    fn add(&mut self, when: &When) {
        self.tools.extend(when.tools.iter().flatten());
        if let Some(Places { surface, caves }) = &when.places {
            self.surface.extend(surface);
            self.caves.extend(caves);
        }
        self.properties.extend(when.state.keys().cloned());
        if let Some(not) = &when.not {
            self.add(not);
        }
    }
}

/// What the yields are worked out with.
struct Whole<'a> {
    rules: &'a LootRules,
    registry: &'a BlockRegistry,
    items: &'a ItemRegistry,
    land: &'a WorldgenSettings,
}

impl Yields {
    fn of(
        rules: &LootRules,
        registry: &BlockRegistry,
        items: &ItemRegistry,
        land: &WorldgenSettings,
    ) -> Self {
        let whole = Whole {
            rules,
            registry,
            items,
            land,
        };
        let mut states: BTreeMap<String, Vec<BlockId>> = BTreeMap::new();
        for id in registry.ids() {
            let kind = registry
                .block_type(id)
                .and_then(|kind| registry.type_name(kind));
            if let Some(name) = kind.filter(|_| id != BlockId::AIR) {
                states.entry(name.to_owned()).or_default().push(id);
            }
        }
        let blocks = states.into_iter().map(|(name, mut states)| {
            // The one it has at first stands for those that no entry tells apart.
            let first = registry.resolve_name(&name);
            let first = first.and_then(|key| registry.id_of(&key));
            states.sort_by_key(|id| Some(*id) != first);
            let list = (states.first().and_then(|&id| registry.block_type(id)))
                .and_then(|kind| rules.blocks.get(&kind));
            let list = match list {
                Some(Given::List(list)) => Some(*list),
                Some(Given::Nothing) | None => None,
            };
            (name, whole.gives(list, None, &states))
        });
        let tables = (rules.tables.iter()).map(|(name, &list)| {
            let gives = whole.gives(Some(list), Some(name.as_str()), &[BlockId::AIR]);
            (name.clone(), gives)
        });
        Self {
            format: YIELDS_FORMAT,
            blocks: blocks.collect(),
            tables: tables.collect(),
        }
    }

    /// As a file to compare a later version with.
    pub fn to_ron(&self) -> Result<String, String> {
        let pretty = ron::ser::PrettyConfig::new().new_line("\n").depth_limit(4);
        let text = ron::ser::to_string_pretty(self, pretty);
        text.map(|text| text + "\n").map_err(|e| e.to_string())
    }

    /// The file `text`, if this build wrote one of its form.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        /// The form alone, every other field ignored.
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let Format { format } = ron::from_str(text).map_err(|e| e.to_string())?;
        if format != YIELDS_FORMAT {
            return Err(format!(
                "form {format}, this build reads form {YIELDS_FORMAT}: write it again from the old packs"
            ));
        }
        ron::from_str(text).map_err(|e| e.to_string())
    }
}

impl Whole<'_> {
    /// What the entries of `list` and of those they lead to ask, and the tables among them.
    fn asks(&self, list: Option<usize>) -> (Asks, BTreeSet<String>) {
        let (mut asks, mut seen) = (Asks::default(), BTreeSet::new());
        let mut todo: Vec<usize> = list.into_iter().collect();
        while let Some(list) = todo.pop() {
            if !seen.insert(list) {
                continue;
            }
            for entry in self.rules.lists.get(list).into_iter().flatten() {
                if let Some(when) = &entry.when {
                    asks.add(when);
                }
                match entry.what {
                    What::List(list) | What::OneOf(list) => todo.push(list),
                    What::Itself | What::Item(_) => {}
                }
            }
        }
        let tables = self.rules.tables.iter();
        let through = tables.filter(|(_, of)| seen.contains(*of));
        (asks, through.map(|(name, _)| name.clone()).collect())
    }

    /// What `list` gives, in every situation that its entries tell apart: of the block whose `states` are these, or of
    /// `table` alone.
    fn gives(&self, list: Option<usize>, table: Option<&str>, states: &[BlockId]) -> Gives {
        let (asks, mut through) = self.asks(list);
        if let Some(table) = table {
            through.remove(table);
        }
        let mut tools: Vec<Option<ItemTypeId>> = vec![None];
        let mining = states.first().and_then(|&id| self.registry.mining(id));
        // A block that requires a tool gives nothing to the others.
        let harvest = self.items.iter().filter(|(_, item)| {
            table.is_none()
                && mining.is_some_and(|mining| mining.requires_tool)
                && mining_outcome(mining, &item.tools).harvest
        });
        let named: BTreeSet<ItemTypeId> = (harvest.map(|(id, _)| id)).chain(asks.tools).collect();
        tools.extend(named.into_iter().map(Some));
        let nowhere = [(String::new(), BlockBiomes::default())];
        let biomes: Vec<(String, BlockBiomes)> = (nowhere.into_iter())
            .chain(self.biomes(&asks.surface, &asks.caves))
            .collect();
        let most = MAX_SITUATIONS / (Way::ALL.len() * tools.len() * biomes.len()).max(1);
        let told_apart = self.told_apart(states, &asks.properties);
        let told_apart = match told_apart.len() {
            count if count > most.max(1) => &told_apart[..1],
            _ => &told_apart[..],
        };

        let mut all: Vec<Yield> = Vec::new();
        for way in Way::ALL {
            for &tool in &tools {
                // Only what a player breaks is asked what was in the hand; a creature is, however it dies.
                if tool.is_some() && way != Way::Broken && table.is_none() {
                    continue;
                }
                for (biome, biomes) in &biomes {
                    for (state, block) in told_apart {
                        let held = tool.and_then(|tool| self.items.get(tool));
                        let held = held.map_or(&[][..], |item| item.tools.as_slice());
                        let lost = way == Way::Broken
                            && table.is_none()
                            && !mining_outcome(self.registry.mining(*block), held).harvest;
                        let asked = Asked {
                            registry: self.registry,
                            block: *block,
                            way,
                            tool,
                            more: 0,
                            biomes: &|| *biomes,
                        };
                        let items = if lost {
                            BTreeMap::new()
                        } else {
                            self.of_a_thousand(&asked, table)
                        };
                        let tool = tool.map_or_else(String::new, |tool| self.name(tool));
                        all.push(Yield {
                            ways: BTreeSet::from([way.name().to_owned()]),
                            tools: BTreeSet::from([tool]),
                            biomes: BTreeSet::from([biome.clone()]),
                            states: BTreeSet::from([state.clone()]),
                            items,
                        });
                    }
                }
            }
        }
        Gives {
            through,
            // Of a table alone: `yields_of` says it.
            says: String::new(),
            yields: merged(all),
        }
    }

    fn of_a_thousand(&self, asked: &Asked<'_>, table: Option<&str>) -> BTreeMap<String, f64> {
        let odds = self.rules.odds(asked, table);
        let each = odds.items.into_iter().map(|(item, share)| {
            // To the thousandth: the file is read by people too.
            let count = (share.mean * 1000.0 * f64::from(ALWAYS)).round() / 1000.0;
            (self.name(item), count)
        });
        each.collect()
    }

    fn name(&self, item: ItemTypeId) -> String {
        (self.items.get(item)).map_or_else(String::new, |item| item.name.clone())
    }

    /// The biomes of these numbers, by name.
    fn biomes(&self, surface: &BTreeSet<u8>, caves: &BTreeSet<u8>) -> Vec<(String, BlockBiomes)> {
        let of_land = surface.iter().filter_map(|&number| {
            let biome = self.land.biomes.get(usize::from(number))?;
            let at = BlockBiomes {
                surface: Some(number),
                cave: None,
            };
            Some((biome.name.clone(), at))
        });
        let of_caves = caves.iter().filter_map(|&number| {
            let biome = (self.land.caves.as_ref()?.biomes).get(usize::from(number))?;
            let at = BlockBiomes {
                surface: None,
                cave: Some(number),
            };
            Some((biome.name.clone(), at))
        });
        of_land.chain(of_caves).collect()
    }

    /// One state for each set of values of `properties`, by these values.
    fn told_apart(
        &self,
        states: &[BlockId],
        properties: &BTreeSet<String>,
    ) -> Vec<(String, BlockId)> {
        let mut found: Vec<(String, BlockId)> = Vec::new();
        for &id in states {
            let kind = self.registry.block_type(id);
            let values = properties.iter().filter_map(|property| {
                let number = self.registry.property_id(kind?, property)?;
                let value = self.registry.value_name(id, number)?;
                Some(format!("{property}={value}"))
            });
            let said = values.collect::<Vec<_>>().join(",");
            if !found.iter().any(|(known, _)| *known == said) {
                found.push((said, id));
            }
        }
        found
    }
}

/// Those that give the same and differ by one thing alone, put together, for each of the four in turn.
fn merged(all: Vec<Yield>) -> Vec<Yield> {
    /// What of a yield is not the one looked at.
    type Rest = [BTreeSet<String>; 4];
    fn by(all: Vec<Yield>, which: fn(&mut Yield) -> &mut BTreeSet<String>) -> Vec<Yield> {
        let mut found: Vec<(Rest, Yield)> = Vec::new();
        for mut one in all {
            let own = std::mem::take(which(&mut one));
            let rest: Rest = [&one.ways, &one.tools, &one.biomes, &one.states].map(BTreeSet::clone);
            let same = (found.iter_mut())
                .find(|(known, other)| *known == rest && other.items == one.items);
            match same {
                Some((_, other)) => which(other).extend(own),
                None => {
                    *which(&mut one) = own;
                    found.push((rest, one));
                }
            }
        }
        found.into_iter().map(|(_, one)| one).collect()
    }
    let all = by(all, |one| &mut one.states);
    let all = by(all, |one| &mut one.tools);
    let all = by(all, |one| &mut one.biomes);
    by(all, |one| &mut one.ways)
}

impl Gives {
    /// Every situation it tells apart.
    fn situations(&self) -> impl Iterator<Item = Situation> {
        self.yields.iter().flat_map(|one| {
            one.ways.iter().flat_map(move |way| {
                one.tools.iter().flat_map(move |tool| {
                    one.biomes.iter().flat_map(move |biome| {
                        one.states.iter().map(move |state| Situation {
                            way: way.clone(),
                            tool: tool.clone(),
                            biome: biome.clone(),
                            state: state.clone(),
                        })
                    })
                })
            })
        })
    }

    /// What it gives there: as for any other tool or biome when it does not name that one, and in the first state that
    /// has the values said.
    fn items_in(&self, situation: &Situation) -> Option<&BTreeMap<String, f64>> {
        let said: BTreeMap<&str, &str> = values(&situation.state).collect();
        let is_state = |state: &str| {
            let mut own = values(state);
            own.all(|(property, value)| said.get(property).is_none_or(|said| *said == value))
        };
        let named = |of: fn(&Yield) -> &BTreeSet<String>, name: &str| {
            self.yields.iter().any(|one| of(one).contains(name))
        };
        let way = situation.way.as_str();
        // A tool is only told apart for what is broken.
        let tool_named = (self.yields.iter())
            .any(|one| one.ways.contains(way) && one.tools.contains(&situation.tool));
        let tool = if tool_named {
            situation.tool.as_str()
        } else {
            ""
        };
        let biome = if named(|one| &one.biomes, &situation.biome) {
            situation.biome.as_str()
        } else {
            ""
        };
        let mut found = self.yields.iter().filter(|one| {
            one.ways.contains(way)
                && one.tools.contains(tool)
                && one.biomes.contains(biome)
                && one.states.iter().any(|state| is_state(state))
        });
        found.next().map(|one| &one.items)
    }
}

/// The values of a state as it is written: `age=7,lit=true`.
fn values(state: &str) -> impl Iterator<Item = (&str, &str)> {
    state.split(',').filter_map(|value| value.split_once('='))
}

/// How one thing gives otherwise: what changed, and the situations it changed in.
type Differs = BTreeMap<String, Vec<Situation>>;

/// What `new` gives otherwise than `old`, by what changed in words.
fn differs(old: &Gives, new: &Gives) -> Differs {
    let all: BTreeSet<Situation> = old.situations().chain(new.situations()).collect();
    let mut found = Differs::new();
    // Where one tells states apart, each of them is asked of both: all together are then no case of their own.
    let apart = [old, new].iter().any(|gives| {
        let mut states = gives.yields.iter().flat_map(|one| &one.states);
        states.any(|state| !state.is_empty())
    });
    for situation in all {
        if apart && situation.state.is_empty() {
            continue;
        }
        let (Some(before), Some(now)) = (old.items_in(&situation), new.items_in(&situation)) else {
            continue;
        };
        let names: BTreeSet<&String> = before.keys().chain(now.keys()).collect();
        let changed = names.into_iter().filter_map(|name| {
            let of = |items: &BTreeMap<String, f64>| items.get(name).copied().unwrap_or(0.0);
            let (before, now) = (of(before), of(now));
            ((before - now).abs() > SAME)
                .then(|| format!("`{name}` {} -> {}", rounded(before), rounded(now)))
        });
        let changed: Vec<String> = changed.collect();
        if !changed.is_empty() {
            found.entry(changed.join(", ")).or_default().push(situation);
        }
    }
    found
}

/// What `new` gives otherwise than `old`, in words: under each table that changed the blocks that feel it, then those
/// whose own `drops` did. The blocks and tables of one alone are counted.
#[must_use]
pub fn changes(old: &Yields, new: &Yields) -> String {
    let changed = |old: &BTreeMap<String, Gives>, new: &BTreeMap<String, Gives>| {
        let both = new.iter().filter_map(|(name, now)| {
            let differs = differs(old.get(name)?, now);
            (!differs.is_empty()).then(|| (name.clone(), differs))
        });
        both.collect::<BTreeMap<String, Differs>>()
    };
    let blocks = changed(&old.blocks, &new.blocks);
    let tables = changed(&old.tables, &new.tables);
    let mut text = String::new();
    for (what, old, new) in [
        ("blocks", &old.blocks, &new.blocks),
        ("tables", &old.tables, &new.tables),
    ] {
        let added = new.keys().filter(|name| !old.contains_key(*name)).count();
        let gone = old.keys().filter(|name| !new.contains_key(*name)).count();
        if added + gone > 0 {
            let _ = writeln!(text, "{what}: {added} new, {gone} gone, not compared");
        }
    }
    if blocks.is_empty() && tables.is_empty() {
        text.push_str("nothing gives otherwise\n");
        return text;
    }
    let _ = writeln!(text, "of 1000 that go:");
    // Each with what it is, in words: a block and a table may have one name.
    let all: Vec<(&str, &String, &Differs)> = (tables.iter())
        .map(|(name, differs)| (TABLE, name, differs))
        .chain(blocks.iter().map(|(name, differs)| ("", name, differs)))
        .collect();
    let through = |of: &Yields, what: &str, name: &str, table: &str| {
        let all = if what == TABLE {
            &of.tables
        } else {
            &of.blocks
        };
        all.get(name).is_some_and(|one| one.through.contains(table))
    };
    let mut told: BTreeSet<(&str, &String)> = BTreeSet::new();
    for (table, now) in &new.tables {
        let before = old.tables.get(table);
        if before.is_none_or(|before| before.says == now.says) {
            continue;
        }
        let itself = tables.get(table);
        let feeling: Vec<_> = (all.iter())
            .filter(|(what, name, _)| {
                through(new, what, name, table) || through(old, what, name, table)
            })
            .collect();
        if itself.is_none() && feeling.is_empty() {
            continue;
        }
        let _ = writeln!(text, "{TABLE}`{table}`");
        if let Some(differs) = itself {
            tell(&mut text, "  ", differs);
            told.insert((TABLE, table));
        }
        for &&(what, name, differs) in &feeling {
            let _ = writeln!(text, "  through it, {what}`{name}`");
            tell(&mut text, "    ", differs);
            told.insert((what, name));
        }
    }
    for (what, name, differs) in all {
        if !told.contains(&(what, name)) {
            let _ = writeln!(text, "{what}`{name}`");
            tell(&mut text, "  ", differs);
        }
    }
    text
}

/// Each change of `differs`, a line for each group of situations it is in.
fn tell(text: &mut String, margin: &str, differs: &Differs) {
    for (changed, situations) in differs {
        let each = situations.iter().cloned().map(|one| Yield {
            ways: BTreeSet::from([one.way]),
            tools: BTreeSet::from([one.tool]),
            biomes: BTreeSet::from([one.biome]),
            states: BTreeSet::from([one.state]),
            items: BTreeMap::new(),
        });
        for alike in merged(each.collect()) {
            let _ = writeln!(text, "{margin}{}: {changed}", when(&alike));
        }
    }
}

/// The situations of `alike`, in words.
fn when(alike: &Yield) -> String {
    let Yield {
        ways,
        tools,
        biomes,
        states,
        items: _,
    } = alike;
    // Nothing is said of what is as for any other.
    let names = |of: &BTreeSet<String>, other: &str| {
        let named = of.iter().any(|name| !name.is_empty());
        named.then(|| {
            some(of.iter().map(|name| match name.as_str() {
                "" => other,
                name => name,
            }))
        })
    };
    let mut said = vec![if ways.len() == Way::ALL.len() {
        "however it goes".to_owned()
    } else {
        some(ways.iter().map(String::as_str))
    }];
    said.extend(names(tools, "any other hand").map(|tools| format!("by {tools}")));
    said.extend(names(biomes, "any other place").map(|biomes| format!("in {biomes}")));
    said.extend(names(states, "any other state").map(|states| format!("as {states}")));
    said.join(", ")
}

#[cfg(test)]
mod tests;
