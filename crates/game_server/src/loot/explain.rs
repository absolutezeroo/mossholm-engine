//! How what a block gives is drawn (ADR 0092), told to whoever writes a pack: each entry passed over and why,
//! each number drawn against the chance it had, where the reading stops, and what comes out; then, over many
//! blocks, how often. The reading is the server's own ([`LootRules`]), without a world; run by the `loot`
//! example (`cargo xtask loot`).
//!
//! The numbers come from a seed, so that the same question has the same answer. A server draws its own from a
//! secret: no seed here says what a game will give.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use game_content::blocks::{ALWAYS, Way};
use game_content::items::ItemRegistry;
use game_content::worldgen::WorldgenSettings;
use game_sim::mining_outcome;
use game_voxel::{BlockId, BlockRegistry, ItemTypeId};
use game_worldgen::splitmix64;

use super::odds::MAX_OUTCOMES;
use super::{Asked, Came, Drawn, Entry, Given, LootRules, Place, Places, Step, Unmet, What};
use crate::world::{BlockBiomes, PackWorldgen};

/// The most blocks one question draws.
pub const MAX_TIMES: u32 = 1_000_000;
/// How many names a line gives of a long list.
const NAMED: usize = 6;
/// How many outcomes are listed, of those worked out.
const LISTED: usize = 12;
/// How many entries read the first block is told by: a table read many times over says no more.
const TOLD: usize = 200;

/// A block that goes, by names: full ones (`pack:name`), or without their pack where one alone has it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Question {
    /// With the state wanted, `pack:name[property=value]`; without, the one it has at first.
    pub block: String,
    /// How it goes: `broken`, `unsupported`, `washed`, `landed`, `crushed`, `changed` or `hunted`.
    pub way: String,
    /// What is in the hand that breaks it.
    pub tool: Option<String>,
    /// Where it is: a biome of the land, or of its caves.
    pub biome: Option<String>,
    /// The table read in place of what the block says, as a rule may name one.
    pub table: Option<String>,
    pub seed: u64,
    /// How many of them go, from 1 to [`MAX_TIMES`].
    pub times: u32,
}

/// What `question` gives with the packs `content` on the blocks of `registry`, as lines of text; else what it names
/// that there is not.
pub fn explain(
    registry: &BlockRegistry,
    content: &PackWorldgen,
    question: &Question,
) -> Result<String, String> {
    let land = content.merged.as_ref().unwrap_or(&content.settings);
    let rules = LootRules::new(
        &content.content.loot,
        registry,
        &content.content.items,
        land,
    );
    Told {
        rules: &rules,
        changed: &content.content.loot.changed,
        registry,
        items: &content.content.items,
        land,
    }
    .explain(question)
}

struct Told<'a> {
    rules: &'a LootRules,
    /// The files that changed each table, for those that other packs changed.
    changed: &'a BTreeMap<String, Vec<String>>,
    registry: &'a BlockRegistry,
    items: &'a ItemRegistry,
    land: &'a WorldgenSettings,
}

