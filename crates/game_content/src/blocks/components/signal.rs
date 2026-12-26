//! A signal between blocks (ADR 0075): the `signal` component. A block gives one to the blocks beside
//! it, carries it from one to the next, each step taking some of its strength, or reads it and changes
//! when it comes and when it goes. Checked here and read as the server's own data ([`Signals`]): the
//! server alone works out how strong it is anywhere, and clients see the blocks change.
//!
//! What a carrier shows is worked out from the blocks that give, never counted from what it showed, so
//! nothing here says in which order blocks change.

use std::collections::BTreeMap;

use game_voxel::{BlockRegistry, registry::BlockTypeDef, shape::CellTurn};
use serde::Deserialize;

use super::interact::{MAX_REVERT_MS, MIN_REVERT_MS};
use super::multi_cell::cells_of;
use super::responds::{Asked, next_states, side_problems, turns_of};
use super::{Component, Condition, ResponseAction, all_properties, state_values};
use crate::blocks::BlockEntry;
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::LocalFace;

/// The strongest a signal is, and the most steps it goes when each takes the least.
pub const MAX_SIGNAL: u8 = 15;
/// The most `gives` of one block.
pub const MAX_SIGNAL_GIVES: usize = 16;
/// The most changes a block makes as a signal comes, or as it goes.
pub const MAX_SIGNAL_CHANGES: usize = 8;
/// The longest a block waits before it answers a signal.
pub const MAX_SIGNAL_DELAY_MS: u32 = 60_000;
const _: () = assert!(MAX_SIGNAL_DELAY_MS <= MAX_REVERT_MS);

/// What a block gives in some of its states.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalGiven {
    /// The states it gives in, as a permutation says them; empty: every one.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// How strong, 1 to [`MAX_SIGNAL`]. Of two for one side, the stronger.
    pub level: u8,
    /// The sides it gives to, the block's own; none named: all.
    #[serde(default)]
    pub sides: Vec<LocalFace>,
}

/// How a block carries a signal.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalCarried {
    /// The property, an `int(0, 15)`, that says how strong it is there.
    pub shows: String,
    /// What coming from another carrier takes of it, 1 to [`MAX_SIGNAL`]. What a block gives comes
    /// whole.
    #[serde(default = "one")]
    pub loss: u8,
    /// The sides it goes in and out by, the block's own; none named: all.
    #[serde(default)]
    pub sides: Vec<LocalFace>,
    /// Whether it also goes one block up and down, to another that climbs over the edge of the block
    /// beside it.
    #[serde(default)]
    pub climbs: bool,
}

/// How a block reads a signal.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalRead {
    /// The property, a `bool`, that remembers whether it is there: what tells its coming and its
    /// going from what a player did in between.
    pub remembers: String,
    /// How strong it must be, 1 to [`MAX_SIGNAL`].
    #[serde(default = "one")]
    pub at_least: u8,
    /// The sides it is read from, the block's own; none named: all.
    #[serde(default)]
    pub sides: Vec<LocalFace>,
    /// How long after it came or went the block answers, [`MIN_REVERT_MS`] to
    /// [`MAX_SIGNAL_DELAY_MS`]; 0: at the next tick. One that did not last that long is not answered.
    #[serde(default)]
    pub after_ms: u32,
    /// What changes as the signal comes: `change`s of the block's properties.
    #[serde(default)]
    pub rises: Vec<ResponseAction>,
    /// What changes as it goes, written the same way.
    #[serde(default)]
    pub falls: Vec<ResponseAction>,
}

/// The default of `loss` and of `at_least`.
const fn one() -> u8 {
    1
}

/// What the packs' blocks do of a signal, by type name: server-side data, never in the registry, its
/// snapshot or its hash.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Signals {
    pub types: BTreeMap<String, SignalRule>,
}

