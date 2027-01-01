//! The `durability` section of an item file (ADR 0023): how many uses the item takes, what each thing
//! done with it costs, what mends it, and what becomes of it at the end.
//!
//! The client is told how many uses there are, no more: an item whose wear has reached them does
//! nothing on both sides ([`ItemType::is_worn_out`]), whatever its end was to be. The costs and the end
//! are the server's alone: neither in the content hash nor sent. What mends it is a recipe like any other
//! (`crate::recipes`), which both sides know.
//!
//! [`ItemType::is_worn_out`]: super::ItemType::is_worn_out

use std::collections::BTreeMap;

use serde::Deserialize;

/// The most uses one thing done may cost.
pub const MAX_USE_COST: u16 = 1000;

/// ```ron
/// // content/mymod/items/saw.ron
/// (
///     durability: (
///         max: 750,
///         costs: (mine: 2, use: 3),
///         mends: [(with: "#mymod:blades", percent: 25, at: ["mymod:crafting"])],
///         at_end: becomes("mymod:broken_saw"),
///     ),
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Durability {
    /// How many uses it takes, 1 to 65535.
    pub max: u16,
    /// How many of them each thing done with it costs.
    #[serde(default)]
    pub costs: UseCosts,
    /// What mends it, at most 8 things. Each makes a recipe that takes the worn item and one of that thing,
    /// laid in any order: `<item>_mended`, then `<item>_mended_2`..., which a pack may `replaces`.
    #[serde(default)]
    pub mends: Vec<Mend>,
    /// What becomes of it once they are all taken. Without this, `gone` for one that is `consumed`; `broken`
    /// for one that something mends, or that `holds` stacks, which nothing may destroy; `gone` for any other.
    #[serde(default)]
    pub at_end: Option<AtEnd>,
}

/// One thing that mends an item: what mods keep on the item stays on it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mend {
    /// The item that mends it, `pack:name`, or any item of a tag, `#pack:name`. One is taken. The item
    /// itself makes one of two worn ones.
    pub with: String,
    /// How many of its `max` uses one gives back, in a hundred: 1 to 100.
    pub percent: u16,
    /// The kinds of place it is mended in, `pack:name` (files of `crafting/recipe_kinds/`), one at least.
    pub at: Vec<String>,
}

/// The most things that mend one item.
pub const MAX_MENDS: usize = 8;

impl Durability {
    /// One of `max` uses, each thing done costing what it does when nothing is said.
    pub fn of(max: u16) -> Self {
        Self {
            max,
            costs: UseCosts::default(),
            mends: Vec::new(),
            at_end: Some(AtEnd::Gone),
        }
    }

    /// What becomes of it once its uses are all taken.
    pub fn at_end(&self) -> &AtEnd {
        self.at_end.as_ref().unwrap_or(&AtEnd::Gone)
    }

    /// Settles the end of one that says none, `consumed` or not, that `holds` stacks or not.
    pub(super) fn settle(&mut self, consumed: bool, holds: bool) {
        if self.at_end.is_none() {
            let kept = (holds || !self.mends.is_empty()) && !consumed;
            self.at_end = Some(if kept { AtEnd::Broken } else { AtEnd::Gone });
        }
    }
}

/// What each thing done with an item costs, in uses, 0 to 1000. One that costs more than what is left
/// is done all the same, and is the last.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UseCosts {
    /// A `tool` broke a block that takes time: 1 without this.
    pub mine: u16,
    /// Its use was told to the scripts (`items.on_used`): 0 without this. Once worn out, it is no longer
    /// told when it costs something.
    #[serde(rename = "use")]
    pub told: u16,
    /// It worked a block (`worked`), which did not take the item itself: 1 without this.
    pub work: u16,
    /// A blow of what `strikes` struck someone, however many at once: 1 without this.
    pub strike: u16,
    /// It threw something, itself or what it `takes`, or was `drawn` and let go: 1 without this. Thrown itself, it is
    /// worn before it leaves.
    pub throw: u16,
    /// A harm took something from its player while it was `drawn`: 0 without this. What resists all of a harm so wears
    /// by none.
    pub guard: u16,
    /// Worn, a harm took something from its player: by harm, `pack:name`, the nearest counting for the kinds of
    /// it, `{"mymod:blow": 1}`. Nothing for a harm it does not say.
    pub harmed: BTreeMap<String, u16>,
}

impl Default for UseCosts {
    fn default() -> Self {
        Self {
            mine: 1,
            told: 0,
            work: 1,
            strike: 1,
            throw: 1,
            guard: 0,
            harmed: BTreeMap::new(),
        }
    }
}

/// What becomes of an item whose uses are all taken.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtEnd {
    /// It is destroyed.
    Gone,
    /// It stays, worn out: it mines as a hand does and wears no more, until something mends it.
    Broken,
    /// It turns into this item, by full name, unworn, with what mods keep on it and the stacks inside it.
    /// That item stacks to 1, and holds as much if this one `holds`.
    Becomes(String),
}

/// The wear of an item that takes `max` uses and had lost `wear` of them, once `percent` in a hundred of
/// the `max` are given back. One that had lost more than its type has since an update counts as worn out.
#[must_use]
pub fn mended(wear: u16, max: u16, percent: u16) -> u16 {
    let back = (u32::from(max) * u32::from(percent)).div_ceil(100);
    (wear.min(max)).saturating_sub(u16::try_from(back).unwrap_or(u16::MAX))
}
