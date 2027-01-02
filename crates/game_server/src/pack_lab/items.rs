//! The cases of the items: each does with one what its file says, as a player would, and looks at what came of it.

use std::fmt::Write as _;

use game_content::items::ItemType;

use super::Outcome;
use super::bench::{Bench, Lies};

/// Plays one check of an item on a player that has nothing.
pub(super) type Case = fn(&mut Bench, &ItemType) -> Outcome;

/// Who plays `check`; `None` for one that no case plays yet.
pub(super) fn case_of(check: &str) -> Option<Case> {
    match check {
        "stack" => Some(stacks),
        _ => None,
    }
}

/// Passed when `found` is what was `expected`.
fn judged(expected: &[Lies], found: &[Lies]) -> Outcome {
    if expected == found {
        return Outcome::Passed;
    }
    Outcome::Failed {
        expected: told(expected),
        found: told(found),
    }
}

/// These stacks in words.
fn told(stacks: &[Lies]) -> String {
    let mut text = String::new();
    for Lies { slot, name, count } in stacks {
        let comma = if text.is_empty() { "" } else { ", " };
        // Writing to a string cannot fail.
        let _ = write!(text, "{comma}{count} of {name} in slot {slot}");
    }
    if text.is_empty() {
        text.push_str("nothing");
    }
    text
}

/// One more than a stack holds is a full stack and one.
fn stacks(bench: &mut Bench, item: &ItemType) -> Outcome {
    let lies = |slot, count| Lies {
        slot,
        name: item.name.clone(),
        count,
    };
    bench.give(&item.name, u32::from(item.max_stack) + 1);
    judged(&[lies(0, item.max_stack), lies(1, 1)], &bench.stacks())
}
