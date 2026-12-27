//! What a block stands on, joins and connects with, read from its components.

use super::{Component, state_values};
use crate::ContentError;
use crate::blocks::BlockEntry;

/// The blocks it may stand on (`requires_support`'s `on`), sorted and each once.
pub(in crate::blocks) fn type_support_on(block: &BlockEntry) -> Vec<String> {
    let mut on: Vec<String> = block
        .components
        .iter()
        .filter_map(|placed| match &placed.component {
            Component::RequiresSupport { on, .. } => Some(on.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    on.sort();
    on.dedup();
    on
}

/// The block's connection group, from its root components (what it needs to stand is each
/// state's, compiled with its shapes: `shapes::compile`).
pub(in crate::blocks) fn type_connects(block: &BlockEntry) -> Option<String> {
    let mut connects = None;
    for placed in &block.components {
        match &placed.component {
            Component::Connects { group } => connects = Some(group.clone()),
            Component::Orientable { .. }
            | Component::Half
            | Component::Mount
            | Component::HalfCell
            | Component::Replaceable
            | Component::RequiresSupport { .. }
            | Component::Shape { .. }
            | Component::Support { .. }
            | Component::Corners
            | Component::Swing { .. }
            | Component::Interact { .. }
            | Component::Joins { .. }
            | Component::Connected { .. }
            | Component::Tapered { .. }
            | Component::Light { .. }
            | Component::Surface { .. }
            | Component::Climbable { .. }
            | Component::Drag { .. }
            | Component::Carries { .. }
            | Component::Lift { .. }
            | Component::Field { .. }
            | Component::SkyCap { .. }
            | Component::Dampens { .. }
            | Component::Branching { .. }
            | Component::Collapse { .. }
            | Component::Placed
            | Component::Fluid { .. }
            | Component::HoldsFluid
            | Component::Falls { .. }
            | Component::Floodable { .. }
            | Component::Becomes { .. }
            | Component::MultiCell { .. }
            | Component::Pushes { .. }
            | Component::Push { .. }
            | Component::Responds { .. }
            | Component::Timed { .. }
            | Component::Spreads { .. }
            | Component::Signal { .. }
            | Component::Senses { .. }
            | Component::Matches { .. }
            | Component::Network { .. }
            | Component::Hurts { .. }
            | Component::Cushions { .. }
            | Component::DestroysItems { .. }
            | Component::Script { .. }
            | Component::Container { .. }
            | Component::Opens { .. }
            | Component::KeepsData
            | Component::Works { .. }
            | Component::Gathers { .. }
            | Component::Throws { .. }
            | Component::Reservoir { .. }
            | Component::Draws { .. }
            | Component::Drains { .. }
            | Component::Worked { .. } => {}
        }
    }
    connects
}

/// Its `branching` (ADR 0034 amendment of 2026-12-21): each state's
/// radius, read from its `radius` value, and the thinnest radius that collides. `None`
/// without the component, or when [`check`](super::check()) reports its `solid_from`.
pub(in crate::blocks) fn type_branching(
    block: &BlockEntry,
    def: &game_voxel::registry::BlockTypeDef,
) -> Option<game_voxel::registry::Branching> {
    let solid_from = block
        .components
        .iter()
        .find_map(|placed| match placed.component {
            Component::Branching { solid_from } => Some(solid_from),
            _ => None,
        })
        .filter(|solid_from| (1..=game_voxel::shape::MAX_BRANCH_RADIUS + 1).contains(solid_from))?;
    let radii = (0..def.state_keys().len())
        .map(|index| {
            state_values(def, index)
                .get("radius")
                .and_then(|value| value.parse::<u8>().ok())
        })
        .collect::<Option<Vec<u8>>>()?;
    Some(game_voxel::registry::Branching { radii, solid_from })
}

/// The property its `swing` names (ADR 0041), as an index into `properties` (the type's, its
/// traits' included): a property the file declares, an enum of exactly three values, on a
/// block with `orientable(family: horizontal)`; each mistake an error at the component's line.
pub(in crate::blocks) fn type_swing(
    block: &BlockEntry,
    properties: &[game_voxel::registry::PropertyDef],
) -> Result<Option<u8>, Vec<ContentError>> {
    let Some(placed) = block
        .components
        .iter()
        .find(|placed| matches!(placed.component, Component::Swing { .. }))
    else {
        return Ok(None);
    };
    let Component::Swing { property } = &placed.component else {
        return Ok(None);
    };
    let error = |message: String| {
        vec![ContentError::Component {
            file: block.file.clone(),
            line: placed.line,
            col: placed.col,
            at: "swing".to_owned(),
            message,
        }]
    };
    // Its need of `orientable(family: horizontal)` is a combination rule (`rules.rs`).
    if !block.properties.contains_key(property) {
        return Err(error(format!(
            "`swing` names `{property}`, which is no property declared in `properties`"
        )));
    }
    let index = properties
        .iter()
        .position(|def| def.name == *property)
        .and_then(|index| u8::try_from(index).ok());
    match (index, properties.iter().find(|def| def.name == *property)) {
        (Some(index), Some(def)) if def.values.len() == 3 => Ok(Some(index)),
        _ => Err(error(format!(
            "`swing` needs `{property}` to be an enum of three values: closed, then open toward \
             the front, then toward the back"
        ))),
    }
}

/// The groups its sides join (ADR 0041, `joins`), sorted and each once; on a block without
/// `orientable(family: horizontal)` an error at the component's line (its sides are its
/// facing's).
pub(in crate::blocks) fn type_joins(block: &BlockEntry) -> Result<Vec<String>, Vec<ContentError>> {
    let Some(placed) = block
        .components
        .iter()
        .find(|placed| matches!(placed.component, Component::Joins { .. }))
    else {
        return Ok(Vec::new());
    };
    let Component::Joins { groups } = &placed.component else {
        return Ok(Vec::new());
    };
    // Its need of `orientable(family: horizontal)` is a combination rule (`rules.rs`).
    let mut sorted = groups.clone();
    sorted.sort();
    sorted.dedup();
    let problem = if sorted.len() != groups.len() {
        Some("`joins` names a group twice".to_owned())
    } else if sorted.len() > game_voxel::registry::MAX_JOINS || sorted.is_empty() {
        Some(format!(
            "`joins` names one to {} groups",
            game_voxel::registry::MAX_JOINS
        ))
    } else {
        None
    };
    match problem {
        Some(message) => Err(vec![ContentError::Component {
            file: block.file.clone(),
            line: placed.line,
            col: placed.col,
            at: "joins".to_owned(),
            message,
        }]),
        None => Ok(sorted),
    }
}

/// Whether the type's sides join full faces: its `connected` component's choice, `false`
/// without one.
pub(in crate::blocks) fn type_connects_full_faces(block: &BlockEntry) -> bool {
    block.components.iter().any(|placed| {
        matches!(
            placed.component,
            Component::Connected {
                full_faces: true,
                ..
            }
        )
    })
}

/// Whether the type is a tapered stack (`tapered`): its variants read the cells below
/// and above it.
pub(in crate::blocks) fn type_tapered(block: &BlockEntry) -> bool {
    block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::Tapered { .. }))
}
