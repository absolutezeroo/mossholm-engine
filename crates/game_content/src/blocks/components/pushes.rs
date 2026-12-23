//! Blocks that push others (ADR 0057): the `pushes` trait, a block that moves the ones before it a
//! cell at a time, and the `push` component, how a block takes it. Checked here and read as the
//! server's own data ([`PusherRule`], [`Pushed`]): the server alone makes a push, and clients see
//! the cells change.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{AIR_NAME, BlockRegistry, BlockTypeDef, Face};
use serde::Deserialize;

use super::multi_cell::cells_of;
use super::{Component, Condition, Named, Placed, all_properties, of_state, state_values};
use crate::ContentError;
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::{LocalFace, turn_of};
use crate::blocks::{BlockEntry, BlockTag};

/// The reserved property that tells how far a block that pushes is out: `0`, at rest, to its
/// reach.
pub const EXTENDED: &str = "extended";

/// The furthest a block that pushes goes out, in cells.
pub const MAX_PUSH_REACH: u8 = 8;
/// The most weight one push moves: with one at least a block, the most cells too.
pub const MAX_PUSH_STRENGTH: u8 = 64;
/// The longest wait before a block starts to go out or back, a minute.
pub const MAX_PUSH_DELAY_MS: u32 = 60_000;
/// The longest a block takes for one cell.
pub const MAX_PUSH_STEP_MS: u32 = 10_000;
/// The most blocks and tags one `sticks` names.
pub const MAX_STICKS: usize = 16;

/// The weight a push moves when its file does not say.
const STRENGTH: u8 = 12;
/// How long one cell takes when the file does not say.
const STEP_MS: u32 = 100;

/// What a push does to a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushReaction {
    /// It goes along, pushed or pulled.
    #[default]
    Moves,
    /// It goes along when pushed; nothing pulls it, nor does it stick to what sticks.
    Pushed,
    /// It breaks, and leaves nothing.
    Breaks,
    /// It stops the push.
    Stays,
}

/// Which of its neighbours a block takes along when it moves.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sticks {
    #[default]
    None,
    All,
    /// Those of its own type.
    Same,
    /// These alone: full names of blocks, or of tags (`#ns:tag`).
    Only(Vec<String>),
    /// Every one but these.
    But(Vec<String>),
}

impl Sticks {
    /// The names it lists.
    fn names(&self) -> &[String] {
        match self {
            Self::None | Self::All | Self::Same => &[],
            Self::Only(names) | Self::But(names) => names,
        }
    }

    /// Puts the members of each tag it names in the tag's place; a tag there is not has none.
    fn resolve(&mut self, tags: &BTreeMap<String, BlockTag>) {
        let (Self::Only(names) | Self::But(names)) = self else {
            return;
        };
        let mut resolved = BTreeSet::new();
        for name in std::mem::take(names) {
            match name.strip_prefix('#') {
                Some(tag) => {
                    resolved.extend(
                        tags.get(tag)
                            .into_iter()
                            .flat_map(|tag| &tag.members)
                            .cloned(),
                    );
                }
                None => {
                    resolved.insert(name);
                }
            }
        }
        names.extend(resolved);
    }
}

/// How one state takes a push (its `push` component).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pushed {
    pub reaction: PushReaction,
    /// What it takes of the push's strength, at least 1.
    pub weight: u8,
    pub sticks: Sticks,
}

/// A type's `pushes` component as the server reads it, by type name: never in the registry, its
/// snapshot or its hash.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PusherRule {
    /// Each state's, in state index order.
    pub states: Vec<PusherState>,
    /// The weight it moves at once.
    pub strength: u8,
    /// Whether it takes along the block before its head when it goes back.
    pub pulls: bool,
    /// The block it holds in the last cell it is out to, and the one in the cells before it.
    pub head: Option<String>,
    pub shaft: Option<String>,
    /// Milliseconds before its first step, out or back.
    pub delay_ms: u32,
    /// Milliseconds a step takes.
    pub step_ms: u32,
}

