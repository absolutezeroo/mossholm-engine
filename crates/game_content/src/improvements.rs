//! Improvements (ADR 0107): what a stack may carry besides its type, by name and level, in a file of a pack
//! (`rules/improvements/<name>.ron`, [`ImprovementRules`]). Both sides know which items take one, up to which level and
//! beside which others ([`ImprovementTable`], in the content hash); what it changes is the server's alone, and reaches
//! the client as what it is: a status, a harm, a wear.

mod load;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use game_voxel::{
    ItemTypeId,
    registry::{MAX_BLOCK_NAME_LEN, is_valid_name},
};
use serde::{Deserialize, Serialize};

use crate::gauges::{may_name, thousandths};
use crate::pack::PackManifest;
use crate::statuses::MAX_STATUS_MS;

pub use load::{ImprovementSource, read_improvements};

/// The most improvements one set of packs has.
pub const MAX_IMPROVEMENTS: usize = 1024;
/// The most one stack carries.
pub const MAX_ON_A_STACK: usize = 16;
/// The most bytes one file may have, checked before it is parsed.
pub const MAX_IMPROVEMENT_FILE_BYTES: usize = 16 * 1024;
/// The highest level one may have.
pub const MAX_LEVELS: u8 = 100;
/// The most names its `on` and its `excludes` list, each.
pub const MAX_NAMES: usize = 64;
/// The most changes one makes.
pub const MAX_CHANGES: usize = 8;
/// The most items one may be on, tags read.
pub const MAX_IMPROVED_ITEMS: usize = 8_192;
/// The most of the uses that improvements spare, in percent, whatever they say.
pub const MOST_SPARED: u32 = 95;
/// The most more that improvements have a block give, in percent.
pub const MOST_GIVEN: u32 = 1_000;
/// The most more that improvements have one throw at once.
pub const MOST_THROWN: u32 = 8;
/// The most one value of a change says, in thousandths.
const MAX_VALUE: i32 = 1_000_000;
/// The widest two things thrown at once are apart, in thousandths of a degree.
const MAX_APART: i32 = 45_000;

/// What both sides know of an improvement.
///
/// Postcard writes it in the registry snapshot: the order of the fields is part of the format.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Improvement {
    /// `pack:name`.
    pub name: String,
    pub levels: u8,
    /// The items it may be on, sorted.
    pub on: Vec<ItemTypeId>,
    /// The numbers of those it is never beside, sorted: each names the other.
    pub excludes: Vec<u16>,
}

/// An improvement on a stack: its number, and its level.
pub type Carried = (u16, u8);

/// Why an improvement does not go on a stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotImproved {
    /// No pack has it.
    Unknown,
    /// It is not for that item.
    NotForIt,
    /// It has no such level, 0 included.
    NoSuchLevel,
    /// Another that is there excludes it.
    Excluded,
    /// It is there already, at that level or a higher one.
    AlreadyThere,
    /// The stack carries as many as one may.
    TooMany,
}

/// The improvements of a set of packs, in name order: each named by its place, the same for a server and its clients.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ImprovementTable(Vec<Improvement>);

impl ImprovementTable {
    /// These, checked: in name order with no name twice, each within its bounds, for some of so many `items`.
    pub fn new(all: Vec<Improvement>, items: usize) -> Result<Self, String> {
        let count = all.len();
        if count > MAX_IMPROVEMENTS {
            return Err(format!("{count} improvements, at most {MAX_IMPROVEMENTS}"));
        }
        if !all.is_sorted_by(|one, next| one.name < next.name) {
            return Err("the improvements are out of name order".to_owned());
        }
        for (number, one) in all.iter().enumerate() {
            let name = &one.name;
            let wrong = if !is_valid_name(name) || name.len() > MAX_BLOCK_NAME_LEN {
                "it is no name, `pack:name`"
            } else if !(1..=MAX_LEVELS).contains(&one.levels) {
                "`levels` is from 1 to 100"
            } else if one.on.len() > MAX_IMPROVED_ITEMS
                || !one.on.is_sorted_by(|one, next| one < next)
                || one
                    .on
                    .last()
                    .is_some_and(|item| usize::from(item.0) >= items)
            {
                "`on`: too many items, or items out of order"
            } else if !one.excludes.is_sorted_by(|one, next| one < next)
                || (one.excludes.iter()).any(|&other| {
                    let other = all.get(usize::from(other));
                    // Searched, not walked: a snapshot may say that a thousand exclude one another. In a list
                    // that is out of order the search may miss, and that list is refused too.
                    other.is_none_or(|other| {
                        let back = |back: &u16| usize::from(*back).cmp(&number);
                        other.name == *name || other.excludes.binary_search_by(back).is_err()
                    })
                })
            {
                "`excludes`: out of order, itself, or one that does not exclude it"
            } else {
                continue;
            };
            return Err(format!("improvement `{name}`: {wrong}"));
        }
        Ok(Self(all))
    }

