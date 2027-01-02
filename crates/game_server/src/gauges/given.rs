//! The statuses items give for as long as they are held or worn (ADR 0086), on the world's numbers ([`GivenKinds`]),
//! and those a player's give it now ([`ItemsGive`]): counted by `inventory` when what it has on it changes,
//! followed here every tick ([`Lasting::follow_items`]).
//!
//! What is held or worn alone decides of them: one that something else gave goes, one that something else took off
//! comes back. What a realm gives whoever is in it ([`RealmGives`]) is counted with them: never saved as the player's, it goes as the
//! player leaves, however it leaves.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::Component;
use game_content::improvements::{Change, PackImprovements};
use game_content::items::HeldItems;
use game_content::realms::PackRealms;
use game_protocol::BoundedList;
use game_sim::{MAX_STATUSES, Status, Statuses};

use super::Why;
use super::status::{Lasting, StatusKinds};

/// The statuses the packs' items give, by the item's name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct GivenKinds {
    held: BTreeMap<String, Vec<u16>>,
    worn: BTreeMap<String, Vec<u16>>,
    drawn: BTreeMap<String, Vec<u16>>,
    /// All those an item or a realm gives.
    decided: BTreeSet<u16>,
}

impl GivenKinds {
    /// A status that is not there is given by nobody: the content's loader checked them.
    pub fn new(items: &HeldItems, statuses: &StatusKinds) -> Self {
        let numbers = |(item, gives): (&str, &[String])| {
            let gives = gives.iter().filter_map(|name| statuses.number(name));
            (item.to_owned(), gives.collect())
        };
        let held = items.iter().map(|(item, rules)| (item, &*rules.gives));
        let worn = items.worn().map(|(item, rules)| (item, &*rules.gives));
        let drawn = items.drawn().map(|(item, rules)| (item, &*rules.gives));
        let mut all = Self::of(held.map(numbers).collect(), worn.map(numbers).collect());
        all.drawn = drawn.map(numbers).collect();
        all.decided.extend(all.drawn.values().flatten());
        all
    }

    fn of(held: BTreeMap<String, Vec<u16>>, worn: BTreeMap<String, Vec<u16>>) -> Self {
        let decided = (held.values().chain(worn.values()).flatten().copied()).collect();
        Self {
            held,
            worn,
            drawn: BTreeMap::new(),
            decided,
        }
    }

    /// These, with what the improvements of stacks give (`crate::inventory::Improves`).
    pub fn and_improvements(mut self, packs: &PackImprovements, statuses: &StatusKinds) -> Self {
        let given = packs.iter().flat_map(|(_, rules)| &rules.changes);
        let given = given.filter_map(|change| match change {
            Change::Gives(status) => statuses.number(status),
            _ => None,
        });
        self.decided.extend(given);
        self
    }

    /// These, with what the packs' realms give whoever is in them.
    pub fn add_realms(&mut self, packs: &PackRealms, statuses: &StatusKinds) {
        let given = packs.iter().flat_map(|(_, realm)| &realm.statuses);
        (self.decided).extend(given.filter_map(|status| statuses.number(status)));
    }

    /// The same of an item that is drawn.
    #[cfg(test)]
    pub fn and_drawn(mut self, item: &str, gives: &[u16]) -> Self {
        self.drawn.insert(item.to_owned(), gives.to_vec());
        self.decided.extend(gives);
        self
    }

    /// Items that give these statuses, by number.
    #[cfg(test)]
    pub fn of_tests(held: &[(&str, &[u16])]) -> Self {
        let held: BTreeMap<String, Vec<u16>> = (held.iter())
            .map(|&(item, gives)| (item.to_owned(), gives.to_vec()))
            .collect();
        Self::of(held, BTreeMap::new())
    }

    /// The same of items that are worn.
    #[cfg(test)]
    pub fn of_worn(worn: &[(&str, &[u16])]) -> Self {
        let of = Self::of_tests(worn);
        Self::of(BTreeMap::new(), of.held)
    }

    /// What the item `name` gives whoever has it in hand.
    pub fn held(&self, name: &str) -> &[u16] {
        self.held.get(name).map_or(&[], Vec::as_slice)
    }

    /// What the item `name` gives whoever draws it, besides.
    pub fn drawn(&self, name: &str) -> &[u16] {
        self.drawn.get(name).map_or(&[], Vec::as_slice)
    }

    /// What the item `name` gives whoever wears it.
    pub fn worn(&self, name: &str) -> &[u16] {
        self.worn.get(name).map_or(&[], Vec::as_slice)
    }

    /// Whether items and realms alone decide of the status `kind`.
    pub fn decides(&self, kind: u16) -> bool {
        self.decided.contains(&kind)
    }
}

/// On a realm: the statuses it gives whoever is in it, by number (ADR 0109).
#[derive(Component, Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct RealmGives(pub Vec<u16>);

/// On a player: the statuses its items and its realm give it now, by number, and how many times each.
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

    /// These, and one time more each of `kinds`.
    pub fn and(mut self, kinds: &[u16]) -> Self {
        for &kind in kinds {
            let times = self.0.entry(kind).or_default();
            *times = times.saturating_add(1);
        }
        self
    }
}

/// The statuses `held` that a player enters the world with, after those its items `gives`: what is worn may raise
/// a gauge, which is brought within its bounds at once.
pub(crate) fn with_given(kinds: &StatusKinds, held: &Statuses, gives: &ItemsGive) -> Statuses {
    let given = gives.0.iter().filter_map(|(&kind, &times)| {
        let kind = kinds.get(kind)?;
        Some(kind.held_on(times))
    });
    let mut all: Vec<Status> = given.collect();
    for status in held.iter() {
        if all.iter().all(|other| other.name != status.name) {
            all.push(status.clone());
        }
    }
    all.truncate(MAX_STATUSES);
    Statuses(BoundedList::new(all).unwrap_or_default())
}

impl Lasting<'_, '_> {
    /// Gives and takes off those the player's items and its realm decide of: `gives` says which it has.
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
