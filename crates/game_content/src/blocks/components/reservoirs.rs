//! What keeps a fluid (ADR 0098): the `reservoir` of a block, a quantity of one fluid that belongs to its
//! cell, and the two components of the blocks that move fluid by themselves, `draws` and `drains`. The fluids
//! a `reservoir` names are looked for once every pack is read ([`load_reservoirs`]). The server's alone: it
//! keeps the quantities, and clients see the level the block shows.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use game_voxel::registry::BlockTypeDef;
use game_voxel::{BlockRegistry, shape::CellTurn};
use serde::Deserialize;

use super::movers::Passes;
use super::responds::turns_of;
use super::senses::{Steps, fluids_named, only_problems, shown_problems};
use super::{Component, of_state};
use crate::blocks::shapes::LocalFace;
use crate::blocks::{BlockEntry, LoadedPacks};
use crate::{ContentError, LoadError};

/// What a source of a fluid comes to, in the unit every quantity is written in: its thousandths.
pub const SOURCE_AMOUNT: u32 = 1_000;
/// What a block may hold, and move at once, in thousandths of a source.
pub const FLUID_AMOUNTS: RangeInclusive<u32> = 1..=1_000_000_000;
/// The most entries of a reservoir's `sides`.
pub const MAX_RESERVOIR_SIDES: usize = 16;

/// Some sides of a reservoir, and what passes by them.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReservoirSide {
    /// The block's own sides, turned with it: `up`, `down`, `front`, `back`, `left`, `right`.
    pub from: Vec<LocalFace>,
    /// `put`, `take`, or both.
    pub may: Vec<Passes>,
}

/// An entry of a reservoir's `sides`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReservoirSideRule {
    pub from: Vec<LocalFace>,
    pub put: bool,
    pub take: bool,
}

/// What a `draws` or a `drains` moves.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PourRule {
    /// The sides where the other end is, the first first.
    pub sides: Vec<LocalFace>,
    /// Whether it takes, or makes, the sources that lie in the world.
    pub sources: bool,
    /// The most it moves at once from one block to another.
    pub amount: u32,
    pub every_ms: u32,
}

/// A type with a `reservoir`, by state index where it says so.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReservoirRule {
    pub holds: u32,
    /// What the file names: fluids, or tags of blocks (`#pack:name`); empty: any fluid.
    pub only: Vec<String>,
    /// The fluids these are, once [`load_reservoirs`] looked for them; `None`: any.
    pub accepts: Option<BTreeSet<String>>,
    /// In the order of the file; none: every side lets both ways.
    pub sides: Vec<ReservoirSideRule>,
    /// The level each state shows, when the block shows it.
    pub shown: Option<Steps>,
    pub draws: Vec<Option<PourRule>>,
    pub drains: Vec<Option<PourRule>>,
    /// How each state is turned.
    pub turns: Vec<CellTurn>,
}

/// Every type with a `reservoir` of a set of packs, by name.
pub type Reservoirs = BTreeMap<String, ReservoirRule>;

/// What a block moves at once when its file does not say.
pub(super) const fn amount() -> u32 {
    250
}

/// What is wrong with a `reservoir`, a `draws` or a `drains` of `block`, but for the fluids it names
/// ([`load_reservoirs`]).
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let mut problems = Vec::new();
    let twice = |field: &str, sides: &[LocalFace], problems: &mut Vec<String>| {
        for (at, side) in sides.iter().enumerate() {
            if sides.iter().take(at).any(|before| before == side) {
                problems.push(format!("`{field}` names `{}` twice", side.name()));
            }
        }
    };
    let bounded = |field: &str, amount: u32, problems: &mut Vec<String>| {
        if !FLUID_AMOUNTS.contains(&amount) {
            problems.push(format!(
                "`{field}: {amount}` is not from {} to {} thousandths of a source",
                FLUID_AMOUNTS.start(),
                FLUID_AMOUNTS.end()
            ));
        }
    };
    let (field, sides, sources, amount) = match component {
        Component::Reservoir {
            holds,
            accepts,
            shows,
            sides,
        } => {
            bounded("holds", *holds, &mut problems);
            problems.extend(only_problems("accepts", accepts));
            if let Some(shows) = shows {
                problems.extend(shown_problems(block, component, shows));
            }
            if sides.len() > MAX_RESERVOIR_SIDES {
                problems.push(format!(
                    "`sides` has {} entries, {MAX_RESERVOIR_SIDES} at most",
                    sides.len()
                ));
            }
            for side in sides {
                if side.from.is_empty() {
                    problems.push("`from` names no side: nothing passes there".to_owned());
                }
                if side.may.is_empty() {
                    problems.push("`may` is empty: write `put`, `take`, or both".to_owned());
                }
                twice("from", &side.from, &mut problems);
            }
            return problems;
        }
        Component::Draws {
            from,
            sources,
            amount,
            ..
        } => ("from", from, *sources, *amount),
        Component::Drains {
            to,
            sources,
            amount,
            ..
        } => ("to", to, *sources, *amount),
        _ => return problems,
    };
    if sides.is_empty() {
        problems.push(format!("`{field}` names no side: it moves nothing"));
    }
    twice(field, sides, &mut problems);
    bounded("amount", amount, &mut problems);
    let held = block
        .components
        .iter()
        .find_map(|placed| match placed.component {
            Component::Reservoir { holds, .. } => Some(holds),
            _ => None,
        });
    match held {
        None => problems.push(format!(
            "`{}` fills or empties the block's own `reservoir`: its root list has none",
            component.name()
        )),
        Some(holds) if sources && holds < SOURCE_AMOUNT => problems.push(format!(
            "`sources: true` needs room for a source: the `reservoir` holds {holds}, less than \
             {SOURCE_AMOUNT}"
        )),
        Some(_) => {}
    }
    problems
}

