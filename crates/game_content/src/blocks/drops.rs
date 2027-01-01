//! What a block gives when it goes (ADR 0092): the `drops` of its file. Read and held to its own rules
//! here; the items, tables, tags and states it names are looked for once every pack is loaded
//! (the module `loot`). The server's alone: neither in the registry, nor in its snapshot, nor in its hash.

use std::collections::BTreeMap;
use std::fmt;

use ron::value::RawValue;
use serde::Deserialize;
use serde::de::value::MapAccessDeserializer;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};

use super::components::{Condition, start_of};
use crate::ContentError;

/// The most entries of one list.
pub const MAX_LOOT_ENTRIES: usize = 64;
/// The most items one block gives, all its entries taken together.
pub const MAX_LOOT_ITEMS: u32 = 1_024;
/// The most bytes the `drops` of one block may have, checked before it is parsed.
pub const MAX_DROPS_BYTES: usize = 16 * 1024;
/// What an entry without a `chance` has: it always gives.
pub const ALWAYS: u16 = 1_000;

/// What a block gives when it goes, of its own words or of a list.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Drops {
    /// The item of its own name, or else the first by name that places it.
    #[default]
    Itself,
    Nothing,
    /// A table of the packs, `pack:name`: a file of `crafting/loot/`.
    Table(String),
    Entries(Vec<LootEntry>),
}

/// `drops` written as a word: `itself` (what a block without it does), `nothing`, or
/// `table("pack:name")`, a file of `crafting/loot/` that several blocks share.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DropsWord {
    /// The item of the block's own name, or else the first one that places it.
    Itself,
    Nothing,
    /// A table that several blocks share, `pack:name`.
    Table(String),
}

/// The most a choice of a `one_of` weighs.
pub const MAX_LOOT_WEIGHT: u16 = 1_000;

/// One thing given: an `item`, a `table`, `itself` or `one_of` several, one of them.
///
/// ```ron
/// (item: "mymod:gem", count: (1, 3)),
/// (item: "mymod:seed", chance: 50, when: (by: [broken])),
/// ```
///
/// Each way a block goes may give something of its own; a way that no entry names gives nothing:
///
/// ```ron
/// (itself: true, when: (by: [broken, unsupported])),
/// (item: "mymod:shard", count: (2, 4), when: (by: [landed])),
/// (item: "mymod:dust", when: (by: [crushed])),
/// (table: "mymod:wet", when: (by: [washed])),
/// ```
///
/// Entries give or not each by itself: three of one time in three may give nothing, or all three. `one_of`
/// gives exactly one, the more often the more it weighs:
///
/// ```ron
/// (one_of: [
///     (item: "mymod:seed", weight: 3),
///     (item: "mymod:gem", count: (1, 2)),
/// ]),
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootEntry {
    /// What the files of other packs call this entry of a table by, to take its place (`instead`) or to take it away
    /// (`without`): 1 to 32 of `[a-z0-9_]`, no two alike in a file. The `drops` of a block have none: no other
    /// pack changes them.
    #[serde(default)]
    pub name: Option<String>,
    /// The item it gives, `pack:name`.
    #[serde(default)]
    pub item: Option<String>,
    /// The table it gives from, `pack:name`: read once for each of `count`.
    #[serde(default)]
    pub table: Option<String>,
    /// The item of the block that goes, as a block without `drops` gives; for a table that several
    /// blocks share. A cell that two halves of one block fill gives it twice.
    #[serde(default)]
    pub itself: bool,
    /// Several things of which it gives one, 1 to 64: drawn anew for each of `count`.
    #[serde(default)]
    pub one_of: Vec<LootChoice>,
    /// How many: a number, or `(least, most)`, drawn between the two (1).
    #[serde(default)]
    pub count: LootCount,
    /// How often it gives, in a thousand, 1 to 1000 (1000: always).
    #[serde(default = "always")]
    pub chance: u16,
    /// What must be so for it to give; nothing is asked without it.
    #[serde(default)]
    pub when: Option<LootWhen>,
    /// Whether the improvements of the tool that broke the block, or that was used on the creature or killed it
    /// (`amount_given`), have it give more (false). Only for an `item`, never the block's own: placed and broken again,
    /// that one would be made out of nothing.
    #[serde(default)]
    pub improved: bool,
    /// Once it gives, the entries after it are not read.
    #[serde(default)]
    pub last: bool,
}

