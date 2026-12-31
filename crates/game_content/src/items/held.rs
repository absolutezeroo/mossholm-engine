//! What an item does for whoever holds it in hand, `held` (ADR 0086): the statuses it gives for as long as it
//! is there. Read by the server alone, and neither hashed nor sent: a status comes to its player as any other.
//!
//! What is in hand alone decides of them. So nothing else gives one, which `load_statuses` checks once both
//! are read.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde::Deserialize;

use super::{DrawnRules, WornRules};
use crate::gauges::may_name;
use crate::pack::PackManifest;

/// The most statuses one item gives.
pub const MAX_GIVEN: usize = 8;

/// The `held` section of an item file.
///
/// ```ron
/// // content/mymod/items/long_hook.ron: whoever has it in hand is slower and reaches further
/// (stack: (max: 1), held: (gives: ["mymod:heavy", "mymod:drawn"]))
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeldRules {
    /// The statuses, `pack:name`, whoever has it in hand has for as long: 1 to 8, each without `lasts_s`, and
    /// moving no gauge at `once` nor its `max`. One worn out gives none. They are not saved. What is in hand
    /// alone decides of them: nothing else gives one, and what takes one off is undone at once.
    pub gives: Vec<String>,
}

impl HeldRules {
    /// What an item of `pack` says that cannot be.
    pub(super) fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        let count = self.gives.len();
        if !(1..=MAX_GIVEN).contains(&count) {
            found.push(format!("{count} statuses, expected 1 to {MAX_GIVEN}"));
        }
        let mut seen = BTreeSet::new();
        for status in &self.gives {
            found.extend(may_name(pack, "status", status).err());
            if !seen.insert(status) {
                found.push(format!("`{status}` twice"));
            }
        }
        found
    }
}

/// What the items of a set of packs do for whoever holds or wears them, by the item's name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct HeldItems {
    pub(super) held: BTreeMap<String, HeldRules>,
    pub(super) worn: BTreeMap<String, WornRules>,
    pub(super) drawn: BTreeMap<String, DrawnRules>,
    /// The numbers of the slots each of those is worn in, once every pack is read (`crate::worn::settle`).
    pub(crate) places: BTreeMap<String, Range<u16>>,
}

impl HeldItems {
    /// Those held, each with the name of its item, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &HeldRules)> {
        self.held.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    /// Those worn, each with the name of its item, sorted by it.
    pub fn worn(&self) -> impl ExactSizeIterator<Item = (&str, &WornRules)> {
        self.worn.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    /// Those drawn, each with the name of its item, sorted by it.
    pub fn drawn(&self) -> impl ExactSizeIterator<Item = (&str, &DrawnRules)> {
        self.drawn
            .iter()
            .map(|(name, rules)| (name.as_str(), rules))
    }

    /// The numbers of the slots the item `name` is worn in.
    #[must_use]
    pub fn places_of(&self, name: &str) -> Option<Range<u16>> {
        self.places.get(name).cloned()
    }

    /// The name of the slot the item `name` is worn in, `pack:name`.
    #[must_use]
    pub fn worn_in(&self, name: &str) -> Option<&str> {
        self.worn.get(name).map(|rules| rules.slot.as_str())
    }

    /// Whether the use of the item `name` puts it on.
    #[must_use]
    pub fn worn_by_use(&self, name: &str) -> bool {
        self.worn.get(name).is_some_and(|rules| rules.by_use)
    }

    /// Each status an item gives, with the first item by name that does: in hand before drawn, and that before worn.
    pub(crate) fn statuses(&self) -> BTreeMap<&str, &str> {
        let mut found = self.in_hand();
        for (item, rules) in self.drawn() {
            for status in &rules.gives {
                found.entry(status.as_str()).or_insert(item);
            }
        }
        for (item, rules) in self.worn() {
            for status in &rules.gives {
                found.entry(status.as_str()).or_insert(item);
            }
        }
        found
    }

    /// The same of what is in hand alone.
    pub(crate) fn in_hand(&self) -> BTreeMap<&str, &str> {
        let mut found = BTreeMap::new();
        for (item, rules) in self.iter() {
            for status in &rules.gives {
                found.entry(status.as_str()).or_insert(item);
            }
        }
        found
    }
}