/// The rule of `component` when it is a `draws` or a `drains`, and whether it drains.
fn pour_of(component: &Component) -> Option<(bool, PourRule)> {
    let (drains, sides, sources, amount, every_ms) = match component {
        Component::Draws {
            from,
            sources,
            amount,
            every_ms,
        } => (false, from, sources, amount, every_ms),
        Component::Drains {
            to,
            sources,
            amount,
            every_ms,
        } => (true, to, sources, amount, every_ms),
        _ => return None,
    };
    let rule = PourRule {
        sides: sides.clone(),
        sources: *sources,
        amount: *amount,
        every_ms: *every_ms,
    };
    Some((drains, rule))
}

/// The reservoirs of `blocks`, those of `registry`. The fluids they name are not looked for yet.
pub(in crate::blocks) fn reservoirs_of<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry>,
    registry: &BlockRegistry,
) -> Reservoirs {
    let keeping: Vec<(&BlockEntry, &Component)> = blocks
        .filter_map(|block| {
            let mut own = block.components.iter().map(|placed| &placed.component);
            let reservoir =
                own.find(|component| matches!(component, Component::Reservoir { .. }))?;
            Some((block, reservoir))
        })
        .collect();
    if keeping.is_empty() {
        return Reservoirs::new();
    }
    let defs = registry.type_defs();
    let defs: BTreeMap<&str, &BlockTypeDef> =
        defs.iter().map(|def| (def.name.as_str(), def)).collect();
    let rules = keeping.into_iter().filter_map(|(block, component)| {
        let def = defs.get(block.name.as_str())?;
        Some((block.name.clone(), rule_of(block, component, def)?))
    });
    rules.collect()
}

fn rule_of(block: &BlockEntry, component: &Component, def: &BlockTypeDef) -> Option<ReservoirRule> {
    let Component::Reservoir {
        holds,
        accepts,
        shows,
        sides,
    } = component
    else {
        return None;
    };
    let (mut draws, mut drains) = (Vec::new(), Vec::new());
    for state in 0..def.state_keys().len() {
        let (mut drawn, mut drained) = (None, None);
        for component in of_state(block, def, state) {
            match pour_of(component) {
                Some((true, rule)) => drained = Some(rule),
                Some((false, rule)) => drawn = Some(rule),
                None => {}
            }
        }
        draws.push(drawn);
        drains.push(drained);
    }
    Some(ReservoirRule {
        holds: *holds,
        only: accepts.clone(),
        accepts: None,
        sides: sides
            .iter()
            .map(|side| ReservoirSideRule {
                from: side.from.clone(),
                put: side.may.contains(&Passes::Put),
                take: side.may.contains(&Passes::Take),
            })
            .collect(),
        shown: shows.as_deref().and_then(|shows| Steps::of(def, shows)),
        draws,
        drains,
        turns: turns_of(def),
    })
}

/// The reservoirs of `loaded`, with the fluids each of them names, those of its tags included. Every name
/// that nothing has is reported.
pub fn load_reservoirs(loaded: &LoadedPacks) -> Result<Reservoirs, LoadError> {
    let mut errors: Vec<ContentError> = Vec::new();
    let mut reservoirs = loaded.rules.reservoirs.clone();
    for (block, rule) in &mut reservoirs {
        if !rule.only.is_empty() {
            let named = (block.as_str(), "reservoir");
            rule.accepts = Some(fluids_named(loaded, named, &rule.only, &mut errors));
        }
    }
    if errors.is_empty() {
        Ok(reservoirs)
    } else {
        Err(LoadError::Invalid(errors))
    }
}
