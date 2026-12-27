//! The statuses items give for as long as they are held (ADR 0086), on the world's numbers ([`GivenKinds`]),
//! and those a player's give it now ([`ItemsGive`]): counted by `inventory` when what is in its hand changes,
//! followed here every tick ([`Lasting::follow_items`]).
//!
//! What is held alone decides of them: one that something else gave goes, one that something else took off
//! comes back.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::Component;
use game_content::items::HeldItems;

use super::Why;
use super::status::{Lasting, StatusKinds};

/// The statuses the packs' items give, by the item's name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct GivenKinds {
    held: BTreeMap<String, Vec<u16>>,
    /// All those an item gives.
    decided: BTreeSet<u16>,
}

impl GivenKinds {
    /// A status that is not there is given by nobody: the content's loader checked them.
    pub fn new(held: &HeldItems, statuses: &StatusKinds) -> Self {
        let held: BTreeMap<String, Vec<u16>> = (held.iter())
            .map(|(item, rules)| {
                let gives = rules.gives.iter();
                let gives = gives.filter_map(|name| statuses.number(name)).collect();
                (item.to_owned(), gives)
            })
            .collect();
        let decided = held.values().flatten().copied().collect();
        Self { held, decided }
    }

    /// Items that give these statuses, by number.
    #[cfg(test)]
    pub fn of_tests(held: &[(&str, &[u16])]) -> Self {
        let held: BTreeMap<String, Vec<u16>> = (held.iter())
            .map(|&(item, gives)| (item.to_owned(), gives.to_vec()))
            .collect();
        let decided = held.values().flatten().copied().collect();
        Self { held, decided }
    }

    /// What the item `name` gives whoever has it in hand.
    pub fn held(&self, name: &str) -> &[u16] {
        self.held.get(name).map_or(&[], Vec::as_slice)
    }

    /// Whether items alone decide of the status `kind`.
    pub fn decides(&self, kind: u16) -> bool {
        self.decided.contains(&kind)
    }
}

/// On a player: the statuses its items give it now, by number, and how many times each.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct ItemsGive(BTreeMap<u16, u8>);

impl ItemsGive {
    /// Those of `kinds`, one for each time an item gives it.
    pub fn of(kinds: impl IntoIterator<Item = u16>) -> Self {
        let mut all = BTreeMap::new();
        for kind in kinds {
            let times: &mut u8 = all.entry(kind).or_default();
            *times = times.saturating_add(1);
        }
        Self(all)
    }
}

impl Lasting<'_, '_> {
    /// Gives and takes off those the player's items decide of: `gives` says which it has.
    pub(super) fn follow_items(&mut self, gives: &ItemsGive) {
        let bodies = self.bodies;
        if bodies.given.decided.is_empty() {
            return;
        }
        let over = |name: &str| {
            let kind = bodies.statuses.number(name);
            kind.is_some_and(|kind| bodies.given.decides(kind) && !gives.0.contains_key(&kind))
        };
        self.keep(Why::Taken, |held| !over(held.name.as_str()));
        for (&kind, &times) in &gives.0 {
            self.hold(kind, times);
        }
    }
}
