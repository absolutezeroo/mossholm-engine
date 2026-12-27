//! `senses`: a block that counts the players, the stacks lying, what containers hold or the fluid in a box
//! around it, and shows how many in a property of its own; what that does is for the rest of the block to say (its `signal`, its `responds`).
//! The server's alone: it counts, and clients see the block change. The items a file names are looked for
//! once the packs' tags of items are read ([`load_sensed`]).

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::{BlockTypeDef, is_valid_name};
use game_voxel::{BlockRegistry, shape::CellTurn};
use serde::Deserialize;

use super::responds::turns_of;
use super::{Component, ResponseAction, Speed};
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::LocalFace;
use crate::blocks::{BlockEntry, LoadedPacks};
use crate::gauges::may_name;
use crate::items::ItemTags;
use crate::{ContentError, LoadError};

/// The most cells along a side of the box.
pub const MAX_SENSED_SIDE: i16 = 16;
/// The farthest a cell of the box is from the block, along each axis.
pub const MAX_SENSED_AWAY: i8 = 16;
/// The most cells of the box of a block that looks into each of them: for what containers hold, and fluids.
pub const MAX_SENSED_CELLS: i32 = 64;
/// The fastest a block asks a player to be, in blocks per second.
pub const MAX_SENSED_SPEED: f64 = 60.0;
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
    /// The items in the containers of the box, all together.
    Held,
    /// How full the containers of the box are, all together: a slot counts for the share of a whole stack it
    /// holds.
    Fullness,
    /// The fluid in the cells of the box: 8 for a source or one that falls, one less for each step it flowed.
    Fluid,
}

impl Counted {
    /// Whether it counts what containers hold.
    #[must_use]
    pub const fn is_held(self) -> bool {
        matches!(self, Self::Held | Self::Fullness)
    }

    /// Whether it counts stacks lying in the world.
    #[must_use]
    pub const fn is_lying(self) -> bool {
        matches!(self, Self::Stacks | Self::Items)
    }
}

/// A type's `senses` as the server reads it, by state index where it says so.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SenseRule {
    pub counts: Counted,
    /// What the file names: items, or blocks for `fluid`, or tags of them (`#pack:name`); empty: all.
    pub only: Vec<String>,
    /// The items or the blocks these are, once [`load_sensed`] looked for them; `None`: all.
    pub takes: Option<BTreeSet<String>>,
    /// The box, from its first cell to the one past its last, before the block is turned.
    pub cells: [[i16; 3]; 2],
    /// How many make one step.
    pub each: u16,
    pub keeps_ms: u32,
    /// The sides of the box a player has to have come by; empty: any, or none known.
    pub came_by: Vec<LocalFace>,
    /// Thousandths of a block per second a player has to move faster than.
    pub faster_than: Option<u32>,
    /// How each state is turned.
    pub turns: Vec<CellTurn>,
    /// The steps its states show.
    pub steps: Steps,
}

/// The steps that the states of a type show in one of its properties, a `bool` or an `int(0, n)`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Steps {
    /// The step each state shows.
    pub level: Vec<u8>,
    /// The state each state is when it shows each step, from 0 up.
    pub shows: Vec<Vec<usize>>,
}

impl Steps {
    /// Those of the property `shows` of `def`, if it has it.
    pub(super) fn of(def: &BlockTypeDef, shows: &str) -> Option<Self> {
        let at = def.properties.iter().position(|one| one.name == shows)?;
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
        Some(Self {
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
        came_by,
        faster_than,
    } = component
    else {
        return None;
    };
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
        came_by: came_by.clone(),
        faster_than: faster_than.map(thousandths),
        turns: turns_of(def),
        steps: Steps::of(def, shows)?,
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
        came_by,
        faster_than,
    } = component
    else {
        return Vec::new();
    };
    let mut problems = box_problems(*cells);
    problems.extend(shown_problems(block, component, shows));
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
    if *counts == Counted::Fullness {
        if !only.is_empty() {
            problems.push("`fullness` is of all the containers hold: no `only`".to_owned());
        }
        if *each != 1 {
            problems.push("`fullness` shares its steps itself: no `each`".to_owned());
        }
    }
    if counts.is_held() || *counts == Counted::Fluid {
        let [x, y, z, to_x, to_y, to_z] = cells.map(i32::from);
        let size = [to_x - x, to_y - y, to_z - z].map(|side| side + 1);
        if size.iter().product::<i32>() > MAX_SENSED_CELLS {
            problems.push(format!(
                "`box` has more than {MAX_SENSED_CELLS} cells, each looked into for what containers hold \
                 and for fluids"
            ));
        }
    }
    if *counts != Counted::Players && (!came_by.is_empty() || faster_than.is_some()) {
        problems.push("`came_by` and `faster_than` are said of `players` alone".to_owned());
    }
    for (at, side) in came_by.iter().enumerate() {
        if came_by.iter().take(at).any(|before| before == side) {
            problems.push("`came_by` names a side twice".to_owned());
        }
    }
    // Written so that a number that is none is refused too.
    if faster_than.is_some_and(|Speed(speed)| !(speed > 0.0 && speed <= MAX_SENSED_SPEED)) {
        problems.push(format!(
            "`faster_than` is not a speed above 0 and up to {MAX_SENSED_SPEED} blocks per second"
        ));
    }
    problems.extend(only_problems("only", only));
    problems
}

/// What is wrong with the property `shows` in which the component `own` of `block` shows a number.
pub(super) fn shown_problems(block: &BlockEntry, own: &Component, shows: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let shown = match block.properties.get(shows) {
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
        if placed.component.name() != own.name() && writes(&placed.component, shows) {
            problems.push(format!(
                "`{shows}` says what `{}` counts: `{}` never writes it",
                own.name(),
                placed.component.name()
            ));
        }
    }
    problems
}

/// `speed` in thousandths, one within the bounds of [`problems`].
fn thousandths(Speed(speed): Speed) -> u32 {
    let speed = (speed * 1000.0)
        .round()
        .clamp(0.0, MAX_SENSED_SPEED * 1000.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded, and held between 0 and 60,000 just above"
    )]
    let speed = speed as u32;
    speed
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

/// What is wrong with the names that `field` lists, but for those that nothing has ([`items_named`]).
pub(super) fn only_problems(field: &str, only: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    if only.len() > MAX_SENSED_NAMES {
        let count = only.len();
        problems.push(format!(
            "`{field}` has {count} names, {MAX_SENSED_NAMES} at most"
        ));
    }
    for name in only {
        if !is_valid_name(name.strip_prefix('#').unwrap_or(name)) {
            problems.push(format!(
                "`{name}` is no name, `pack:name`, nor one of a tag, `#pack:name`"
            ));
        }
    }
    problems
}

/// Whether `component` writes the property `property`, which only a `senses`, a `matches` or a `reservoir`
/// may.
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
        // Beside a `senses`, which says so of these too.
        Component::Matches { property: own, .. } => own == property,
        Component::Reservoir { shows: own, .. } => own.as_deref() == Some(property),
        _ => false,
    }
}