fn always() -> u16 {
    ALWAYS
}

/// One of the things of a `one_of`: an `item`, a `table` or `itself`, one of them.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootChoice {
    /// The item it gives, `pack:name`.
    #[serde(default)]
    pub item: Option<String>,
    /// The table it gives from, `pack:name`: read once for each of `count`.
    #[serde(default)]
    pub table: Option<String>,
    /// The item of the block that goes.
    #[serde(default)]
    pub itself: bool,
    /// How many: a number, or `(least, most)`, drawn between the two (1).
    #[serde(default)]
    pub count: LootCount,
    /// How often it is the one, beside the others: one of 3 comes three times as often as one of 1. From 1 to
    /// 1000 (1).
    #[serde(default = "one")]
    pub weight: u16,
    /// What must be so for it to be drawn: when it is not, the one is drawn among the others, and nothing is
    /// given when none is left.
    #[serde(default)]
    pub when: Option<LootWhen>,
}

fn one() -> u16 {
    1
}

/// What an entry and a choice both say.
#[derive(Clone, Copy)]
pub(crate) struct Gives<'a> {
    pub item: Option<&'a str>,
    pub table: Option<&'a str>,
    pub itself: bool,
    pub count: LootCount,
    pub when: Option<&'a LootWhen>,
}

/// How many: a number, `2`, or a pair of them, `(1, 3)`: one drawn between the two, both included.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LootCount {
    pub least: u16,
    pub most: u16,
}

impl Default for LootCount {
    fn default() -> Self {
        Self { least: 1, most: 1 }
    }
}

/// What an entry asks before it gives: all of it must hold.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootWhen {
    /// The tool that broke the block. Never so for a block that nobody broke.
    #[serde(default)]
    pub tool: Option<LootTool>,
    /// The values of the block's properties, one or a list of them each: `{"age": "7"}`. A block without
    /// the property does not have them.
    #[serde(default)]
    pub state: BTreeMap<String, Condition>,
    /// How the block went, one of them; left out, any way.
    #[serde(default)]
    pub by: Vec<Way>,
    /// The biomes of the place, by name, one of them: the land's or a cave's; or all those of the land in a group,
    /// `"#ns:tag"`.
    #[serde(default)]
    pub biomes: Vec<String>,
    /// What must not be so, written the same way.
    #[serde(default)]
    pub not: Option<Box<LootWhen>>,
}

/// A tool an entry asks for: an item, `"pack:name"`, the items of a tag, `"#pack:name"`, or a class of
/// tools from a tier up, `(class: "pack:name", tier: 1)`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LootTool {
    Item(String),
    /// Without its `#`.
    Tag(String),
    Class(ToolOfClass),
}

/// Any tool of a class, as the `mining` of a block names it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolOfClass {
    /// The class, `namespace:name`.
    pub class: String,
    /// The least tier it may have (0).
    #[serde(default)]
    pub tier: u8,
}

/// How a block went.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// A player broke it.
    Broken,
    /// What held it is gone.
    Unsupported,
    /// A fluid took its place.
    Washed,
    /// It fell where it cannot stay.
    Landed,
    /// A block that pushes crushed it, one that fell on it, or a creature that broke it.
    Crushed,
    /// Time or a rule turned it into another, and said that it gives.
    Changed,
    /// Not a block: a creature, that another creature killed.
    Hunted,
}

impl Way {
    pub const ALL: [Self; 7] = [
        Self::Broken,
        Self::Unsupported,
        Self::Washed,
        Self::Landed,
        Self::Crushed,
        Self::Changed,
        Self::Hunted,
    ];

    /// As a pack writes it in `by`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Broken => "broken",
            Self::Unsupported => "unsupported",
            Self::Washed => "washed",
            Self::Landed => "landed",
            Self::Crushed => "crushed",
            Self::Changed => "changed",
            Self::Hunted => "hunted",
        }
    }
}

/// The `drops` of a block, and where it is written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockDrops {
    pub gives: Drops,
    /// `file:line:col`, as messages show it.
    pub at: String,
}