    /// Each, in number order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Improvement> {
        self.0.iter()
    }

    #[must_use]
    pub fn get(&self, number: u16) -> Option<&Improvement> {
        self.0.get(usize::from(number))
    }

    /// The number of the improvement `name`.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<u16> {
        let found = self.0.binary_search_by(|one| one.name.as_str().cmp(name));
        u16::try_from(found.ok()?).ok()
    }

    /// The level that the improvement `number` goes to on a stack of `item` that carries `carried` and `others` more that
    /// no pack has: `level`, or without it one more than it has. What it carries is never lowered.
    pub fn raised(
        &self,
        item: ItemTypeId,
        (carried, others): (&[Carried], usize),
        (number, level): (u16, Option<u8>),
    ) -> Result<u8, NotImproved> {
        let one = self.get(number).ok_or(NotImproved::Unknown)?;
        if one.on.binary_search(&item).is_err() {
            return Err(NotImproved::NotForIt);
        }
        let has = (carried.iter()).find_map(|&(on, level)| (on == number).then_some(level));
        let level = match level {
            Some(level) if has.is_some_and(|has| has >= level) && level > 0 => {
                return Err(NotImproved::AlreadyThere);
            }
            Some(level) => level,
            None if has.is_some_and(|has| has >= one.levels) => {
                return Err(NotImproved::AlreadyThere);
            }
            None => has.unwrap_or(0).saturating_add(1),
        };
        if !(1..=one.levels).contains(&level) {
            return Err(NotImproved::NoSuchLevel);
        }
        let excluded = |&(on, _): &Carried| one.excludes.binary_search(&on).is_ok();
        if carried.iter().any(excluded) {
            return Err(NotImproved::Excluded);
        }
        if has.is_none() && carried.len().saturating_add(others) >= MAX_ON_A_STACK {
            return Err(NotImproved::TooMany);
        }
        Ok(level)
    }
}

/// `rules/improvements/<name>.ron`: something better about a stack, which it carries with a level. How it is had is
/// a recipe's (`improves`), a script's (`items.improve`) or an admin's (`/improve`).
///
/// ```ron
/// // content/mymod/rules/improvements/keen.ron
/// (
///     on: ["#mymod:blades"],
///     levels: 5,
///     excludes: ["mymod:blunt"],
///     changes: [strike(first: 1, each: 0.5), gives("mymod:quick_hands")],
/// )
/// ```
///
/// Its name is the text `<pack>.improvement.<name>` of the language files, its level beside it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImprovementRules {
    /// The items it may be on, `pack:name`, or `#pack:name` for those of a tag, 1 to 64 names.
    pub on: Vec<String>,
    /// The highest level it has, 1 to 100; 1 without this. A stack that had a higher one before an update keeps it, and
    /// this one counts.
    #[serde(default = "one")]
    pub levels: u8,
    /// The improvements it is never beside on one stack, `pack:name`, up to 64. Said by one of the two, it holds for both.
    #[serde(default)]
    pub excludes: Vec<String>,
    /// A name of your own, `pack:name`, up to one: two improvements of the same group are never on one stack. Another
    /// pack's improvement joins it by saying the same.
    #[serde(default)]
    pub group: Option<String>,
    /// What it changes, 1 to 8 things. None for one that only scripts read.
    #[serde(default)]
    pub changes: Vec<Change>,
}

const fn one() -> u8 {
    1
}

/// One thing an improvement changes. Each says a value for the `first` level, and one more for `each` level after it.
/// Those of several improvements on one stack are added up. An item that is worn out has none of them.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    /// How much more each blow of an item that `strikes` takes, in the units of the gauge of its harm, up to 1000.
    Strike {
        #[serde(deserialize_with = "thousandths")]
        first: i32,
        #[serde(default, deserialize_with = "thousandths")]
        each: i32,
    },
    /// How many of the uses it would lose are spared, in percent, 95 at most for all it carries: those it loses by mining,
    /// striking, throwing, working a block or being worn. What consuming it or a recipe takes is taken whole.
    Wear {
        #[serde(deserialize_with = "thousandths")]
        first: i32,
        #[serde(default, deserialize_with = "thousandths")]
        each: i32,
    },
    /// How much more the blocks that its player breaks with it give, and the creatures they use it on or kill with it, in
    /// percent, up to 1000: only the things of their `drops`, or of their tables, that say `improved: true`.
    AmountGiven {
        #[serde(deserialize_with = "thousandths")]
        first: i32,
        #[serde(default, deserialize_with = "thousandths")]
        each: i32,
    },
    /// How many more an item that `throws` sends at once, up to 8, each `apart` from the next, in degrees, up to 45 (5
    /// without this). They take nothing from its player, and are gone where they end.
    ThrowsMore {
        first: u8,
        #[serde(default)]
        each: u8,
        #[serde(default = "five_degrees", deserialize_with = "thousandths")]
        apart: i32,
    },
    /// The status, `pack:name`, that its player has for as long as the item is in hand, or worn for one that is `worn`:
    /// once more for each level, as its own file `stacks`. It mines faster, reaches further or strikes more often so.
    /// The status is held to what `held` asks of its own: no `lasts_s`, nothing `once`, and nothing else gives it.
    Gives(String),
    /// The status, `pack:name`, given to who is struck by a blow of it, for so many seconds.
    GivesStruck {
        status: String,
        #[serde(deserialize_with = "thousandths")]
        first: i32,
        #[serde(default, deserialize_with = "thousandths")]
        each: i32,
    },
}