/// What the blocks of `loaded` count, with the items or the fluids each of them names, those of its tags
/// included.
/// Every name that nothing has is reported.
pub fn load_sensed(loaded: &LoadedPacks, tags: &ItemTags) -> Result<Senses, LoadError> {
    let mut errors = Vec::new();
    let mut senses = loaded.rules.senses.clone();
    for (block, rule) in &mut senses {
        if rule.only.is_empty() {
            continue;
        }
        let named = (block.as_str(), "senses");
        rule.takes = Some(if rule.counts == Counted::Fluid {
            fluids_named(loaded, named, &rule.only, &mut errors)
        } else {
            items_named(loaded, tags, named, &rule.only, &mut errors)
        });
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
    named: (&str, &'static str),
    only: &[String],
    errors: &mut Vec<ContentError>,
) -> BTreeSet<String> {
    let tagged = |tag: &str| -> Result<BTreeSet<String>, String> {
        let items = tags.items(tag);
        let items = items.ok_or_else(|| format!("no loaded pack has the tag `{tag}` of items"))?;
        Ok(items.map(str::to_owned).collect())
    };
    let one = |name: &str| {
        let known = loaded.items.id_of(name).is_some();
        known
            .then_some(())
            .ok_or_else(|| format!("no loaded pack has the item `{name}`"))
    };
    names_of(loaded, named, only, ("item", tagged, one), errors)
}

/// As [`items_named`], for the fluids that `only` names: blocks, or tags of blocks, whose other members count
/// for nothing.
pub(super) fn fluids_named(
    loaded: &LoadedPacks,
    named: (&str, &'static str),
    only: &[String],
    errors: &mut Vec<ContentError>,
) -> BTreeSet<String> {
    let registry = &loaded.registry;
    let flows = |name: &str| {
        let kind = registry.type_of(name);
        kind.is_some_and(|kind| registry.type_fluid(kind).is_some())
    };
    let tagged = |tag: &str| -> Result<BTreeSet<String>, String> {
        let members = loaded.tags.get(tag).map(|tag| &tag.members);
        let members =
            members.ok_or_else(|| format!("no loaded pack has the tag `{tag}` of blocks"))?;
        let fluids: BTreeSet<String> = members.iter().filter(|name| flows(name)).cloned().collect();
        if fluids.is_empty() {
            return Err(format!("no block of the tag `{tag}` is a fluid"));
        }
        Ok(fluids)
    };
    let one = |name: &str| {
        flows(name)
            .then_some(())
            .ok_or_else(|| format!("no loaded pack has the fluid `{name}`"))
    };
    names_of(loaded, named, only, ("block", tagged, one), errors)
}

/// The names `only` stands for: `tagged` says those of a tag, `one` whether a name is one, both of the kind
/// `what`.
fn names_of(
    loaded: &LoadedPacks,
    (block, component): (&str, &'static str),
    only: &[String],
    (what, tagged, one): (
        &str,
        impl Fn(&str) -> Result<BTreeSet<String>, String>,
        impl Fn(&str) -> Result<(), String>,
    ),
    errors: &mut Vec<ContentError>,
) -> BTreeSet<String> {
    let mut takes = BTreeSet::new();
    let pack = block.split_once(':').map_or("", |(pack, _)| pack);
    let Some(pack) = loaded.manifest(pack) else {
        return takes;
    };
    for name in only {
        let tag = name.strip_prefix('#');
        let what = if tag.is_some() { "tag" } else { what };
        let named = may_name(pack, what, tag.unwrap_or(name));
        let found = named.and_then(|()| {
            if let Some(tag) = tag {
                takes.extend(tagged(tag)?);
            } else {
                one(name)?;
                takes.insert(name.clone());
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