impl Told<'_> {
    fn explain(&self, question: &Question) -> Result<String, String> {
        if !(1..=MAX_TIMES).contains(&question.times) {
            return Err(format!("{} times: from 1 to {MAX_TIMES}", question.times));
        }
        let block = self.block(&question.block)?;
        let known = Way::ALL.into_iter().find(|way| way.name() == question.way);
        let way = known.ok_or_else(|| {
            let ways = Way::ALL.map(Way::name);
            format!("no way `{}`: {}", question.way, ways.join(", "))
        })?;
        let tool = question.tool.as_deref().map(|name| self.item(name));
        let tool = tool.transpose()?;
        let biomes = question.biome.as_deref().map(|name| self.biome(name));
        let biomes = biomes.transpose()?.unwrap_or_default();
        let table = question.table.as_deref();
        if let Some(table) = table.filter(|&table| !self.rules.tables.contains_key(table)) {
            return Err(format!("no table `{table}`"));
        }

        let mut text = format!(
            "{}, {}, {}, {}\n",
            self.registry.state_key(block).unwrap_or_default(),
            question.way,
            tool.map_or("nothing in hand".to_owned(), |tool| {
                format!("`{}` in hand", self.name(tool))
            }),
            (question.biome.as_ref()).map_or("in no biome".to_owned(), |biome| {
                format!("in the biome `{biome}`")
            }),
        );
        // As the server does: asked of who breaks a block, whatever is given, never of one that falls.
        if way == Way::Broken
            && let Some(refused) = self.not_harvested(block, tool)
        {
            text.push_str(&refused);
            return Ok(text);
        }
        self.says(&mut text, block, table);

        let asked = Asked {
            registry: self.registry,
            block,
            way,
            tool,
            more: 0,
            biomes: &|| biomes,
        };
        let mut numbers = numbers(question.seed);
        let mut steps = 0_usize;
        let mut sums: BTreeMap<ItemTypeId, (u64, u32)> = BTreeMap::new();
        let mut empty = 0_u32;
        for time in 0..question.times {
            let mut drawn = Drawn::new();
            self.rules
                .draw_told(&asked, table, &mut numbers, &mut drawn, &mut |step| {
                    if time == 0 {
                        steps += 1;
                        if steps <= TOLD {
                            self.step(&mut text, &step);
                        }
                    }
                });
            if time == 0 {
                if steps > TOLD {
                    let more = steps - TOLD;
                    let _ = writeln!(text, "  ... and {more} more entries read");
                }
                let given = self.given(&drawn);
                let _ = writeln!(text, "gives {given} (seed {})", question.seed);
            }
            empty += u32::from(drawn.is_empty());
            for (item, count) in drawn {
                let sum = sums.entry(item).or_default();
                sum.0 = sum.0.saturating_add(count.into());
                sum.1 += 1;
            }
        }
        self.worked_out(&mut text, &asked, table);
        if question.times > 1 {
            self.sums(&mut text, question.times, &sums, empty);
        }
        Ok(text)
    }

    /// What every such block has before it, worked out and not drawn.
    fn worked_out(&self, text: &mut String, asked: &Asked<'_>, table: Option<&str>) {
        let odds = self.rules.odds(asked, table);
        let _ = writeln!(text, "worked out, nothing drawn:");
        for (&item, share) in &odds.items {
            let _ = writeln!(
                text,
                "  {} `{}` a block, at least one from {}",
                rounded(share.mean),
                self.name(item),
                percent(share.any)
            );
        }
        let _ = writeln!(text, "  nothing from {}", percent(odds.nothing));
        let Some(outcomes) = self.rules.outcomes(asked, table) else {
            let _ = writeln!(text, "  more than {MAX_OUTCOMES} outcomes: not listed");
            return;
        };
        // One alone is what was said above.
        for (drawn, often) in outcomes.iter().take(LISTED).filter(|_| outcomes.len() > 1) {
            let given = self.given(drawn);
            let _ = writeln!(text, "  {}: {given}", percent(*often));
        }
        if let Some(more) = outcomes.len().checked_sub(LISTED).filter(|&more| more > 0) {
            let _ = writeln!(text, "  ... and {more} rarer outcomes");
        }
    }

    /// What came out, in words.
    fn given(&self, drawn: &Drawn) -> String {
        let each = drawn
            .iter()
            .map(|(&item, count)| format!("{count} `{}`", self.name(item)));
        let given: Vec<String> = each.collect();
        if given.is_empty() {
            "nothing".to_owned()
        } else {
            given.join(", ")
        }
    }

    /// What was given over `times` blocks: of each item how many, and in how many of the blocks.
    fn sums(
        &self,
        text: &mut String,
        times: u32,
        sums: &BTreeMap<ItemTypeId, (u64, u32)>,
        empty: u32,
    ) {
        let _ = writeln!(text, "over {times} blocks:");
        for (&item, &(sum, blocks)) in sums {
            let each = sum as f64 / f64::from(times);
            let _ = writeln!(
                text,
                "  {sum} `{}`, {each:.3} a block, from {}",
                self.name(item),
                share(blocks, times)
            );
        }
        let _ = writeln!(text, "  nothing from {}", share(empty, times));
    }

    /// Why what `tool` breaks of `block` gives nothing, whatever its file says: it is not the tool it requires.
    fn not_harvested(&self, block: BlockId, tool: Option<ItemTypeId>) -> Option<String> {
        let mining = self.registry.mining(block);
        let kind = tool.and_then(|tool| self.items.get(tool));
        let tools = kind.map_or(&[][..], |kind| kind.tools.as_slice());
        if mining_outcome(mining, tools).harvest {
            return None;
        }
        let mining = mining?;
        Some(format!(
            "gives nothing: it requires a tool of the class `{}`, of tier {} at least\n",
            mining.tool.as_deref().unwrap_or_default(),
            mining.tier
        ))
    }

    /// Which list is read, or why none is.
    fn says(&self, text: &mut String, block: BlockId, table: Option<&str>) {
        let kind = self.registry.block_type(block);
        let given = kind.and_then(|kind| self.rules.blocks.get(&kind));
        let _ = match (table, given) {
            (Some(table), _) => writeln!(text, "the table `{table}`{}:", self.changed_by(table)),
            (None, Some(Given::Nothing)) => writeln!(text, "its `drops` gives nothing"),
            (None, Some(&Given::List(list))) => match self.table(list) {
                Some(table) => {
                    let by = self.changed_by(table);
                    writeln!(text, "its `drops` is the table `{table}`{by}:")
                }
                None => writeln!(text, "its `drops`:"),
            },
            (None, None) if self.rules.own_item(self.registry, block).is_none() => {
                writeln!(text, "it says no `drops`, and no item places it")
            }
            (None, None) => writeln!(text, "it says no `drops`: the item that places it"),
        };
    }

    fn step(&self, text: &mut String, step: &Step<'_>) {
        let Place { list, depth, entry } = step.at;
        let number = entry + 1;
        let list = self.rules.lists.get(list);
        let Some(entry) = list.and_then(|list| list.get(entry)) else {
            return;
        };
        let margin = "  ".repeat(depth as usize + 1);
        let what = match entry.what {
            What::Itself => "itself".to_owned(),
            What::Item(item) => format!("`{}`", self.name(item)),
            What::List(list) => {
                let table = self.table(list).unwrap_or_default();
                format!("table `{table}`{}", self.changed_by(table))
            }
            What::OneOf(list) => {
                let choices = self.rules.lists.get(list).map_or(0, Vec::len);
                format!("one of {choices}")
            }
        };
        let line = match step.came {
            Came::Barred(unmet) => format!("passed over: {}", self.unmet(unmet)),
            Came::Missed { drawn } => format!("missed: drew {drawn}, {}", chance_of(entry)),
            Came::Chosen { drawn, of } => {
                format!("the one: drew {drawn} of {of}, it weighs {}", entry.weight)
            }
            Came::Gave {
                chance,
                more,
                count,
            } => {
                let drew = chance.map_or(String::new(), |drawn| {
                    format!(": drew {drawn}, {}", chance_of(entry))
                });
                let between = more.map_or(String::new(), |_| {
                    format!(" (between {} and {})", entry.least, entry.most)
                });
                format!("gives {count}{between}{drew}")
            }
            Came::Stopped { left: 0 } => return,
            Came::Stopped { left } => {
                let _ = writeln!(
                    text,
                    "{margin}   it is the `last`: {left} after it not read"
                );
                return;
            }
        };
        let _ = writeln!(text, "{margin}{number}. {what}: {line}");
    }

    fn unmet(&self, unmet: Unmet<'_>) -> String {
        match unmet {
            Unmet::Way(ways) => {
                let named = Way::ALL.into_iter().filter(|way| ways.contains(way));
                format!("only {}", some(named.map(Way::name)))
            }
            Unmet::Tool(tools) if tools.is_empty() => "asks for a tool that no item is".to_owned(),
            Unmet::Tool(tools) => {
                format!(
                    "asks for {}",
                    some(tools.iter().map(|&tool| self.name(tool)))
                )
            }
            Unmet::State(property, values) => {
                format!(
                    "asks for {property}={}",
                    some(values.iter().map(String::as_str))
                )
            }
            Unmet::Biome(Places { surface, caves }) => {
                let surface = names_at(surface, self.surface());
                format!(
                    "only in {}",
                    some(surface.chain(names_at(caves, self.caves())))
                )
            }
            Unmet::Not => "what its `not` says is so".to_owned(),
        }
    }

    fn name(&self, item: ItemTypeId) -> &str {
        self.items.get(item).map_or("", |item| item.name.as_str())
    }

    /// The table whose list is the one numbered `list`.
    fn table(&self, list: usize) -> Option<&str> {
        let mut tables = self.rules.tables.iter();
        tables.find_map(|(name, &of)| (of == list).then_some(name.as_str()))
    }

    /// The files of other packs that changed `table`, after its name: an entry may be of any of them.
    fn changed_by(&self, table: &str) -> String {
        (self.changed.get(table)).map_or(String::new(), |files| {
            format!(", changed by {}", files.join(", "))
        })
    }

    fn surface(&self) -> impl Iterator<Item = &str> {
        self.land.biomes.iter().map(|biome| biome.name.as_str())
    }

    fn caves(&self) -> impl Iterator<Item = &str> {
        let caves = self.land.caves.iter().flat_map(|caves| &caves.biomes);
        caves.map(|biome| biome.name.as_str())
    }

    fn block(&self, asked: &str) -> Result<BlockId, String> {
        let (name, state) = asked.find('[').map_or((asked, ""), |at| asked.split_at(at));
        let types: BTreeSet<&str> = (self.registry.ids())
            .filter_map(|id| self.registry.type_name(self.registry.block_type(id)?))
            .collect();
        let name =
            one_named(name, types.into_iter()).map_err(|why| format!("{why} block `{name}`"))?;
        (self.registry.resolve_name(&format!("{name}{state}")))
            .and_then(|key| self.registry.id_of(&key))
            .ok_or_else(|| format!("`{name}` has no state `{state}`"))
    }

    fn item(&self, name: &str) -> Result<ItemTypeId, String> {
        let names = self.items.iter().map(|(_, item)| item.name.as_str());
        let full = one_named(name, names).map_err(|why| format!("{why} item `{name}`"))?;
        (self.items.id_of(full)).ok_or_else(|| format!("no item `{name}`"))
    }

    fn biome(&self, name: &str) -> Result<BlockBiomes, String> {
        let names = self.surface().chain(self.caves());
        let full = one_named(name, names).map_err(|why| format!("{why} biome `{name}`"))?;
        let number = |at: Option<usize>| at.and_then(|at| u8::try_from(at).ok());
        Ok(BlockBiomes {
            surface: number(self.surface().position(|one| one == full)),
            cave: number(self.caves().position(|one| one == full)),
        })
    }
}

