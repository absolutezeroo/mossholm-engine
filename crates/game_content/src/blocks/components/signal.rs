//! A signal between blocks (ADR 0075): the `signal` component. A block gives one to the blocks beside
//! it, and through a whole one to what is around that one; it carries it from one to the next, each
//! step taking some of its strength; it reads it and changes when it comes and when it goes; or it
//! compares two. Checked here and read as the server's own data ([`Signals`]): the server alone works
//! out how strong it is anywhere, and clients see the blocks change. What tells where a wire goes is
//! shared with them ([`type_signal`]), since it is drawn there.
//!
//! What a carrier shows is worked out from the blocks that give, never counted from what it showed, so
//! nothing here says in which order blocks change.

use std::collections::BTreeMap;

use game_voxel::{
    BlockRegistry,
    registry::{BlockTypeDef, SignalShape},
    shape::CellTurn,
};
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
/// The most `reads` of one block.
pub const MAX_SIGNAL_READS: usize = 4;
/// The most `delays` of one of them.
pub const MAX_SIGNAL_DELAYS: usize = 16;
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
    #[serde(default)]
    pub level: Option<u8>,
    /// In place of `level`: the property, an `int(0, 15)`, that says how strong.
    #[serde(default)]
    pub shows: Option<String>,
    /// The sides it gives to, the block's own; none named: all.
    #[serde(default)]
    pub sides: Vec<LocalFace>,
    /// Those of them by which it also gives through the block there, when that one conducts, to all
    /// that is around it; none named: none.
    #[serde(default)]
    pub through: Vec<LocalFace>,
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
    /// beside it. A block that conducts, over the lower one, cuts it. One that lies on a wall goes over
    /// its edges the same way, and from one wall to the next or to the ground.
    #[serde(default)]
    pub climbs: bool,
    /// The side it lies on, the block's own: turned with its state, so that one block may lie on walls
    /// too. What `climbs` and `points` say of the ground is then said of the block there.
    #[serde(default = "down")]
    pub lies: LocalFace,
    /// Whether it gives what it carries only where it is drawn to go, and to the block it lies on: to
    /// blocks that read there, and through those that conduct. One that goes nowhere goes to its four
    /// sides, one that comes from a single side goes straight on. Without it, it gives to every block
    /// that reads by its `sides`, and through none.
    #[serde(default)]
    pub points: bool,
}

/// What a block hears of the signals beside it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hears {
    /// What gives there, what carries one there and what comes through a block that conducts.
    #[default]
    Any,
    /// Only what a block there gives by one of its `through` sides.
    Through,
}

/// How a block reads a signal.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalRead {
    /// The states it answers in, as a permutation says them; empty: every one. In another, what comes
    /// changes nothing, until it is in one of them again.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
    /// `any` (what gives there, what carries one there, and what comes through a block that conducts) or
    /// `through` (only what a block there gives by one of its `through` sides).
    #[serde(default)]
    pub hears: Hears,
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
    /// Other times in some states, in place of `after_ms`: the first that matches is the one.
    #[serde(default)]
    pub delays: Vec<SignalDelay>,
    /// Whether one that did not last that long is answered all the same, as if it had lasted as long.
    #[serde(default)]
    pub stretches: bool,
    /// What changes as the signal comes: `change`s of the block's properties.
    #[serde(default)]
    pub rises: Vec<ResponseAction>,
    /// What changes as it goes, written the same way.
    #[serde(default)]
    pub falls: Vec<ResponseAction>,
}

/// How long a block waits in some of its states.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalDelay {
    /// The states it waits so long in, as a permutation says them.
    pub when: BTreeMap<String, Condition>,
    /// How long, as the `after_ms` it takes the place of.
    pub after_ms: u32,
}

