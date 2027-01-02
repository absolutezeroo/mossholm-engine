//! The cases of the items: each does with one what its file says, as a player would, and looks at what came of it. What
//! a tool does to blocks is in `mined`, and what an item does to who consumes it in `consumed`.

mod consumed;
mod mined;

use std::fmt::Write as _;

use game_content::blocks::ServerRules;
use game_content::items::{AtEnd, ConsumedRules, Durability, ItemType};
use game_content::statuses::StatusRules;

use super::Outcome;
use super::bench::{Bench, Lies};

/// What a case is asked.
pub(super) struct Asked<'a> {
    pub item: &'a ItemType,
    pub check: &'a str,
    /// What the files of the packs say besides.
    pub rules: &'a ServerRules,
    /// What its file says it does to who consumes it.
    pub consumed: Option<&'a ConsumedRules>,
}

impl<'a> Asked<'a> {
    pub(super) fn new(item: &'a ItemType, check: &'a str, rules: &'a ServerRules) -> Self {
        let mut consumed = rules.consumed.iter();
        Self {
            item,
            check,
            rules,
            consumed: consumed
                .find(|(name, _)| *name == item.name)
                .map(|(_, does)| does),
        }
    }
}

/// Plays one check of an item on a player that has nothing. The error is why it did not pass.
pub(super) type Case = fn(&mut Bench, &Asked<'_>) -> Result<(), Outcome>;

/// Who plays `check`; `None` for one that no case plays yet.
pub(super) fn case_of(check: &str) -> Option<Case> {
    match check {
        "stack" => Some(stacks),
        "durability.mine" => Some(mined::wears),
        "consumed" => Some(consumed::does),
        "consumed.while_under" => Some(consumed::waits_for_its_gauges),
        "consumed.ends" => Some(consumed::ends),
        "durability.consumed" => Some(consumed::wears),
        _ if check.starts_with(mined::TOOL) => Some(mined::takes_its_time),
        _ => None,
    }
}

/// The statuses that the item gives for as long as it is in hand, with their names.
fn given_in_hand<'a>(asked: &Asked<'a>) -> impl Iterator<Item = (&'a str, &'a StatusRules)> {
    let (item, rules) = (asked.item, asked.rules);
    let held = (rules.held.iter()).filter(move |(name, _)| *name == item.name);
    held.flat_map(|(_, held)| &held.gives)
        .filter_map(move |given| (rules.statuses.iter()).find(|(name, _)| name == given))
}

/// Passed when `found` is what was `expected`. `after` says what was done, and is told when it is not.
fn judged(after: &str, expected: &[Lies], found: &[Lies]) -> Result<(), Outcome> {
    if expected == found {
        return Ok(());
    }
    Err(failed(
        told(expected),
        format!("{} after {after}", told(found)),
    ))
}

fn failed(expected: impl Into<String>, found: impl Into<String>) -> Outcome {
    Outcome::Failed {
        expected: expected.into(),
        found: found.into(),
    }
}

/// These stacks in words.
fn told(stacks: &[Lies]) -> String {
    let mut text = String::new();
    for Lies {
        slot,
        name,
        count,
        wear,
    } in stacks
    {
        let comma = if text.is_empty() { "" } else { ", " };
        // Writing to a string cannot fail.
        let _ = write!(text, "{comma}{count} of {name} in slot {slot}");
        if *wear > 0 {
            let _ = write!(text, " with {wear} uses taken");
        }
    }
    if text.is_empty() {
        text.push_str("nothing");
    }
    text
}

/// One more than a stack holds is a full stack and one.
fn stacks(bench: &mut Bench, asked: &Asked<'_>) -> Result<(), Outcome> {
    let item = asked.item;
    let lies = |slot, count| Lies {
        slot,
        name: item.name.clone(),
        count,
        wear: 0,
    };
    let given = u32::from(item.max_stack) + 1;
    bench.give(&item.name, given);
    let expected = [lies(0, item.max_stack), lies(1, 1)];
    judged(&format!("{given} given"), &expected, &bench.stacks())
}

/// What the hand has once `cost` more uses of `item` are taken, `wear` being so already: the last use is given whole,
/// even by one that has less left than it costs. `None`: it is destroyed.
fn worn(item: &ItemType, durability: &Durability, wear: u16, cost: u16) -> Option<Lies> {
    let lies = |name: &str, wear| Lies {
        slot: 0,
        name: name.to_owned(),
        count: 1,
        wear,
    };
    let wear = wear.saturating_add(cost);
    if wear < durability.max {
        return Some(lies(&item.name, wear));
    }
    match durability.at_end() {
        AtEnd::Gone => None,
        AtEnd::Broken => Some(lies(&item.name, durability.max)),
        AtEnd::Becomes(other) => Some(lies(other, 0)),
    }
}