/// A type's part in a signal, as the server reads it. Its lists are in state index order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalRule {
    /// How each state is turned: its sides are the block's own.
    pub turns: Vec<CellTurn>,
    pub gives: Vec<SignalGives>,
    pub carries: Option<SignalCarries>,
    pub reads: Option<SignalReads>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalGives {
    /// Whether it gives in each state.
    pub states: Vec<bool>,
    pub level: u8,
    pub sides: Vec<LocalFace>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalCarries {
    pub loss: u8,
    pub sides: Vec<LocalFace>,
    pub climbs: bool,
    /// How strong each state shows it.
    pub level: Vec<u8>,
    /// The state each state is when it shows each strength, from 0 up.
    pub shows: Vec<[usize; MAX_SIGNAL as usize + 1]>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalReads {
    pub at_least: u8,
    pub sides: Vec<LocalFace>,
    pub after_ms: u32,
    /// Whether each state remembers a signal.
    pub remembers: Vec<bool>,
    /// What each state becomes when that is no longer so.
    pub turns_to: Vec<usize>,
}

/// A `signal`, taken apart.
struct Written<'a> {
    gives: &'a [SignalGiven],
    carries: Option<&'a SignalCarried>,
    reads: Option<&'a SignalRead>,
}

impl<'a> Written<'a> {
    fn of(component: &'a Component) -> Option<Self> {
        match component {
            Component::Signal {
                gives,
                carries,
                reads,
            } => Some(Self {
                gives,
                carries: carries.as_ref(),
                reads: reads.as_ref(),
            }),
            _ => None,
        }
    }
}

impl Signals {
    /// What `blocks`, those of `registry`, do of a signal.
    pub(in crate::blocks) fn of<'a>(
        blocks: impl Iterator<Item = &'a BlockEntry>,
        registry: &BlockRegistry,
    ) -> Self {
        let taking: Vec<(&BlockEntry, Written<'_>)> = blocks
            .filter_map(|block| {
                let mut components = block.components.iter();
                let written = components.find_map(|placed| Written::of(&placed.component))?;
                Some((block, written))
            })
            .collect();
        if taking.is_empty() {
            return Self::default();
        }
        let defs = registry.type_defs();
        let defs: BTreeMap<&str, &BlockTypeDef> =
            defs.iter().map(|def| (def.name.as_str(), def)).collect();
        let types = taking.into_iter().filter_map(|(block, written)| {
            let def = defs.get(block.name.as_str())?;
            Some((block.name.clone(), rule_of(block, &written, def)))
        });
        Self {
            types: types.collect(),
        }
    }
}

/// `written` read for `block`'s type `def`.
fn rule_of(block: &BlockEntry, written: &Written<'_>, def: &BlockTypeDef) -> SignalRule {
    let states: Vec<BTreeMap<&str, &str>> = (0..def.state_keys().len())
        .map(|index| state_values(def, index))
        .collect();
    let has = |values: &BTreeMap<&str, &str>, property: &str, accepted: &Condition| {
        let value = values.get(property);
        value.is_some_and(|value| accepted.0.iter().any(|one| one == value))
    };
    let gives = written.gives.iter().map(|given| SignalGives {
        states: states
            .iter()
            .map(|values| {
                let mut when = given.when.iter();
                when.all(|(property, accepted)| has(values, property, accepted))
            })
            .collect(),
        level: given.level,
        sides: given.sides.clone(),
    });
    let carries = written.carries.map(|carried| {
        let level = |values: &BTreeMap<&str, &str>| -> u8 {
            let shown = values.get(carried.shows.as_str());
            shown.and_then(|shown| shown.parse().ok()).unwrap_or(0)
        };
        let levels: Vec<u8> = states.iter().map(level).collect();
        // The last property is the fastest (`state_values`).
        let after = def
            .properties
            .iter()
            .skip_while(|one| one.name != carried.shows);
        let stride: usize = after.skip(1).map(|one| one.values.len().max(1)).product();
        let shows = levels.iter().enumerate().map(|(state, &level)| {
            let none = state.saturating_sub(usize::from(level) * stride);
            std::array::from_fn(|level| none + level * stride)
        });
        SignalCarries {
            loss: carried.loss,
            sides: carried.sides.clone(),
            climbs: carried.climbs,
            shows: shows.collect(),
            level: levels,
        }
    });
    let reads = written.reads.map(|read| {
        let kinds = all_properties(block);
        let remembers: Vec<bool> = states
            .iter()
            .map(|values| values.get(read.remembers.as_str()) == Some(&"true"))
            .collect();
        let after = |remembered: bool, actions: &[ResponseAction]| {
            let flip = ResponseAction::Change {
                property: read.remembers.clone(),
                action: super::InteractAction::Set {
                    value: (!remembered).to_string(),
                    from: Vec::new(),
                },
            };
            next_states(std::iter::once(&flip).chain(actions), def, &kinds)
        };
        let (rises, falls) = (after(false, &read.rises), after(true, &read.falls));
        let turns_to = remembers.iter().zip(rises.iter().zip(&falls));
        SignalReads {
            at_least: read.at_least,
            sides: read.sides.clone(),
            after_ms: read.after_ms,
            turns_to: turns_to
                .map(|(&remembered, (&risen, &fallen))| if remembered { fallen } else { risen })
                .collect(),
            remembers,
        }
    });
    SignalRule {
        gives: gives.collect(),
        carries,
        reads,
        turns: turns_of(def),
    }
}

/// What is wrong with a `signal` of `block`.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Some(Written {
        gives,
        carries,
        reads,
    }) = Written::of(component)
    else {
        return Vec::new();
    };
    let asked = Asked::of(block);
    let mut problems = Vec::new();
    if gives.is_empty() && carries.is_none() && reads.is_none() {
        problems
            .push("`signal` does nothing: it `gives` one, `carries` it or `reads` it".to_owned());
    }
    if carries.is_some() && (!gives.is_empty() || reads.is_some()) {
        problems.push(
            "`carries` beside `gives` or `reads`: a block that carries a signal does nothing else \
             of it"
                .to_owned(),
        );
    }
    if gives.len() > MAX_SIGNAL_GIVES {
        problems.push(format!(
            "{} `gives`: a block has {MAX_SIGNAL_GIVES} at most",
            gives.len()
        ));
    }
    for (at, given) in (1..).zip(gives) {
        let found = strength_problem("level", given.level)
            .into_iter()
            .chain(side_problems("sides", &given.sides))
            .chain(asked.state_problems("when", &given.when));
        problems.extend(found.map(|problem| format!("`gives` {at}: {problem}")));
    }
    if let Some(carried) = carries {
        let found = carried_problems(block, carried);
        problems.extend(found.into_iter().map(|one| format!("`carries`: {one}")));
    }
    if let Some(read) = reads {
        let found = read_problems(block, &asked, read);
        problems.extend(found.into_iter().map(|one| format!("`reads`: {one}")));
    }
    problems
}