/// One state of a block that pushes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PusherState {
    /// How far out it is, and how far it wants to be.
    pub extended: u8,
    pub wanted: u8,
    /// The side it goes out to, in the world's axes.
    pub toward: Face,
}

/// The property `pushes` generates, for a block that goes out by `reach` cells.
pub(super) fn generated(reach: Option<u8>) -> (&'static str, PropertyKind, &'static str) {
    // A reach no block may have ([`problems`]) still gives a property of two values or more.
    let reach = reach.unwrap_or(1).clamp(1, MAX_PUSH_REACH);
    (EXTENDED, PropertyKind::Int(0, reach), "0")
}

/// What the packs say of pushing, by type name: server-side data, never in the registry, its
/// snapshot or its hash.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Pushes {
    /// The types that push; every other field is empty without one.
    pub pushers: BTreeMap<String, PusherRule>,
    /// How each state of the types that say takes a push, in state index order, with the members
    /// of a tag in its place.
    pub pushed: BTreeMap<String, Vec<Option<Pushed>>>,
}

impl Pushes {
    /// What `blocks`, those of `registry`, say; `tags`: every tag of the packs.
    pub(in crate::blocks) fn of<'a>(
        blocks: impl Iterator<Item = &'a BlockEntry> + Clone,
        registry: &BlockRegistry,
        tags: &BTreeMap<String, BlockTag>,
    ) -> Self {
        let pushes = |block: &BlockEntry| {
            let mut components = block.components.iter();
            components.any(|placed| matches!(placed.component, Component::Pushes { .. }))
        };
        if !blocks.clone().any(pushes) {
            return Self::default();
        }
        let defs = registry.type_defs();
        let defs: BTreeMap<&str, &BlockTypeDef> =
            defs.iter().map(|def| (def.name.as_str(), def)).collect();
        let mut all = Self::default();
        for block in blocks {
            let Some(def) = defs.get(block.name.as_str()) else {
                continue;
            };
            if let Some(rule) = type_pushes(block, def) {
                all.pushers.insert(block.name.clone(), rule);
            }
            if let Some(mut pushed) = type_pushed(block, def) {
                for pushed in pushed.iter_mut().flatten() {
                    pushed.sticks.resolve(tags);
                }
                all.pushed.insert(block.name.clone(), pushed);
            }
        }
        all
    }
}

/// How each state of `block`'s type `def` takes a push, in state index order; `None` when none of
/// them says. A member of a structure stays (ADR 0045: the others hold it, wherever they are).
fn type_pushed(block: &BlockEntry, def: &BlockTypeDef) -> Option<Vec<Option<Pushed>>> {
    let states = 0..def.state_keys().len();
    let mut components = block.components.iter();
    if components.any(|placed| matches!(placed.component, Component::Collapse { .. })) {
        let stays = Pushed {
            reaction: PushReaction::Stays,
            weight: 1,
            sticks: Sticks::None,
        };
        return Some(states.map(|_| Some(stays.clone())).collect());
    }
    let states: Vec<Option<Pushed>> = states
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(|component| match component {
                    Component::Push {
                        reaction,
                        weight,
                        sticks,
                    } => Some(Pushed {
                        reaction: *reaction,
                        weight: weight.unwrap_or(1).max(1),
                        sticks: sticks.clone(),
                    }),
                    _ => None,
                })
        })
        .collect();
    states.iter().any(Option::is_some).then_some(states)
}

