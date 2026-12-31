//! `hurts` and `cushions` (ADR 0086): what a block does to a body that touches it or falls on it; and
//! `destroys_items` (ADR 0091): what it does to the stacks that lie against it.
//! The server's alone; the kinds of harm they name are the packs' (`rules/harms/<name>.ron`), checked
//! once these are read ([`crate::pack_rules::load_harms`]).

use std::collections::BTreeMap;

use game_voxel::BlockRegistry;
use game_voxel::registry::{BlockTypeDef, is_valid_name};

use super::{Component, of_state};
use crate::blocks::BlockEntry;

/// How long goes by between two harms of a `hurts` that does not say, in milliseconds.
pub(super) const fn hurts_every_ms() -> u32 {
    500
}

/// The least and the most of the `every_ms` of a `hurts`, and of a fluid's `contact`.
pub const HURTS_MS_RANGE: std::ops::RangeInclusive<u32> = 100..=600_000;

/// The harm a block does to a body that touches it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hurts {
    /// The kind of harm, `pack:name`.
    pub harm: String,
    /// How much it takes each time, in thousandths; above 0.
    pub amount: i32,
    pub every_ms: u32,
    /// Whether a body that sneaks takes none.
    pub sneaking_safe: bool,
}

/// What one state of a block does to bodies.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StateTouch {
    pub hurts: Option<Hurts>,
    /// The part of a fall onto it that harms nothing, in hundredths.
    pub cushions: u8,
    /// The harm, `pack:name`, by which it destroys the stacks that touch it.
    pub destroys_items: Option<String>,
}

/// What each state of `block`'s type `def` does to bodies, in state index order; `None` when none of
/// them does anything.
fn type_touch(block: &BlockEntry, def: &BlockTypeDef) -> Option<Vec<StateTouch>> {
    let states: Vec<StateTouch> = (0..def.state_keys().len())
        .map(|index| {
            let mut touch = StateTouch::default();
            for component in of_state(block, def, index) {
                match component {
                    Component::Hurts {
                        harm,
                        amount,
                        every_ms,
                        sneaking_safe,
                    } => {
                        touch.hurts = Some(Hurts {
                            harm: harm.clone(),
                            amount: *amount,
                            every_ms: *every_ms,
                            sneaking_safe: *sneaking_safe,
                        });
                    }
                    Component::Cushions { percent } => touch.cushions = *percent,
                    Component::DestroysItems { harm } => {
                        touch.destroys_items = Some(harm.clone());
                    }
                    _ => {}
                }
            }
            touch
        })
        .collect();
    let any = states.iter().any(|state| *state != StateTouch::default());
    any.then_some(states)
}

/// What the states of each of `blocks`, those of `registry`, do to bodies, by type name; only those that
/// do something.
pub(in crate::blocks) fn touches<'a>(
    blocks: impl Iterator<Item = &'a BlockEntry> + Clone,
    registry: &BlockRegistry,
) -> BTreeMap<String, Vec<StateTouch>> {
    let does = |block: &BlockEntry| {
        super::every_component(block).any(|placed| {
            matches!(
                placed.component,
                Component::Hurts { .. }
                    | Component::Cushions { .. }
                    | Component::DestroysItems { .. }
            )
        })
    };
    if !blocks.clone().any(does) {
        return BTreeMap::new();
    }
    let defs = registry.type_defs();
    let defs: BTreeMap<&str, &BlockTypeDef> =
        defs.iter().map(|def| (def.name.as_str(), def)).collect();
    blocks
        .filter(|block| does(block))
        .filter_map(|block| {
            let def = defs.get(block.name.as_str())?;
            Some((block.name.clone(), type_touch(block, def)?))
        })
        .collect()
}

/// What is wrong with a `hurts` or a `cushions` by itself.
pub(super) fn problems(component: &Component) -> Vec<String> {
    let mut problems = Vec::new();
    match component {
        Component::Hurts {
            harm,
            amount,
            every_ms,
            ..
        } => {
            if !is_valid_name(harm) {
                problems.push(format!("`{harm}` is no name of a harm, `pack:name`"));
            }
            if *amount <= 0 {
                problems.push("an `amount` harms from 0.001 up".to_owned());
            }
            if !HURTS_MS_RANGE.contains(every_ms) {
                let (min, max) = HURTS_MS_RANGE.into_inner();
                problems.push(format!("`every_ms: {every_ms}`, expected {min} to {max}"));
            }
        }
        Component::DestroysItems { harm } if !is_valid_name(harm) => {
            problems.push(format!("`{harm}` is no name of a harm, `pack:name`"));
        }
        Component::Cushions { percent } if !(1..=100).contains(percent) => {
            problems.push(format!("`percent: {percent}`, expected 1 to 100"));
        }
        _ => {}
    }
    problems
}