const fn five_degrees() -> i32 {
    5_000
}

/// `first`, and `each` for every level after the first.
#[must_use]
pub fn at_level(first: i32, each: i32, level: u8) -> i32 {
    let more = i32::from(level.saturating_sub(1));
    first.saturating_add(each.saturating_mul(more))
}

impl ImprovementRules {
    /// What a file of `pack` says that cannot be, besides the items it is on.
    fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        if !(1..=MAX_NAMES).contains(&self.on.len()) {
            found.push(format!("`on` takes 1 to {MAX_NAMES} names"));
        }
        if !(1..=MAX_LEVELS).contains(&self.levels) {
            found.push(format!("`levels` is from 1 to {MAX_LEVELS}"));
        }
        if self.excludes.len() > MAX_NAMES {
            found.push(format!("`excludes` takes up to {MAX_NAMES} names"));
        }
        for other in &self.excludes {
            found.extend(may_name(pack, "improvement", other).err());
        }
        if let Some(group) = &self.group {
            found.extend(may_name(pack, "group", group).err());
        }
        if self.changes.len() > MAX_CHANGES {
            found.push(format!("more than {MAX_CHANGES} `changes`"));
        }
        for change in &self.changes {
            found.extend(change.problem(self.levels));
            if let Some(status) = change.status() {
                found.extend(may_name(pack, "status", status).err());
            }
        }
        found
    }
}

impl Change {
    /// Why it cannot be, on an improvement of so many `levels`: the highest is held to the bounds as the first is.
    fn problem(&self, levels: u8) -> Option<String> {
        let within = |field: &str, (first, each): (i32, i32), most: i32| {
            let last = at_level(first, each, levels);
            let sound = first > 0 && each >= 0 && last <= most;
            let most = most / 1_000;
            (!sound).then(|| format!("`{field}`: above 0, and up to {most} at its highest level"))
        };
        match *self {
            Self::Strike { first, each } => within("strike", (first, each), MAX_VALUE),
            Self::Wear { first, each } => within("wear", (first, each), 95_000),
            Self::AmountGiven { first, each } => within("amount_given", (first, each), MAX_VALUE),
            Self::ThrowsMore { first, each, apart } => {
                let most = i32::try_from(MOST_THROWN).unwrap_or(i32::MAX);
                if !(0..=MAX_APART).contains(&apart) {
                    return Some("`throws_more`: `apart` is from 0 to 45".to_owned());
                }
                let last = at_level(first.into(), each.into(), levels);
                (first == 0 || last > most)
                    .then(|| format!("`throws_more`: 1 to {most} at its highest level"))
            }
            Self::Gives(_) => None,
            Self::GivesStruck { first, each, .. } => {
                within("gives_struck", (first, each), MAX_STATUS_MS)
            }
        }
    }

    /// The status it gives, to its player or to who is struck.
    fn status(&self) -> Option<&str> {
        match self {
            Self::Gives(status) | Self::GivesStruck { status, .. } => Some(status),
            Self::Strike { .. }
            | Self::Wear { .. }
            | Self::AmountGiven { .. }
            | Self::ThrowsMore { .. } => None,
        }
    }
}

/// What the improvements of a set of packs change, by name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackImprovements(pub(crate) BTreeMap<String, ImprovementRules>);

impl PackImprovements {
    /// These, unchecked.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(all: impl IntoIterator<Item = (String, ImprovementRules)>) -> Self {
        Self(all.into_iter().collect())
    }

    /// Each with its name, sorted by it: in the order of the [`ImprovementTable`].
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &ImprovementRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    /// Each status that the holder of an improved item is given, with the first improvement by name that does.
    pub(crate) fn given(&self) -> BTreeMap<&str, &str> {
        let mut found = BTreeMap::new();
        for (name, rules) in self.iter() {
            for change in &rules.changes {
                if let Change::Gives(status) = change {
                    found.entry(status.as_str()).or_insert(name);
                }
            }
        }
        found
    }

    /// The same of those given to who is struck.
    pub(crate) fn given_struck(&self) -> impl Iterator<Item = (&str, &str)> {
        self.iter().flat_map(|(name, rules)| {
            rules.changes.iter().filter_map(move |change| match change {
                Change::GivesStruck { status, .. } => Some((status.as_str(), name)),
                _ => None,
            })
        })
    }
}