/// The one of `names` that `asked` is, whole or without its pack; else why not, before what was looked for.
fn one_named<'n>(
    asked: &str,
    names: impl Iterator<Item = &'n str>,
) -> Result<&'n str, &'static str> {
    let mut found = None;
    let mut several = false;
    for name in names {
        if name == asked {
            return Ok(name);
        }
        if name.split_once(':').is_some_and(|(_, path)| path == asked) {
            several |= found.is_some_and(|found| found != name);
            found = Some(name);
        }
    }
    match found {
        _ if several => Err("several packs have a"),
        Some(name) => Ok(name),
        None => Err("no"),
    }
}

/// Those of `names` whose place is in `numbers`.
fn names_at<'n>(
    numbers: &BTreeSet<u8>,
    names: impl Iterator<Item = &'n str>,
) -> impl Iterator<Item = &'n str> {
    (0..=u8::MAX)
        .zip(names)
        .filter(|(number, _)| numbers.contains(number))
        .map(|(_, name)| name)
}

/// The first of `names`, and how many more there are.
pub(super) fn some<'n>(names: impl Iterator<Item = &'n str>) -> String {
    let names: Vec<&str> = names.collect();
    let said = names.get(..NAMED).unwrap_or(&names).join(" or ");
    match names.len().saturating_sub(NAMED) {
        0 => said,
        more => format!("{said} or {more} more"),
    }
}

