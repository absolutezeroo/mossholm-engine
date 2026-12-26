//! The `multi_cell` trait (ADR 0056): a block of several cells, each holding the state of one of
//! its parts. Compiled into the registry
//! ([`BlockTypeDef::multi_cell`](game_voxel::registry::BlockTypeDef)): where each state's part lies, turned
//! with the state, since a placement, a press and a break of the whole are predicted.

use game_voxel::{
    Face,
    registry::{BlockTypeDef, MAX_PART_DISTANCE, MAX_PARTS, MultiCell, PART},
    shape::{CellTurn, axis_face, face_axis},
};

use super::{Component, Family, state_values};
use crate::blocks::BlockEntry;
use crate::blocks::properties::PropertyKind;
use crate::blocks::shapes::turn_of;

/// The property it generates: `part`, from `0` for the cell the block is placed in.
pub(super) fn generated(cells: &[[i8; 3]]) -> (&'static str, PropertyKind, &'static str) {
    // A list no block may have ([`problems`]) still gives a property of two values or more.
    let last = cells.len().clamp(1, MAX_PARTS - 1);
    let last = u8::try_from(last).unwrap_or(1);
    (PART, PropertyKind::Int(0, last), "0")
}

/// The cells of `block` beside its first one, as its file lists them.
pub(super) fn cells_of(block: &BlockEntry) -> Option<&[[i8; 3]]> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::MultiCell { cells, .. } => Some(cells.as_slice()),
            _ => None,
        })
}

/// Whether a part of `block` and the same part of `other` lie in the same place from the first one
/// in every state that keeps the properties of the other: the same cells, turned by the same
/// traits.
pub(super) fn same_cells(block: &BlockEntry, other: &BlockEntry) -> bool {
    let turns = |block: &BlockEntry| -> (Option<Family>, bool) {
        let mut turns = (None, false);
        for placed in &block.components {
            match placed.component {
                Component::Orientable { family } => turns.0 = Some(family),
                Component::Half => turns.1 = true,
                _ => {}
            }
        }
        turns
    };
    cells_of(block) == cells_of(other) && turns(block) == turns(other)
}

/// Where the cells of the blocks of `def`, `block`'s type, lie; `None` for one of one cell.
pub(in crate::blocks) fn type_multi_cell(
    block: &BlockEntry,
    def: &BlockTypeDef,
) -> Option<MultiCell> {
    let (cells, anchors, replaces) =
        block
            .components
            .iter()
            .find_map(|placed| match &placed.component {
                Component::MultiCell {
                    cells,
                    anchors,
                    replaces,
                    ..
                } => Some((cells, anchors, replaces)),
                _ => None,
            })?;
    let of_state = |index: usize| {
        let values = state_values(def, index);
        // Part 0 is where the block is placed; the others are listed from 1.
        part_of(&values)
            .and_then(|part| part.checked_sub(1))
            .and_then(|listed| cells.get(listed))
            .map_or([0; 3], |&cell| turned(turn_of(&values), cell))
    };
    let states = def
        .properties
        .iter()
        .map(|property| property.values.len())
        .product::<usize>();
    Some(MultiCell {
        cells: (0..states).map(of_state).collect(),
        anchors: anchors.clone().unwrap_or_else(|| vec![0]),
        replaces: replaces.unwrap_or(true),
    })
}

/// Which part a state is, from its properties' values.
fn part_of(values: &std::collections::BTreeMap<&str, &str>) -> Option<usize> {
    values.get(PART)?.parse().ok()
}

/// Whether the support `block` needs is asked of the state with these `values`: of every part, or
/// of those its `supported_parts` lists.
pub(in crate::blocks) fn asks_support(
    block: &BlockEntry,
    values: &std::collections::BTreeMap<&str, &str>,
) -> bool {
    let supported = block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::MultiCell {
                supported_parts, ..
            } => supported_parts.as_ref(),
            _ => None,
        });
    supported.is_none_or(|parts| {
        part_of(values).is_some_and(|part| parts.iter().any(|&one| usize::from(one) == part))
    })
}

