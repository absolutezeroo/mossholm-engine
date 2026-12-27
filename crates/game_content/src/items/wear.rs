//! The `durability` section of an item file (ADR 0023): how many uses the item takes, what each thing
//! done with it costs, and what becomes of it at the end.
//!
//! The client is told how many uses there are, no more: an item whose wear has reached them does
//! nothing on both sides ([`ItemType::is_worn_out`]), whatever its end was to be. The costs and the end
//! are the server's alone: neither in the content hash nor sent.
//!
//! [`ItemType::is_worn_out`]: super::ItemType::is_worn_out

use serde::Deserialize;

/// The most uses one thing done may cost.
pub const MAX_USE_COST: u16 = 1000;

/// ```ron
/// // content/mymod/items/saw.ron
/// (
///     durability: (
///         max: 750,
///         costs: (mine: 2, use: 3),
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
    /// What becomes of it once they are all taken: `gone` without this.
    #[serde(default)]
    pub at_end: AtEnd,
}

impl Durability {
    /// One of `max` uses, each thing done costing what it does when nothing is said.
    pub fn of(max: u16) -> Self {
        Self {
            max,
            costs: UseCosts::default(),
            at_end: AtEnd::default(),
        }
    }
}

/// What each thing done with an item costs, in uses, 0 to 1000. One that costs more than what is left
/// is done all the same, and is the last.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UseCosts {
    /// A `tool` broke a block that takes time: 1 without this.
    pub mine: u16,
    /// Its use was told to the scripts (`items.on_used`): 0 without this. Once worn out, it is no longer
    /// told when it costs something.
    #[serde(rename = "use")]
    pub told: u16,
}

impl Default for UseCosts {
    fn default() -> Self {
        Self { mine: 1, told: 0 }
    }
}

/// What becomes of an item whose uses are all taken.
#[derive(Clone, PartialEq, Eq, Default, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtEnd {
    /// It is destroyed.
    #[default]
    Gone,
    /// It stays, worn out: it mines as a hand does and wears no more, until something mends it.
    Broken,
    /// It turns into this item, by full name, unworn, with what mods keep on it and the stacks inside it.
    /// That item stacks to 1, and holds as much if this one `holds`.
    Becomes(String),
}
