//! `screens/<name>.ron`: what a screen may exchange. The order of each list is meaningful: a
//! message will name an entry by its index.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Contents of a definition file.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenDef {
    /// The groups of slots it shows, at most 256 slots in all.
    #[serde(default)]
    pub slots: Vec<SlotGroup>,
    /// What the server tells it, at most 64 values.
    #[serde(default)]
    pub values: Vec<ValueDef>,
    /// The names of what its buttons may ask the server, at most 64.
    #[serde(default)]
    pub actions: Vec<String>,
}

/// Whose slots a group shows.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum SlotHolder {
    /// The inventory of the player looking.
    #[default]
    Player,
    /// The container block the screen was opened on (ADR 0088).
    Block,
    /// The grid where the player looking lays what it makes something of (ADR 0092): its own, given back
    /// to its inventory when the screen closes.
    Grid,
}

impl ScreenDef {
    /// How many slots its groups show of `holder`: a holder's groups follow one another from
    /// its slot 0, in the definition's order.
    #[must_use]
    pub fn slots_of(&self, holder: SlotHolder) -> u16 {
        self.slots
            .iter()
            .filter(|group| group.from == holder)
            .fold(0, |total, group| total.saturating_add(group.count))
    }

    /// Its grid, if it has one: one group at most is `from: Grid`.
    #[must_use]
    pub fn grid(&self) -> Option<&SlotGroup> {
        self.slots
            .iter()
            .find(|group| group.from == SlotHolder::Grid)
    }
}

/// A run of slots the screen shows from one container.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotGroup {
    /// What the look calls it: 1 to 32 of `[a-z0-9_]`, once in the screen.
    pub name: String,
    /// How many slots, at least 1.
    pub count: u16,
    /// Whose they are: `Player`, the default, `Block`, the container the screen was opened on, or
    /// `Grid`, where the player lays what it makes something of. One group at most is a `Grid`.
    #[serde(default)]
    pub from: SlotHolder,
    /// Of a `Grid` only, where it is needed: how many columns it has, 1 to 9. Its `count` fills whole
    /// rows, 9 of them at most.
    #[serde(default)]
    pub columns: u8,
    /// Of a `Grid` only, where it is needed: the kinds of place it is, `pack:name` (files of
    /// `recipe_kinds/`), 1 to 8. It makes the recipes that name one of them in `at`.
    #[serde(default)]
    pub makes: Vec<String>,
}

/// One value the server tells the screen.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueDef {
    /// What the look calls it: 1 to 32 of `[a-z0-9_]`, once in the screen.
    pub name: String,
    /// What it holds.
    pub kind: ValueKind,
}

/// What a value holds, with its bounds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ValueKind {
    /// A whole number; `min` is below `max`.
    Number { min: i32, max: i32 },
    /// Yes or no.
    Flag,
    /// A text; `max_length` is 1 to 256.
    Text { max_length: u16 },
    /// An item.
    Item,
}

/// Every screen's definition by `pack:name`, in name order: a screen's number on the wire is
/// its place here. The server and its clients hold the same one, from the registry snapshot.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ScreenDefs(Vec<(String, ScreenDef)>);

impl ScreenDefs {
    pub fn new(screens: BTreeMap<String, ScreenDef>) -> Self {
        Self(screens.into_iter().collect())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &ScreenDef)> {
        self.0.iter().map(|(name, screen)| (name.as_str(), screen))
    }

    /// The screen of that number.
    pub fn get(&self, number: u16) -> Option<(&str, &ScreenDef)> {
        let (name, screen) = self.0.get(usize::from(number))?;
        Some((name, screen))
    }

    pub fn number_of(&self, name: &str) -> Option<u16> {
        let at = self
            .0
            .binary_search_by(|(held, _)| held.as_str().cmp(name))
            .ok()?;
        u16::try_from(at).ok()
    }
}