fn strength_problem(field: &str, strength: u8) -> Option<String> {
    (!(1..=MAX_SIGNAL).contains(&strength))
        .then(|| format!("`{field}: {strength}` is not from 1 to {MAX_SIGNAL}"))
}

/// What is wrong with `property`, which the signal alone is to write: `kind`, declared in
/// `properties`, and written by nothing else of `block`.
fn owned_problems(
    block: &BlockEntry,
    field: &str,
    property: &str,
    kind: &PropertyKind,
) -> Vec<String> {
    let mut problems = Vec::new();
    if block.properties.get(property) != Some(kind) {
        let kind = match kind {
            PropertyKind::Bool => "a `bool`".to_owned(),
            PropertyKind::Int(low, high) => format!("an `int({low}, {high})`"),
            PropertyKind::Enum(_) => "an `enum`".to_owned(),
        };
        problems.push(format!(
            "`{field}` names `{property}`, which is not {kind} declared in `properties`"
        ));
    }
    let writes = |component: &Component| {
        match component {
        Component::Interact { property: own, .. } | Component::Swing { property: own } => {
            own == property
        }
        Component::Timed { property: own, .. } => own.as_deref() == Some(property),
        Component::Responds { rules } => rules.iter().flat_map(|rule| &rule.actions).any(
            |action| matches!(action, ResponseAction::Change { property: own, .. } if own == property),
        ),
        _ => false,
    }
    };
    for placed in &block.components {
        if writes(&placed.component) {
            problems.push(format!(
                "`{property}` is the signal's: `{}` never writes it",
                placed.component.name()
            ));
        }
    }
    problems
}