impl<'de> Deserialize<'de> for LootCount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OneOrTwo;

        impl<'de> Visitor<'de> for OneOrTwo {
            type Value = LootCount;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a number of items, or `(least, most)`")
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<LootCount, E> {
                let count = u16::try_from(value).map_err(|_| E::custom("too many items"))?;
                Ok(LootCount {
                    least: count,
                    most: count,
                })
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<LootCount, E> {
                let value = u64::try_from(value).map_err(|_| E::custom("fewer items than none"))?;
                self.visit_u64(value)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<LootCount, A::Error> {
                let mut next = || {
                    seq.next_element::<u16>()?.ok_or_else(|| {
                        de::Error::custom("expected two numbers of items, `(least, most)`")
                    })
                };
                Ok(LootCount {
                    least: next()?,
                    most: next()?,
                })
            }
        }

        deserializer.deserialize_any(OneOrTwo)
    }
}

impl<'de> Deserialize<'de> for LootTool {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NameOrClass;

        impl<'de> Visitor<'de> for NameOrClass {
            type Value = LootTool;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an item's name, a tag's (`#pack:name`), or `(class: \"pack:name\")`")
            }

            fn visit_str<E: de::Error>(self, name: &str) -> Result<LootTool, E> {
                Ok(match name.strip_prefix('#') {
                    Some(tag) => LootTool::Tag(tag.to_owned()),
                    None => LootTool::Item(name.to_owned()),
                })
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<LootTool, A::Error> {
                ToolOfClass::deserialize(MapAccessDeserializer::new(map)).map(LootTool::Class)
            }
        }

        deserializer.deserialize_any(NameOrClass)
    }
}

/// The `drops` of the block file `src`, whose text is `raw`: a word, or a list when it opens with `[`.
pub(super) fn read(file: &str, src: &str, raw: &RawValue) -> Result<BlockDrops, ContentError> {
    let raw = raw.trim();
    let text = raw.get_ron();
    let (line, col) = start_of(src, text);
    let error = |line, col, message| ContentError::Component {
        file: file.to_owned(),
        line,
        col,
        at: "drops".to_owned(),
        message,
    };
    if text.len() > MAX_DROPS_BYTES {
        let message = format!("{} bytes, at most {MAX_DROPS_BYTES}", text.len());
        return Err(error(line, col, message));
    }
    // `implicit_some`: the file writes `item: "ns:a"`, not `Some("ns:a")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let read = if opens_a_list(text) {
        options.from_str(text).map(Drops::Entries)
    } else {
        options.from_str(text).map(|word| match word {
            DropsWord::Itself => Drops::Itself,
            DropsWord::Nothing => Drops::Nothing,
            DropsWord::Table(name) => Drops::Table(name),
        })
    };
    let gives = read.map_err(|spanned| {
        // A position inside the text, from its own 1:1.
        let start = spanned.span.start;
        let (line, col) = if start.line <= 1 {
            (line, col + start.col.saturating_sub(1))
        } else {
            (line + start.line - 1, start.col)
        };
        error(line, col, spanned.code.to_string())
    })?;
    if let Drops::Entries(entries) = &gives {
        let mut problems = problems(entries);
        let named = (1..).zip(entries).filter(|(_, entry)| entry.name.is_some());
        problems.extend(named.map(|(at, _)| {
            format!(
                "entry {at}: a `name` is for the entries of a table, which other packs may change"
            )
        }));
        if !problems.is_empty() {
            return Err(error(line, col, problems.join("; ")));
        }
    }
    Ok(BlockDrops {
        gives,
        at: format!("{file}:{line}:{col}"),
    })
}

/// Whether the first thing of `text` past its comments is a list.
fn opens_a_list(text: &str) -> bool {
    let mut rest = text.trim_start();
    loop {
        rest = if let Some(line) = rest.strip_prefix("//") {
            line.split_once('\n').map_or("", |(_, after)| after)
        } else if let Some(block) = rest.strip_prefix("/*") {
            block.split_once("*/").map_or("", |(_, after)| after)
        } else {
            return rest.starts_with('[');
        }
        .trim_start();
    }
}