/// An entry's chance, in both units: files write it in thousandths, where others count in hundredths.
fn chance_of(entry: &Entry) -> String {
    let chance = entry.chance;
    format!(
        "gives under {chance} of {ALWAYS} ({}.{} %)",
        chance / 10,
        chance % 10
    )
}

/// A mean as one reads it, to the thousandth: `1`, `0.05`.
pub(super) fn rounded(mean: f64) -> String {
    let text = format!("{mean:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A share of 1: `25 %`. What comes, however seldom, never reads as never.
fn percent(share: f64) -> String {
    let percent = share * 100.0;
    if percent > 0.0 && percent < 0.001 {
        return "under 0.001 %".to_owned();
    }
    format!("{} %", rounded(percent))
}

fn share(part: u32, of: u32) -> String {
    let percent = f64::from(part) * 100.0 / f64::from(of.max(1));
    format!("{part} blocks ({percent:.2} %)")
}

/// A number under the one asked, a new one at each call, from `seed` alone.
fn numbers(seed: u64) -> impl FnMut(u32) -> u32 {
    let mut calls = 0_u64;
    move |under| {
        calls = calls.wrapping_add(1);
        let drawn = splitmix64(splitmix64(seed).wrapping_add(calls)) % u64::from(under.max(1));
        u32::try_from(drawn).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