fn carried_problems(block: &BlockEntry, carried: &SignalCarried) -> Vec<String> {
    let mut problems = owned_problems(
        block,
        "shows",
        &carried.shows,
        &PropertyKind::Int(0, MAX_SIGNAL),
    );
    problems.extend(strength_problem("loss", carried.loss));
    problems.extend(side_problems("sides", &carried.sides));
    let across = [
        LocalFace::Front,
        LocalFace::Back,
        LocalFace::Left,
        LocalFace::Right,
    ];
    if carried.climbs
        && !carried.sides.is_empty()
        && !carried.sides.iter().any(|side| across.contains(side))
    {
        problems.push("`climbs` without a side to climb by".to_owned());
    }
    if cells_of(block).is_some() {
        problems.push("a block of several cells carries none: each would show its own".to_owned());
    }
    // A strength changes in many cells at once, after what the tick makes of the blocks: it may look
    // otherwise, but nothing else follows from it.
    let shows = |condition: &BTreeMap<String, Vec<String>>| condition.contains_key(&carried.shows);
    for permutation in block.permutations.iter().filter(|one| shows(&one.when)) {
        for placed in &permutation.components {
            if !matches!(
                placed.component,
                Component::Light { .. } | Component::Dampens { .. }
            ) {
                problems.push(format!(
                    "a permutation on `{}` sets `{}`: how strong the signal is changes the light \
                     and the look of a block, nothing else",
                    carried.shows,
                    placed.component.name()
                ));
            }
        }
    }
    let pushes = |component: &Component| matches!(component, Component::Pushes { .. });
    if block.components.iter().any(|one| pushes(&one.component)) {
        problems.push("a block that pushes reads a signal, it carries none".to_owned());
    }
    problems
}

fn read_problems(block: &BlockEntry, asked: &Asked<'_>, read: &SignalRead) -> Vec<String> {
    let mut problems = owned_problems(block, "remembers", &read.remembers, &PropertyKind::Bool);
    problems.extend(strength_problem("at_least", read.at_least));
    problems.extend(side_problems("sides", &read.sides));
    if read.after_ms != 0 && !(MIN_REVERT_MS..=MAX_SIGNAL_DELAY_MS).contains(&read.after_ms) {
        problems.push(format!(
            "`after_ms: {}` is not 0 nor from {MIN_REVERT_MS} to {MAX_SIGNAL_DELAY_MS}",
            read.after_ms
        ));
    }
    for (field, actions) in [("rises", &read.rises), ("falls", &read.falls)] {
        if actions.len() > MAX_SIGNAL_CHANGES {
            problems.push(format!(
                "`{field}` makes {} changes: {MAX_SIGNAL_CHANGES} at most",
                actions.len()
            ));
        }
        let mut changed: Vec<&str> = Vec::new();
        for action in actions {
            let ResponseAction::Change { property, action } = action else {
                problems.push(format!(
                    "`{field}` only `change`s the block: a `responds` rule on `changed` does the \
                     rest"
                ));
                continue;
            };
            if *property == read.remembers {
                problems.push(format!(
                    "`{field}` changes `{property}`, which `reads` writes"
                ));
            } else if changed.contains(&property.as_str()) {
                problems.push(format!("`{field}` changes `{property}` twice"));
            } else {
                changed.push(property);
                let found = asked.change_problems(property, action);
                problems.extend(found.into_iter().map(|one| format!("`{field}`: {one}")));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests;
