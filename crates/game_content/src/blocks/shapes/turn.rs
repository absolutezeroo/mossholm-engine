//! The turn and the orientation a state's properties give it.

use std::collections::BTreeMap;

use game_voxel::CellTurn;

use crate::blocks::BlockEntry;
use crate::blocks::components::{Component, MOUNT, Placed};

/// The turn of a state from its reserved properties' values: `half=top` flips it, then
/// `facing`, `rotation` or `axis` orients it (the local frame's front is `north`, its up `y`).
pub(crate) fn turn_of(values: &BTreeMap<&str, &str>) -> CellTurn {
    let flip = if is_flipped(values) {
        CellTurn::FLIP_Y
    } else {
        CellTurn::IDENTITY
    };
    flip.then(orientation_of(values))
}

/// Whether a state is flipped top to bottom (`half=top`, `half_cell=top`).
pub(crate) fn is_flipped(values: &BTreeMap<&str, &str>) -> bool {
    values.get("half") == Some(&"top") || values.get("half_cell") == Some(&"top")
}

/// The rotation part of [`turn_of`]: a vertical half's side (step M1, before anything else),
/// else `facing`, `rotation` (its nearest quarter turn: [`fine_turn_of`] has the rest) or `axis`
/// (step B3-5c: an appearance turns its images by it alone, a flip having no image turn). A block
/// with a `mount` is first laid on its back (`below`) or hung by it (`above`), its bottom pointing
/// north, then turned the way it faces: its bottom points the way of `facing` in both.
pub(crate) fn orientation_of(values: &BTreeMap<&str, &str>) -> CellTurn {
    // A vertical half (step M1, ADR 0036 amendment): its lower half turned so its bottom lies
    // against that side of the cell.
    match values.get("half_cell") {
        Some(&"north") => return CellTurn::FRONT_UP,
        Some(&"south") => return CellTurn::FRONT_DOWN,
        Some(&"west") => return CellTurn::UP_TO_X,
        Some(&"east") => return CellTurn::UP_TO_X.then(CellTurn::about_y(2)),
        _ => {}
    }
    if let Some((quarters, _)) = rotation_of(values) {
        return CellTurn::about_y(quarters);
    }
    let way = match (values.get("facing"), values.get("axis")) {
        (Some(&"west"), _) => CellTurn::about_y(1),
        (Some(&"south"), _) => CellTurn::about_y(2),
        (Some(&"east"), _) => CellTurn::about_y(3),
        (Some(&"up"), _) => CellTurn::FRONT_UP,
        (Some(&"down"), _) => CellTurn::FRONT_DOWN,
        (_, Some(&"x")) => CellTurn::UP_TO_X,
        (_, Some(&"z")) => CellTurn::UP_TO_Z,
        _ => CellTurn::IDENTITY,
    };
    match values.get(MOUNT) {
        Some(&"below") => CellTurn::FRONT_UP.then(way),
        Some(&"above") => CellTurn::FRONT_DOWN.then(CellTurn::about_y(2)).then(way),
        _ => way,
    }
}

/// The turn a state's `rotation` (sixteenths of a turn from north, clockwise seen from above)
/// makes, counted the other way as [`CellTurn::about_y`] is: its nearest quarter turn, and the
/// sixteenths left ([`game_voxel::FINE_TURNS`]). `None` without one.
fn rotation_of(values: &BTreeMap<&str, &str>) -> Option<(u8, i8)> {
    let clockwise = values.get("rotation")?.parse::<i8>().ok()?;
    if !(0..16).contains(&clockwise) {
        return None;
    }
    // Halfway between two quarter turns, the one before it.
    let quarters = (2 - clockwise).div_euclid(4);
    let left = -clockwise - 4 * quarters;
    Some((quarters.rem_euclid(4).unsigned_abs(), left))
}

/// What a state's look turns by past the quarter turn its shapes make, in sixteenths of a turn
/// (an appearance's `with_turns`): 0 for one that faces a side or no way.
pub(crate) fn fine_turn_of(values: &BTreeMap<&str, &str>) -> i8 {
    rotation_of(values).map_or(0, |(_, left)| left)
}

/// The `orientable` of `block` that turns by less than a quarter turn, if it has one.
pub(super) fn turning_finely(block: &BlockEntry) -> Option<&Placed> {
    block.components.iter().find(|placed| {
        matches!(&placed.component, Component::Orientable { family } if family.turns_finely())
    })
}