/// `block`'s `pushes` component, `def` being its type.
fn type_pushes(block: &BlockEntry, def: &BlockTypeDef) -> Option<PusherRule> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Pushes {
                when,
                direction,
                reach,
                strength,
                pulls,
                head,
                shaft,
                delay_ms,
                step_ms,
            } => {
                let reach = reach.unwrap_or(1);
                let toward = direction.unwrap_or(LocalFace::Front).face();
                let of_state = |index: usize| {
                    let values = state_values(def, index);
                    let wants = when.iter().all(|(property, accepted)| {
                        values
                            .get(property.as_str())
                            .is_some_and(|value| accepted.0.iter().any(|one| one == value))
                    });
                    PusherState {
                        extended: values
                            .get(EXTENDED)
                            .and_then(|value| value.parse().ok())
                            .unwrap_or(0),
                        wanted: if wants { reach } else { 0 },
                        toward: turn_of(&values).face(toward),
                    }
                };
                Some(PusherRule {
                    states: (0..def.state_keys().len()).map(of_state).collect(),
                    strength: strength.unwrap_or(STRENGTH),
                    pulls: *pulls,
                    head: head.clone(),
                    shaft: shaft.clone(),
                    delay_ms: *delay_ms,
                    step_ms: step_ms.unwrap_or(STEP_MS),
                })
            }
            _ => None,
        })
}

/// What is wrong with a `push` or a `pushes` component of `block` (the blocks it names are
/// [`name_problems`]', the tags the tag readers').
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let mut problems = Vec::new();
    let mut between = |field: &str, value: u32, least: u32, most: u32| {
        if !(least..=most).contains(&value) {
            problems.push(format!("`{field}: {value}` is not from {least} to {most}"));
        }
    };
    match component {
        Component::Push { weight, sticks, .. } => {
            if let Some(weight) = weight {
                between("weight", u32::from(*weight), 1, MAX_PUSH_STRENGTH.into());
            }
            problems.extend(stick_problems(component, sticks));
        }
        Component::Pushes {
            when,
            reach,
            strength,
            shaft,
            delay_ms,
            step_ms,
            ..
        } => {
            if let Some(reach) = reach {
                between("reach", u32::from(*reach), 1, MAX_PUSH_REACH.into());
            }
            if let Some(strength) = strength {
                between(
                    "strength",
                    u32::from(*strength),
                    1,
                    MAX_PUSH_STRENGTH.into(),
                );
            }
            between("delay_ms", *delay_ms, 0, MAX_PUSH_DELAY_MS);
            if let Some(step_ms) = step_ms {
                between("step_ms", *step_ms, 0, MAX_PUSH_STEP_MS);
            }
            if shaft.is_some() && reach.unwrap_or(1) == 1 {
                problems.push(
                    "`shaft` on a block that goes out by one cell: only its head is ever there"
                        .to_owned(),
                );
            }
            problems.extend(when_problems(block, when));
        }
        _ => {}
    }
    problems
}

/// What is wrong with the `sticks` of a `push`.
fn stick_problems(component: &Component, sticks: &Sticks) -> Vec<String> {
    let mut problems = Vec::new();
    let names = sticks.names();
    if matches!(sticks, Sticks::Only(_) | Sticks::But(_)) && names.is_empty() {
        problems.push("`sticks` lists nothing: write `none` or `all`".to_owned());
    }
    if names.len() > MAX_STICKS {
        problems.push(format!(
            "`sticks` lists {} names: {MAX_STICKS} at most (a tag names many blocks)",
            names.len()
        ));
    }
    for (at, name) in names.iter().enumerate() {
        if names.iter().take(at).any(|before| before == name) {
            problems.push(format!("`sticks` lists `{name}` twice"));
        }
    }
    let alone = matches!(
        component,
        Component::Push {
            reaction: PushReaction::Breaks | PushReaction::Stays,
            ..
        }
    );
    if alone && *sticks != Sticks::None {
        problems.push("`sticks` on a block that never moves".to_owned());
    }
    problems
}

