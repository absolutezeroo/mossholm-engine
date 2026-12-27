//! `senses`: a block that counts the players or the stacks lying in a box around it, and shows how many in a
//! property of its own; what that does is for the rest of the block to say (its `signal`, its `responds`).
//! The server's alone: it counts, and clients see the block change. The items a file names are looked for
//! once the packs' tags of items are read ([`load_sensed`]).

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::{BlockTypeDef, is_valid_name};
use game_voxel::{BlockRegistry, shape::CellTurn};
use serde::Deserialize;

use super::responds::turns_of;
use super::{Component, ResponseAction};
use crate::blocks::properties::PropertyKind;
use crate::blocks::{BlockEntry, LoadedPacks};
use crate::gauges::may_name;
use crate::items::ItemTags;
use crate::{ContentError, LoadError};

/// The most cells along a side of the box.
pub const MAX_SENSED_SIDE: i16 = 16;
/// The farthest a cell of the box is from the block, along each axis.
pub const MAX_SENSED_AWAY: i8 = 16;
/// The most items and tags one block names.
pub const MAX_SENSED_NAMES: usize = 32;
/// The most a block shows.
pub const MAX_SENSED_STEPS: u8 = 15;
/// The longest a block keeps showing what it counts no more.
pub const MAX_SENSED_KEEPS_MS: u32 = 60_000;

/// What a `senses` counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Counted {
    /// The players any part of whose body is in the box: those a block feels under their feet.
    Players,
    /// The stacks of items lying with their middle in the box.
    Stacks,
    /// The items these stacks hold, all together.
    Items,
}

/// A type's `senses` as the server reads it, by state index where it says so.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SenseRule {
    pub counts: Counted,
    /// What the file names: items, or tags of them (`#pack:name`); empty: all.
    pub only: Vec<String>,
    /// The items these are, once [`load_sensed`] looked for them; `None`: all.
    pub takes: Option<BTreeSet<String>>,
    /// The box, from its first cell to the one past its last, before the block is turned.
    pub cells: [[i16; 3]; 2],
    /// How many make one step.
    pub each: u16,
    pub keeps_ms: u32,
    /// How each state is turned.
    pub turns: Vec<CellTurn>,
    /// The step each state shows.
    pub level: Vec<u8>,
    /// The state each state is when it shows each step, from 0 up.
    pub shows: Vec<Vec<usize>>,
}

/// Every `senses` of a set of packs, by the name of its block.
pub type Senses = BTreeMap<String, SenseRule>;

/// How long a block that does not say keeps showing what it counts no more.
pub(super) const fn keeps_ms() -> u32 {
    500
}

pub(super) const fn one() -> u16 {
    1
}

/// What `blocks`, those of `registry`, count. The items they name are not looked for yet.
pub(in crate::blocks) fn senses_of<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    registry: &BlockRegistry,
) -> Senses {
    let sensing: Vec<(&BlockEntry, &Component)> = blocks
        .filter_map(|block| {
            let mut own = block.components.iter().map(|placed| &placed.component);
            let senses = own.find(|component| matches!(component, Component::Senses { .. }))?;
            Some((block, senses))
        })
        .collect();
    if sensing.is_empty() {
        return Senses::new();
    }
    let defs = registry.type_defs();
    let defs: BTreeMap<&str, &BlockTypeDef> =
        defs.iter().map(|def| (def.name.as_str(), def)).collect();
    let rules = sensing.into_iter().filter_map(|(block, component)| {
        let def = defs.get(block.name.as_str())?;
        Some((block.name.clone(), rule_of(component, def)?))
    });
    rules.collect()
}

fn rule_of(component: &Component, def: &BlockTypeDef) -> Option<SenseRule> {
    let Component::Senses {
        counts,
        only,
        cells: [x, y, z, to_x, to_y, to_z],
        shows,
        each,
        keeps_ms,
    } = component
    else {
        return None;
    };
    let at = def.properties.iter().position(|one| one.name == *shows)?;
    let size = |at: usize| {
        def.properties
            .get(at)
            .map_or(1, |one| one.values.len().max(1))
    };
    let steps = size(at);
    // The last property is the fastest (`state_values`).
    let stride: usize = (at + 1..def.properties.len()).map(size).product();
    let states = 0..def.state_keys().len();
    let step = |state: usize| state / stride % steps;
    Some(SenseRule {
        counts: *counts,
        only: only.clone(),
        takes: None,
        cells: [
            [*x, *y, *z].map(i16::from),
            [*to_x, *to_y, *to_z].map(|to| i16::from(to) + 1),
        ],
        each: *each,
        keeps_ms: *keeps_ms,
        turns: turns_of(def),
        level: states
            .clone()
            .map(|state| u8::try_from(step(state)).unwrap_or(MAX_SENSED_STEPS))
            .collect(),
        shows: states
            .map(|state| {
                let none = state - step(state) * stride;
                (0..steps).map(|step| none + step * stride).collect()
            })
            .collect(),
    })
}

