//! `worked`: a block that what a player holds turns into another, or into another state of itself, at a press of
//! use. Its rules are read and held to their own bounds here; the items, tags and blocks they name are looked for
//! once every pack is loaded (`crate::recipes`), which makes the table that both sides hold: a player's press is
//! predicted.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Component, Condition};
use crate::blocks::BlockEntry;
use crate::blocks::drops::LootTool;
use crate::blocks::shapes::LocalFace;

/// The most rules one block has.
pub const MAX_WORKED_RULES: usize = 16;

/// One rule of a `worked`: the first that fits the item in hand, the state and the face pressed is the one.
///
/// ```ron
/// worked(rules: [
///     (by: (class: "mymod:cutter"), into: "mymod:cut_block", gives: "mymod:offcuts"),
///     (by: "mymod:key", set: {"locked": false}, when: {"locked": true}, faces: [front]),
/// ])
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkedRule {
    /// What must be in hand: an item, `"pack:name"`, any item of a tag, `"#pack:name"`, or a tool of a class,
    /// `(class: "pack:name", tier: 1)`. One with no use left does nothing.
    pub by: LootTool,
    /// The block it becomes, `pack:name`: the properties both have keep their value. This or `set`.
    #[serde(default)]
    pub into: Option<String>,
    /// The properties it changes, each with its new value: `{"stage": 2}`. This or `into`.
    #[serde(default)]
    pub set: BTreeMap<String, Condition>,
    /// The sides of the block's own frame that are pressed, turned with each state; any when left out.
    #[serde(default)]
    pub faces: Vec<LocalFace>,
    /// The states it is in, one value or a list of them for each property; any when left out.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// What must be over the block: `clear`, nothing at all, no fluid either. Not looked at when left out.
    #[serde(default)]
    pub above: Option<WorkedAbove>,
    /// How many of the item in hand go (0: none; its uses are taken as its `durability` says).
    #[serde(default)]
    pub takes: u16,
    /// The item its player gets for what is taken, `pack:name`, one in all. Only with `takes`.
    #[serde(default)]
    pub leaves: Option<String>,
    /// What comes out of the block, as if it went: a table, `pack:name`, a file of `crafting/loot/`.
    #[serde(default)]
    pub gives: Option<String>,
}

/// What a rule asks of the cell over the block.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkedAbove {
    Clear,
}

/// The rules of `block`, none when nothing works it.
pub(in crate::blocks) fn type_worked(block: &BlockEntry) -> Option<Vec<WorkedRule>> {
    (block.components.iter()).find_map(|placed| match &placed.component {
        Component::Worked { rules } => Some(rules.clone()),
        _ => None,
    })
}

/// What is wrong with a `worked` of `block`, but for the items, the blocks and the tables it names.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Component::Worked { rules } = component else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    if rules.is_empty() || rules.len() > MAX_WORKED_RULES {
        let count = rules.len();
        problems.push(format!("{count} rules: 1 to {MAX_WORKED_RULES}"));
    }
    let contains = |name: &str| {
        let mut own = block.components.iter();
        own.any(|placed| placed.component.name() == name)
    };
    for (number, rule) in (1..).zip(rules) {
        let mut wrong = |message: &str| problems.push(format!("rule {number}: {message}"));
        if rule.into.is_some() != rule.set.is_empty() {
            wrong("what it becomes is said by `into` or by `set`, one of them");
        }
        if rule.into.is_some() && contains("container") {
            wrong("a block with a `container` keeps its stacks: `set` alone, no `into`");
        }
        if rule.leaves.is_some() && rule.takes == 0 {
            wrong("`leaves` is for an item taken: say how many it `takes`");
        }
        for (at, face) in rule.faces.iter().enumerate() {
            if rule.faces.iter().take(at).any(|before| before == face) {
                wrong(&format!("`faces` names `{}` twice", face.name()));
            }
        }
        for (property, Condition(values)) in rule.set.iter().chain(&rule.when) {
            if values.is_empty() {
                wrong(&format!("`{property}` has no value"));
            }
        }
        if rule.set.values().any(|Condition(values)| values.len() > 1) {
            wrong("`set` gives each property one value");
        }
    }
    problems
}