/// What is wrong with the states a `pushes` says want to be out: properties `block` does not have,
/// values they do not take, or how far out it is, which would answer itself.
fn when_problems(block: &BlockEntry, when: &BTreeMap<String, Condition>) -> Vec<String> {
    let mut problems = Vec::new();
    if when.is_empty() {
        problems.push("`when` is empty: name the states that want to be out".to_owned());
    }
    let properties = all_properties(block);
    for (property, accepted) in when {
        if property == EXTENDED {
            problems.push(format!(
                "`when` reads `{EXTENDED}`, which says where it is, not where it wants to be"
            ));
            continue;
        }
        let Some(kind) = properties.get(property) else {
            problems.push(format!("`when`: the block has no property `{property}`"));
            continue;
        };
        if accepted.0.is_empty() {
            problems.push(format!("`when`: `{property}` lists no value"));
        }
        let known = kind.values();
        for value in accepted.0.iter().filter(|value| !known.contains(value)) {
            problems.push(format!("`when`: `{value}` is not a value of `{property}`"));
        }
    }
    problems
}

/// What is wrong with the blocks a `push` or a `pushes` of `block` names, once every pack is loaded
/// (`known` answers what a name is, `None` for no block): a pack may name another's. What a block
/// holds out before it is a whole block of one cell, which neither pushes nor comes down by itself.
pub(in crate::blocks) fn name_problems<'a>(
    block: &BlockEntry,
    known: impl Fn(&str) -> Option<Named<'a>>,
) -> Vec<ContentError> {
    let stuck = |name: &str| match known(name) {
        None => Some("which is no block of the packs"),
        Some(_) if name == AIR_NAME => Some("which is nothing"),
        Some(_) => None,
    };
    let held = |name: &str| match known(name) {
        None => Some("which is no block of the packs"),
        Some(_) if name == AIR_NAME => Some("which is nothing: leave the field out"),
        Some(_) if name == block.name => Some("the block itself"),
        Some(other) if other.fluid => Some("a fluid, which lies in a layer of its own"),
        Some(other) if cells_of(other.block).is_some() => {
            Some("a block of several cells, and it fills one")
        }
        Some(other) if goes_by_itself(other.block) => {
            Some("a block that moves by itself, and it is held out")
        }
        Some(_) => None,
    };
    let mut errors = Vec::new();
    for placed in every_component(block) {
        let named: Vec<(&str, &str, Option<&str>)> = match &placed.component {
            Component::Push { sticks, .. } => sticks
                .names()
                .iter()
                .filter(|name| !name.starts_with('#'))
                .map(|name| ("sticks", name.as_str(), stuck(name)))
                .collect(),
            Component::Pushes { head, shaft, .. } => [("head", head), ("shaft", shaft)]
                .into_iter()
                .filter_map(|(field, name)| Some((field, name.as_deref()?)))
                .map(|(field, name)| (field, name, held(name)))
                .collect(),
            _ => Vec::new(),
        };
        for (field, name, why) in named {
            let Some(why) = why else { continue };
            errors.push(ContentError::Component {
                file: block.file.clone(),
                line: placed.line,
                col: placed.col,
                at: placed.component.name().to_owned(),
                message: format!("`{field}` names `{name}`, {why}"),
            });
        }
    }
    errors
}

/// The tags `component` names, without their `#`.
pub(in crate::blocks) fn tags_of(component: &Component) -> Vec<&str> {
    let Component::Push { sticks, .. } = component else {
        return Vec::new();
    };
    sticks
        .names()
        .iter()
        .filter_map(|name| name.strip_prefix('#'))
        .collect()
}

/// The components of `block`, its permutations' after its own.
pub(in crate::blocks) fn every_component(block: &BlockEntry) -> impl Iterator<Item = &Placed> {
    let permutations = block.permutations.iter();
    std::iter::once(&block.components)
        .chain(permutations.map(|permutation| &permutation.components))
        .flatten()
}

/// Whether `block` pushes, comes down or is a member of a structure.
fn goes_by_itself(block: &BlockEntry) -> bool {
    block.components.iter().any(|placed| {
        matches!(
            placed.component,
            Component::Pushes { .. } | Component::Falls { .. } | Component::Collapse { .. }
        )
    })
}

#[cfg(test)]
mod tests;