/// How a block compares signals.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalCompared {
    /// The property, an `int(0, 15)`, that says what comes of it.
    pub shows: String,
    /// The sides the signal comes by, the block's own.
    pub sides: Vec<LocalFace>,
    /// The sides those it is compared with come by, the block's own: the strongest is the one. There it
    /// hears only what carries a signal, and what gives one by a `through` side.
    pub against: Vec<LocalFace>,
    /// The states in which it comes out less the other, as a permutation says them. In every other one,
    /// and without it, the signal comes out whole, or not at all when the other is stronger.
    #[serde(default)]
    pub subtracts: Option<BTreeMap<String, Condition>>,
    /// How long after one of them changed it answers, [`MIN_REVERT_MS`] to [`MAX_SIGNAL_DELAY_MS`]; 0:
    /// at the next tick.
    #[serde(default)]
    pub after_ms: u32,
}

/// The default of `lies`.
const fn down() -> LocalFace {
    LocalFace::Down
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
    pub reads: Vec<SignalReads>,
    pub compares: Option<SignalCompares>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalGives {
    /// How strong in each state; 0: it gives none.
    pub level: Vec<u8>,
    pub sides: Vec<LocalFace>,
    /// None named: none.
    pub through: Vec<LocalFace>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalCarries {
    pub loss: u8,
    pub sides: Vec<LocalFace>,
    pub climbs: bool,
    pub points: bool,
    pub lies: LocalFace,
    pub shown: Shown,
}

/// A strength shown by the states of a type.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shown {
    /// How strong each state shows it.
    pub level: Vec<u8>,
    /// The state each state is when it shows each strength, from 0 up.
    pub shows: Vec<[usize; MAX_SIGNAL as usize + 1]>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalReads {
    /// Whether it answers in each state.
    pub answers: Vec<bool>,
    pub hears: Hears,
    pub at_least: u8,
    pub sides: Vec<LocalFace>,
    /// How long each state waits.
    pub after_ms: Vec<u32>,
    pub stretches: bool,
    /// Whether each state remembers a signal.
    pub remembers: Vec<bool>,
    /// What each state becomes when that is no longer so.
    pub turns_to: Vec<usize>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignalCompares {
    pub sides: Vec<LocalFace>,
    pub against: Vec<LocalFace>,
    /// Whether each state gives the one less the other.
    pub subtracts: Vec<bool>,
    pub after_ms: u32,
    pub shown: Shown,
}

/// A `signal`, taken apart.
struct Written<'a> {
    gives: &'a [SignalGiven],
    carries: Option<&'a SignalCarried>,
    reads: &'a [SignalRead],
    compares: Option<&'a SignalCompared>,
    conducts: Option<bool>,
}

impl<'a> Written<'a> {
    fn of(component: &'a Component) -> Option<Self> {
        match component {
            Component::Signal {
                gives,
                carries,
                reads,
                compares,
                conducts,
            } => Some(Self {
                gives,
                carries: carries.as_ref(),
                reads,
                compares: compares.as_ref(),
                conducts: *conducts,
            }),
            _ => None,
        }
    }
}

/// The part of `block` in signals, if it has one.
fn written(block: &BlockEntry) -> Option<Written<'_>> {
    let mut components = block.components.iter();
    components.find_map(|placed| Written::of(&placed.component))
}

/// What `block`, of type `def`, shows of its part in signals: where wires are drawn to it.
///
/// They are to what gives a signal, by the sides it does in one state or another, and to what both
/// gives and hears any, by the sides it hears by. What only reads one is drawn no wire to: the wire
/// that points to it does so because it goes that way.
pub(in crate::blocks) fn type_signal(
    block: &BlockEntry,
    def: &BlockTypeDef,
) -> Option<SignalShape> {
    let written = written(block)?;
    let every = |sides: &[LocalFace]| -> u8 {
        if sides.is_empty() {
            return game_voxel::shape::ALL_FACES;
        }
        sides
            .iter()
            .fold(0, |all, side| all | 1 << side.face() as u8)
    };
    let gives = written.gives.iter().map(|given| every(&given.sides));
    let mut own = gives.fold(0, |all, sides| all | sides);
    if own != 0 {
        let heard = written.reads.iter().filter(|read| read.hears == Hears::Any);
        own |= heard.fold(0, |all, read| all | every(&read.sides));
        own |= written.compares.map_or(0, |compared| {
            every(&compared.sides) | every(&compared.against)
        });
    }
    own |= written.carries.map_or(0, |carried| every(&carried.sides));
    let joins = turns_of(def).into_iter().map(|turn| {
        let faces = game_voxel::Face::ALL.into_iter();
        let faces = faces.filter(|&side| own & 1 << side as u8 != 0);
        faces.fold(0, |all, side| all | 1 << turn.face(side) as u8)
    });
    // Every other block is as those on the ground.
    let lies = written
        .carries
        .filter(|carried| carried.lies != LocalFace::Down);
    let lies = lies.map_or_else(Vec::new, |carried| {
        let turns = turns_of(def).into_iter();
        turns.map(|turn| turn.face(carried.lies.face())).collect()
    });
    Some(SignalShape {
        lies,
        joins: joins.collect(),
        conducts: written.conducts.unwrap_or(false),
        points: written.carries.is_some_and(|carried| carried.points),
        climbs: written.carries.is_some_and(|carried| carried.climbs),
    })
}

impl Signals {
    /// What `blocks`, those of `registry`, do of a signal.
    pub(in crate::blocks) fn of<'a>(
        blocks: impl Iterator<Item = &'a BlockEntry>,
        registry: &BlockRegistry,
    ) -> Self {
        let taking: Vec<(&BlockEntry, Written<'_>)> = blocks
            .filter_map(|block| Some((block, written(block)?)))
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

/// How strong each state shows `property`, an `int(0, 15)` of `def`, and what it is when it shows
/// another strength.
fn shown(property: &str, def: &BlockTypeDef, states: &[BTreeMap<&str, &str>]) -> Shown {
    let level = |values: &BTreeMap<&str, &str>| -> u8 {
        let shown = values.get(property);
        shown.and_then(|shown| shown.parse().ok()).unwrap_or(0)
    };
    let level: Vec<u8> = states.iter().map(level).collect();
    // The last property is the fastest (`state_values`).
    let after = def.properties.iter().skip_while(|one| one.name != property);
    let stride: usize = after.skip(1).map(|one| one.values.len().max(1)).product();
    let shows = level.iter().enumerate().map(|(state, &level)| {
        let none = state.saturating_sub(usize::from(level) * stride);
        std::array::from_fn(|level| none + level * stride)
    });
    Shown {
        shows: shows.collect(),
        level,
    }
}

/// `written` read for `block`'s type `def`.
fn rule_of(block: &BlockEntry, written: &Written<'_>, def: &BlockTypeDef) -> SignalRule {
    let states: Vec<BTreeMap<&str, &str>> = (0..def.state_keys().len())
        .map(|index| state_values(def, index))
        .collect();
    let holds = |values: &BTreeMap<&str, &str>, when: &BTreeMap<String, Condition>| {
        when.iter().all(|(property, accepted)| {
            let value = values.get(property.as_str());
            value.is_some_and(|value| accepted.0.iter().any(|one| one == value))
        })
    };
    let gives = written.gives.iter().map(|given| {
        let level = |values: &BTreeMap<&str, &str>| -> u8 {
            let shows = given.shows.as_ref();
            let shown = shows.and_then(|shows| values.get(shows.as_str())?.parse().ok());
            given.level.or(shown).unwrap_or(0)
        };
        SignalGives {
            level: states
                .iter()
                .map(|values| {
                    if holds(values, &given.when) {
                        level(values)
                    } else {
                        0
                    }
                })
                .collect(),
            sides: given.sides.clone(),
            through: given.through.clone(),
        }
    });
    let carries = written.carries.map(|carried| SignalCarries {
        loss: carried.loss,
        sides: carried.sides.clone(),
        climbs: carried.climbs,
        points: carried.points,
        lies: carried.lies,
        shown: shown(&carried.shows, def, &states),
    });
    let kinds = all_properties(block);
    let reads = written.reads.iter().map(|read| {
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
        let waits = |values: &BTreeMap<&str, &str>| {
            let mut delays = read.delays.iter();
            let own = delays.find(|delay| holds(values, &delay.when));
            own.map_or(read.after_ms, |delay| delay.after_ms)
        };
        SignalReads {
            answers: states
                .iter()
                .map(|values| holds(values, &read.when))
                .collect(),
            hears: read.hears,
            at_least: read.at_least,
            sides: read.sides.clone(),
            after_ms: states.iter().map(waits).collect(),
            stretches: read.stretches,
            turns_to: turns_to
                .map(|(&remembered, (&risen, &fallen))| if remembered { fallen } else { risen })
                .collect(),
            remembers,
        }
    });
    let compares = written.compares.map(|compared| SignalCompares {
        sides: compared.sides.clone(),
        against: compared.against.clone(),
        subtracts: states
            .iter()
            .map(|values| {
                let when = compared.subtracts.as_ref();
                when.is_some_and(|when| holds(values, when))
            })
            .collect(),
        after_ms: compared.after_ms,
        shown: shown(&compared.shows, def, &states),
    });
    SignalRule {
        gives: gives.collect(),
        carries,
        reads: reads.collect(),
        compares,
        turns: turns_of(def),
    }
}

/// What is wrong with a `signal` of `block`.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Some(written) = Written::of(component) else {
        return Vec::new();
    };
    let Written {
        gives,
        carries,
        reads,
        compares,
        conducts,
    } = written;
    let asked = Asked::of(block);
    let mut problems = Vec::new();
    let answers = !reads.is_empty() || compares.is_some();
    if gives.is_empty() && carries.is_none() && !answers && conducts.is_none() {
        problems.push(
            "`signal` does nothing: it `gives` one, `carries` it, `reads` it, `compares` two or \
             says whether it `conducts` them"
                .to_owned(),
        );
    }
    if carries.is_some() && (!gives.is_empty() || answers) {
        problems.push(
            "`carries` beside `gives`, `reads` or `compares`: a block that carries a signal does \
             nothing else of it"
                .to_owned(),
        );
    }
    for (field, count, most) in [
        ("gives", gives.len(), MAX_SIGNAL_GIVES),
        ("reads", reads.len(), MAX_SIGNAL_READS),
    ] {
        if count > most {
            problems.push(format!("{count} `{field}`: a block has {most} at most"));
        }
    }
    for (at, given) in (1..).zip(gives) {
        let found = given_problems(block, &asked, given);
        problems.extend(found.into_iter().map(|one| format!("`gives` {at}: {one}")));
    }
    if let Some(carried) = carries {
        let found = carried_problems(block, carried);
        problems.extend(found.into_iter().map(|one| format!("`carries`: {one}")));
    }
    for (at, read) in (1..).zip(reads) {
        let found = read_problems(block, &asked, read);
        problems.extend(found.into_iter().map(|one| format!("`reads` {at}: {one}")));
    }
    if let Some(compared) = compares {
        let found = compared_problems(block, &asked, compared);
        problems.extend(found.into_iter().map(|one| format!("`compares`: {one}")));
    }
    problems.extend(shared_problems(reads, compares));
    problems
}

/// What is wrong with `reads` and `compares` taken together: each writes what no other does.
fn shared_problems(reads: &[SignalRead], compares: Option<&SignalCompared>) -> Vec<String> {
    let mut owned: Vec<&str> = Vec::new();
    owned.extend(reads.iter().map(|read| read.remembers.as_str()));
    owned.extend(compares.map(|compared| compared.shows.as_str()));
    let mut problems = Vec::new();
    for (at, property) in owned.iter().enumerate() {
        if owned.iter().take(at).any(|before| before == property) {
            problems.push(format!("`{property}` is written by two of its answers"));
        }
    }
    for (at, read) in (1..).zip(reads) {
        for action in read.rises.iter().chain(&read.falls) {
            if let ResponseAction::Change { property, .. } = action
                && *property != read.remembers
                && owned.contains(&property.as_str())
            {
                problems.push(format!(
                    "`reads` {at} changes `{property}`, which another of its answers writes"
                ));
            }
        }
    }
    problems
}

fn given_problems(block: &BlockEntry, asked: &Asked<'_>, given: &SignalGiven) -> Vec<String> {
    let mut problems = Vec::new();
    match (given.level, &given.shows) {
        (Some(level), None) => problems.extend(strength_problem("level", level)),
        (None, Some(shows)) => {
            if block.properties.get(shows) != Some(&PropertyKind::Int(0, MAX_SIGNAL)) {
                problems.push(format!(
                    "`shows` names `{shows}`, which is not an `int(0, {MAX_SIGNAL})` declared in \
                     `properties`"
                ));
            }
        }
        _ => problems.push("either `level` or `shows` says how strong".to_owned()),
    }
    problems.extend(side_problems("sides", &given.sides));
    problems.extend(side_problems("through", &given.through));
    let mut through = given.through.iter();
    if let Some(side) = through.find(|side| !given.sides.is_empty() && !given.sides.contains(side))
    {
        problems.push(format!(
            "`through` names `{}`, which is not one of its `sides`",
            side.name()
        ));
    }
    problems.extend(asked.state_problems("when", &given.when));
    problems
}

fn delay_problem(after_ms: u32) -> Option<String> {
    (after_ms != 0 && !(MIN_REVERT_MS..=MAX_SIGNAL_DELAY_MS).contains(&after_ms)).then(|| {
        format!("`after_ms: {after_ms}` is not 0 nor from {MIN_REVERT_MS} to {MAX_SIGNAL_DELAY_MS}")
    })
}

fn compared_problems(
    block: &BlockEntry,
    asked: &Asked<'_>,
    compared: &SignalCompared,
) -> Vec<String> {
    let mut problems = owned_problems(
        block,
        "shows",
        &compared.shows,
        &PropertyKind::Int(0, MAX_SIGNAL),
    );
    for (field, sides) in [("sides", &compared.sides), ("against", &compared.against)] {
        if sides.is_empty() {
            problems.push(format!("`{field}` names no side"));
        }
        problems.extend(side_problems(field, sides));
    }
    let mut against = compared.against.iter();
    if let Some(side) = against.find(|side| compared.sides.contains(side)) {
        problems.push(format!(
            "`{}` is among `sides` and `against`: it would be compared with itself",
            side.name()
        ));
    }
    if let Some(when) = &compared.subtracts {
        problems.extend(asked.state_problems("subtracts", when));
        if when.contains_key(&compared.shows) {
            problems.push(format!(
                "`subtracts` names `{}`, which says what came of it",
                compared.shows
            ));
        }
    }
    problems.extend(delay_problem(compared.after_ms));
    if cells_of(block).is_some() {
        problems.push("a block of several cells compares none: each would show its own".to_owned());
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
    let ways = game_voxel::registry::ways_along(carried.lies.face());
    let mut sides = carried.sides.iter();
    if !carried.sides.is_empty() && !sides.any(|side| ways.contains(&side.face())) {
        if carried.climbs {
            problems.push("`climbs` without a side to climb by".to_owned());
        }
        if carried.points {
            problems.push("`points` without a side to point to".to_owned());
        }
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
    problems.extend(asked.state_problems("when", &read.when));
    if read.when.contains_key(&read.remembers) {
        problems.push(format!(
            "`when` names `{}`, which it writes: it would answer once and never again",
            read.remembers
        ));
    }
    problems.extend(delay_problem(read.after_ms));
    if read.delays.len() > MAX_SIGNAL_DELAYS {
        problems.push(format!(
            "{} `delays`: {MAX_SIGNAL_DELAYS} at most",
            read.delays.len()
        ));
    }
    for (at, delay) in (1..).zip(&read.delays) {
        let found = asked.state_problems("when", &delay.when);
        let found = found.into_iter().chain(delay_problem(delay.after_ms));
        problems.extend(found.map(|one| format!("`delays` {at}: {one}")));
    }
    let mut waits =
        std::iter::once(read.after_ms).chain(read.delays.iter().map(|one| one.after_ms));
    if read.stretches && waits.all(|after| after == 0) {
        problems.push("`stretches` without a time to stretch to: it waits for none".to_owned());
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
