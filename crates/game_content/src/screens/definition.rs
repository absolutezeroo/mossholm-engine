//! `screens/<name>.ron`: what a screen may exchange. The order of each list is meaningful: a
//! message will name an entry by its index.

use std::collections::BTreeMap;
use std::ops::Range;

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
    /// Where the player looking wears things, the slots that packs declare (`worn_slots/`).
    Worn,
    /// The item the player looking used, which holds stacks and names this screen in its `holds`.
    Held,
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

    /// Its groups, each with the slots of its holder that it shows.
    pub fn groups(&self) -> impl Iterator<Item = (&SlotGroup, Range<u16>)> {
        let mut next = [0_u16; 5];
        self.slots.iter().map(move |group| {
            let [player, block, grid, worn, held] = &mut next;
            let next = match group.from {
                SlotHolder::Player => player,
                SlotHolder::Block => block,
                SlotHolder::Grid => grid,
                // Counted, not numbered: `SlotGroup::worn` says which each is.
                SlotHolder::Worn => worn,
                SlotHolder::Held => held,
            };
            let first = *next;
            *next = first.saturating_add(group.count);
            (group, first..*next)
        })
    }

    /// Its group `name`, with the slots of its holder that it shows.
    #[must_use]
    pub fn group(&self, name: &str) -> Option<(&SlotGroup, Range<u16>)> {
        self.groups().find(|(group, _)| group.name == name)
    }

    /// Takes out what its groups accept, for the server alone to know: the slots of the block that do not
    /// take anything.
    pub(crate) fn take_accepted(&mut self) -> Vec<(Range<u16>, Accepts)> {
        let ranges: Vec<Range<u16>> = self.groups().map(|(_, slots)| slots).collect();
        let groups = self.slots.iter_mut().zip(ranges);
        let taken = groups.map(|(group, slots)| (slots, std::mem::take(&mut group.accepts)));
        taken
            .filter(|(_, accepts)| *accepts != Accepts::Anything)
            .collect()
    }
}

/// What the slots of a container take from players and scripts. What the block itself puts there is not
/// judged by it.
#[derive(Clone, PartialEq, Eq, Default, Debug, Deserialize)]
pub enum Accepts {
    /// Any item; where the group `makes` something, those that its recipes take.
    #[default]
    Anything,
    /// The items that burn (`fuel` in their files).
    Fuel,
    /// None: what is made comes out of them.
    Nothing,
    /// These items, `pack:name`, and those of these tags, `#pack:name`: 1 to 64 of them.
    Items(Vec<String>),
}

/// A run of slots the screen shows from one container.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotGroup {
    /// What the look calls it: 1 to 32 of `[a-z0-9_]`, once in the screen.
    pub name: String,
    /// How many slots, at least 1. A group `from: Worn` does not say it: it has as many as it shows.
    #[serde(default)]
    pub count: u16,
    /// Whose they are: `Player`, the default, `Block`, the container the screen was opened on,
    /// `Grid`, where the player lays what it makes something of, `Worn`, where it wears things, or `Held`, what
    /// is in the item it used, whose `holds` names this screen. One group at most is a `Grid`, and no screen has
    /// both a `Block` and a `Held`.
    #[serde(default)]
    pub from: SlotHolder,
    /// Of what `makes` something: how many columns it has, 1 to 9. Its `count` fills whole rows, 9 of them
    /// at most. A `Grid` says it; a `Block` that does not is one row.
    #[serde(default)]
    pub columns: u8,
    /// The kinds of place it is, `pack:name` (files of `recipe_kinds/`), 1 to 8: it makes the recipes that
    /// name one of them in `at`. A `Grid` says it, and the `input` of a block that `works`.
    #[serde(default)]
    pub makes: Vec<String>,
    /// Of a `Block` only: what its slots take. `Anything`, the default, or those that its recipes take
    /// where it `makes` something; `Fuel`; `Nothing`; or `Items(["pack:item", "#pack:tag"])`.
    #[serde(default, skip_serializing)]
    pub accepts: Accepts,
    /// Of a `Worn` only: the slots it shows, `pack:name` (files of `worn_slots/`), in this order. Left out, all
    /// those that no other group of the screen names, in their own order: also those of packs it knows nothing
    /// of. One group at most leaves it out.
    #[serde(default, skip_serializing)]
    pub slots: Vec<String>,
    /// Those slots, one for each of its `count`: found once every pack is read.
    #[serde(skip_deserializing)]
    pub worn: Vec<WornPlace>,
}

/// One of the slots where a player wears things, as a screen shows it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct WornPlace {
    /// Its number in the content.
    pub number: u16,
    /// Its name, `pack:name`: several have one when there are several of it (`count` of its file).
    pub slot: String,
}

impl SlotGroup {
    /// How many slots wide what is laid in it is.
    #[must_use]
    pub fn width(&self) -> u16 {
        match self.columns {
            0 => self.count,
            columns => u16::from(columns),
        }
    }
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

    /// Each with its name, for what only the whole content tells of them.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut ScreenDef)> {
        (self.0.iter_mut()).map(|(name, screen)| (name.as_str(), screen))
    }

    pub fn number_of(&self, name: &str) -> Option<u16> {
        let at = self
            .0
            .binary_search_by(|(held, _)| held.as_str().cmp(name))
            .ok()?;
        u16::try_from(at).ok()
    }
}