/// What is wrong with a `senses` of `block`, but for the items it names ([`load_sensed`]).
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Component::Senses {
        counts,
        only,
        cells,
        shows,
        each,
        keeps_ms,
    } = component
    else {
        return Vec::new();
    };
    let mut problems = box_problems(*cells);
    let kind = block.properties.get(shows);
    let shown = match kind {
        Some(PropertyKind::Bool) => true,
        Some(PropertyKind::Int(low, high)) => *low == 0 && (1..=MAX_SENSED_STEPS).contains(high),
        _ => false,
    };
    if !shown {
        problems.push(format!(
            "`shows` names `{shows}`, which is not a `bool` nor an `int(0, n)`, `n` from 1 to \
             {MAX_SENSED_STEPS}, declared in `properties`"
        ));
    }
    for placed in &block.components {
        if writes(&placed.component, shows) {
            problems.push(format!(
                "`{shows}` says what `senses` counts: `{}` never writes it",
                placed.component.name()
            ));
        }
    }
    if *each == 0 {
        problems.push("`each: 0`: one step is of one at least".to_owned());
    }
    if *keeps_ms > MAX_SENSED_KEEPS_MS {
        problems.push(format!(
            "`keeps_ms: {keeps_ms}` is past {MAX_SENSED_KEEPS_MS}"
        ));
    }
    if *counts == Counted::Players && !only.is_empty() {
        problems.push("`only` names items: it says nothing of `players`".to_owned());
    }
    problems.extend(only_problems(only));
    problems
}

/// What is wrong with a `box` of cells, its lowest then its highest.
pub(super) fn box_problems([x, y, z, to_x, to_y, to_z]: [i8; 6]) -> Vec<String> {
    let mut problems = Vec::new();
    for (axis, from, to) in [("x", x, to_x), ("y", y, to_y), ("z", z, to_z)] {
        let side = i16::from(to) - i16::from(from) + 1;
        if !(1..=MAX_SENSED_SIDE).contains(&side) {
            problems.push(format!(
                "`box` goes from {from} to {to} along {axis}: the lowest first, and \
                 {MAX_SENSED_SIDE} cells at most"
            ));
        } else if from.unsigned_abs().max(to.unsigned_abs()) > MAX_SENSED_AWAY.unsigned_abs() {
            problems.push(format!(
                "`box` goes from {from} to {to} along {axis}: no farther than {MAX_SENSED_AWAY} cells \
                 from the block"
            ));
        }
    }
    problems
}

/// What is wrong with the names of an `only`, but for those that nothing has ([`items_named`]).
pub(super) fn only_problems(only: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    if only.len() > MAX_SENSED_NAMES {
        let count = only.len();
        problems.push(format!(
            "`only` has {count} names, {MAX_SENSED_NAMES} at most"
        ));
    }
    for name in only {
        if !is_valid_name(name.strip_prefix('#').unwrap_or(name)) {
            problems.push(format!(
                "`{name}` is no name of an item, `pack:name`, nor of a tag of items, `#pack:name`"
            ));
        }
    }
    problems
}

/// Whether `component` writes the property `property`, which only a `senses` or a `matches` may.
pub(super) fn writes(component: &Component, property: &str) -> bool {
    match component {
        Component::Interact { property: own, .. } | Component::Swing { property: own } => {
            own == property
        }
        Component::Timed { property: own, .. } => own.as_deref() == Some(property),
        Component::Responds { rules } => (rules.iter().flat_map(|rule| &rule.actions)).any(
            |action| matches!(action, ResponseAction::Change { property: own, .. } if own == property),
        ),
        Component::Signal {
            carries,
            reads,
            compares,
            ..
        } => {
            let carried = carries.iter().map(|carried| &carried.shows);
            let compared = compares.iter().map(|compared| &compared.shows);
            let remembered = reads.iter().map(|read| &read.remembers);
            let mut own = carried.chain(compared).chain(remembered);
            own.any(|own| own == property)
        }
        Component::Works { state, .. } => state.contains_key(property),
        // Beside a `senses`, which says so of a `matches` too.
        Component::Matches { property: own, .. } => own == property,
        _ => false,
    }
}

/// What the blocks of `loaded` count, with the items each of them names, those of its tags included.
/// Every name that nothing has is reported.
pub fn load_sensed(loaded: &LoadedPacks, tags: &ItemTags) -> Result<Senses, LoadError> {
    let mut errors = Vec::new();
    let mut senses = loaded.rules.senses.clone();
    for (block, rule) in &mut senses {
        if rule.only.is_empty() {
            continue;
        }
        let takes = items_named(
            loaded,
            tags,
            (block.as_str(), "senses"),
            &rule.only,
            &mut errors,
        );
        rule.takes = Some(takes);
    }
    if errors.is_empty() {
        Ok(senses)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The items that `only`, of the component `component` of `block`, names, those of its tags included. What
/// nothing has, or what the block's pack may not name, is told in `errors`.
pub(super) fn items_named(
    loaded: &LoadedPacks,
    tags: &ItemTags,
    (block, component): (&str, &'static str),
    only: &[String],
    errors: &mut Vec<ContentError>,
) -> BTreeSet<String> {
    let mut takes = BTreeSet::new();
    let pack = block.split_once(':').map_or("", |(pack, _)| pack);
    let Some(pack) = loaded.manifest(pack) else {
        return takes;
    };
    for name in only {
        let tag = name.strip_prefix('#');
        let what = if tag.is_some() { "tag" } else { "item" };
        let named = may_name(pack, what, tag.unwrap_or(name));
        let found = named.and_then(|()| {
            if let Some(tag) = tag {
                let items = tags.items(tag);
                let items =
                    items.ok_or_else(|| format!("no loaded pack has the tag `{tag}` of items"))?;
                takes.extend(items.map(str::to_owned));
            } else if loaded.items.id_of(name).is_some() {
                takes.insert(name.clone());
            } else {
                return Err(format!("no loaded pack has the item `{name}`"));
            }
            Ok(())
        });
        if let Err(message) = found {
            errors.push(ContentError::ItemNamed {
                block: block.to_owned(),
                component,
                message,
            });
        }
    }
    takes
}