/// What is wrong with a list on its own, each problem naming its entry, counted from 1.
pub(crate) fn problems(entries: &[LootEntry]) -> Vec<String> {
    if entries.is_empty() {
        return vec!["an empty list gives nothing: write `nothing`".to_owned()];
    }
    if entries.len() > MAX_LOOT_ENTRIES {
        let count = entries.len();
        return vec![format!("{count} entries, at most {MAX_LOOT_ENTRIES}")];
    }
    let found = entries.iter().enumerate().flat_map(|(at, entry)| {
        let problems = entry.problems().into_iter();
        problems.map(move |problem| format!("entry {}: {problem}", at + 1))
    });
    found.collect()
}

impl LootEntry {
    pub(crate) fn gives(&self) -> Gives<'_> {
        Gives {
            item: self.item.as_deref(),
            table: self.table.as_deref(),
            itself: self.itself,
            count: self.count,
            when: self.when.as_ref(),
        }
    }

    /// What it asks, and what each of its choices does.
    pub(crate) fn whens(&self) -> impl Iterator<Item = &LootWhen> {
        let choices = self.one_of.iter().filter_map(|choice| choice.when.as_ref());
        (self.when.iter().chain(choices)).flat_map(LootWhen::every)
    }

    fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        let gives = self.gives();
        if gives.named() + usize::from(!self.one_of.is_empty()) != 1 {
            found.push(
                "it gives an `item`, a `table`, `itself` or `one_of` several: one of them"
                    .to_owned(),
            );
        }
        gives.problems(&mut found);
        if self.improved && self.item.is_none() {
            found.push("`improved` is for an `item`".to_owned());
        }
        if !(1..=ALWAYS).contains(&self.chance) {
            let chance = self.chance;
            found.push(format!(
                "`chance: {chance}` is not from 1 to {ALWAYS}, in a thousand"
            ));
        }
        if self.one_of.len() > MAX_LOOT_ENTRIES {
            let count = self.one_of.len();
            found.push(format!("`one_of` {count}, at most {MAX_LOOT_ENTRIES}"));
            return found;
        }
        for (at, choice) in self.one_of.iter().enumerate() {
            let problems = choice.problems().into_iter();
            found.extend(problems.map(|problem| format!("choice {}: {problem}", at + 1)));
        }
        found
    }
}

impl LootChoice {
    pub(crate) fn gives(&self) -> Gives<'_> {
        Gives {
            item: self.item.as_deref(),
            table: self.table.as_deref(),
            itself: self.itself,
            count: self.count,
            when: self.when.as_ref(),
        }
    }

    fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        let gives = self.gives();
        if gives.named() != 1 {
            found.push("it gives an `item`, a `table` or `itself`: one of them".to_owned());
        }
        gives.problems(&mut found);
        if !(1..=MAX_LOOT_WEIGHT).contains(&self.weight) {
            let weight = self.weight;
            found.push(format!(
                "`weight: {weight}` is not from 1 to {MAX_LOOT_WEIGHT}"
            ));
        }
        found
    }
}

impl Gives<'_> {
    /// How many things it names to give.
    fn named(&self) -> usize {
        let named = [self.item.is_some(), self.table.is_some(), self.itself];
        named.into_iter().filter(|named| *named).count()
    }

    fn problems(&self, found: &mut Vec<String>) {
        let LootCount { least, most } = self.count;
        if most == 0 || least > most || u32::from(most) > MAX_LOOT_ITEMS {
            found.push(format!(
                "`count` goes from {least} to {most}: the most is 1 to {MAX_LOOT_ITEMS}, the least no more"
            ));
        }
        if let Some(when) = self.when {
            when.problems(found);
        }
    }
}

impl LootWhen {
    fn problems(&self, found: &mut Vec<String>) {
        let asks = self.tool.is_some()
            || !self.state.is_empty()
            || !self.by.is_empty()
            || !self.biomes.is_empty()
            || self.not.is_some();
        if !asks {
            found.push("a `when` that asks for nothing".to_owned());
        }
        let empty = self
            .state
            .iter()
            .filter(|(_, accepted)| accepted.0.is_empty());
        found.extend(empty.map(|(property, _)| format!("`{property}` lists no value")));
        if let Some(not) = &self.not {
            not.problems(found);
        }
    }

    /// It and those it holds in its `not`.
    pub(crate) fn every(&self) -> impl Iterator<Item = &Self> {
        std::iter::successors(Some(self), |when| when.not.as_deref())
    }
}