/// `cell`, from the block's own frame to the world's axes, as `turn` turns the block.
fn turned(turn: CellTurn, cell: [i8; 3]) -> [i8; 3] {
    let mut world = [0; 3];
    for (axis, along) in cell.into_iter().enumerate() {
        let (to, positive) = face_axis(turn.face(axis_face(axis, true)));
        if let Some(slot) = world.get_mut(to) {
            *slot = if positive {
                along
            } else {
                along.saturating_neg()
            };
        }
    }
    world
}

/// What is wrong with a `multi_cell` component of `block`: cells that make no one block, parts it
/// does not have, a support nothing asks for.
pub(super) fn problems(block: &BlockEntry, component: &Component) -> Vec<String> {
    let Component::MultiCell {
        cells,
        anchors,
        supported_parts,
        ..
    } = component
    else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    let others = MAX_PARTS - 1;
    if !(1..=others).contains(&cells.len()) {
        problems.push(format!(
            "`cells` lists {} cells: from 1 to {others}, beside the one the block is placed in",
            cells.len()
        ));
        return problems;
    }
    let text = |[x, y, z]: [i8; 3]| format!("({x}, {y}, {z})");
    for (at, &cell) in cells.iter().enumerate() {
        if cell
            .iter()
            .any(|along| along.unsigned_abs() > MAX_PART_DISTANCE)
        {
            problems.push(format!(
                "`cells`: {} is more than {MAX_PART_DISTANCE} cells away",
                text(cell)
            ));
        }
        if cell == [0; 3] {
            problems.push(
                "`cells`: (0, 0, 0) is the cell the block is placed in, which is not listed"
                    .to_owned(),
            );
        } else if cells.iter().take(at).any(|&before| before == cell) {
            problems.push(format!("`cells`: {} comes twice", text(cell)));
        }
    }
    if problems.is_empty()
        && let Some(cell) = apart(cells)
    {
        problems.push(format!(
            "`cells`: {} touches no other part by a face",
            text(cell)
        ));
    }
    let parts = cells.len() + 1;
    let lists = [
        ("anchors", anchors.as_ref()),
        ("supported_parts", supported_parts.as_ref()),
    ];
    for (field, list) in lists {
        let Some(list) = list else {
            continue;
        };
        if list.is_empty() {
            problems.push(format!("`{field}` is empty: name a part, or leave it out"));
        }
        for (at, part) in list.iter().enumerate() {
            if usize::from(*part) >= parts {
                problems.push(format!(
                    "`{field}`: {part} is no part of a block of {parts} (0 to {})",
                    parts - 1
                ));
            } else if list.iter().take(at).any(|before| before == part) {
                problems.push(format!("`{field}`: {part} comes twice"));
            }
        }
    }
    if block.default.get(PART).is_some_and(|part| part != "0") {
        problems.push(format!(
            "`default` gives `{PART}` another value than 0, the cell the block is placed in"
        ));
    }
    let supported = block
        .components
        .iter()
        .any(|placed| matches!(placed.component, Component::RequiresSupport { .. }));
    if supported_parts.is_some() && !supported {
        problems.push(
            "`supported_parts` on a block nothing holds up: it needs `requires_support`".to_owned(),
        );
    }
    problems
}

/// The first of `cells` that no chain of faces ties to the block's first cell.
fn apart(cells: &[[i8; 3]]) -> Option<[i8; 3]> {
    let mut left: Vec<[i8; 3]> = cells.to_vec();
    let mut next = vec![[0i8; 3]];
    while let Some([x, y, z]) = next.pop() {
        for face in Face::ALL {
            let [dx, dy, dz] = face.offset();
            let across = [i32::from(x) + dx, i32::from(y) + dy, i32::from(z) + dz];
            let found = left.iter().position(|cell| cell.map(i32::from) == across);
            if let Some(found) = found {
                next.push(left.swap_remove(found));
            }
        }
    }
    // In the file's order.
    cells.iter().copied().find(|cell| left.contains(cell))
}
