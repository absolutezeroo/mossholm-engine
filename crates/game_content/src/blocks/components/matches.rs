//! `matches`: the core of a structure built block by block, which shows in a property of its own whether the
//! structure is there; what that does is for the rest of the block to say. The server's alone: it looks, and
//! clients see the block change. The structure it names is looked for once the packs' `world/structures/` are read
//! ([`crate::structures::load_structures`]).

use std::collections::BTreeMap;

use game_voxel::registry::is_valid_name;

use super::{Component, senses::writes};
use crate::blocks::BlockEntry;
use crate::blocks::properties::PropertyKind;

/// A type's `matches`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MatchRule {
    /// The structure it is the core of, `pack:name`.
    pub structure: String,
    /// Its `bool` that says whether the structure is there.
    pub property: String,
}

/// Every `matches` of a set of packs, by the name of its block.
pub type Matches = BTreeMap<String, MatchRule>;

pub(in crate::blocks) fn matches_of<'a>(blocks: impl Iterator<Item = &'a BlockEntry>) -> Matches {
    let rules = blocks.filter_map(|block| {
        let mut own = block.components.iter().map(|placed| &placed.component);
        let rule = own.find_map(|component| match component {
            Component::Matches {
                structure,
                property,
            } => Some(MatchRule {
                structure: structure.clone(),
                property: property.clone(),
            }),
            _ => None,
        })?;
        Some((block.name.clone(), rule))
    });
    rules.collect()
}

/// What is wrong with a `matches` of `block`, but for the structure it names.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Component::Matches {
        structure,
        property,
    } = component
    else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    if !is_valid_name(structure) {
        problems.push(format!(
            "`{structure}` is no name of a structure, `pack:name`"
        ));
    }
    if block.properties.get(property) != Some(&PropertyKind::Bool) {
        problems.push(format!(
            "`property` names `{property}`, which is not a `bool` declared in `properties`"
        ));
    }
    let others = block.components.iter().map(|placed| &placed.component);
    for other in others.filter(|other| !matches!(other, Component::Matches { .. })) {
        if writes(other, property) {
            problems.push(format!(
                "`{property}` says whether the structure is there: `{}` never writes it",
                other.name()
            ));
        }
    }
    problems
}
