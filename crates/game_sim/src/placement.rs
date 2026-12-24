//! The state a placed block takes (ADR 0033 decision 5, step B1-6c): a placement names the
//! block's **default** state and how the player aimed; [`placement_state`] chooses the state.
//! The client runs it to predict, the server to decide: the same pure function on the same
//! integers gives the same state on both (no float, ADR 0007).
//!
//! The traits are known by the properties they generate (reserved names, ADR 0033):
//!
//! | Property | Values | Placed as |
//! |---|---|---|
//! | `facing` | `north`, `east`, `south`, `west` | facing the player: the opposite of the look's quarter |
//! | `facing` | the six faces | the same, or `up`/`down` when the look is steeper than 45° (looking down gives `up`) |
//! | `rotation` | sixteenths of a turn from north, clockwise seen from above: 16 values, or every second one | facing the player, the nearest one; sneaking, or on a block that needs the one beside it as its support, the nearest of the four sides |
//! | `mount` | `behind`, `below`, `above` | `below` on a top face, `above` on a bottom face, else `behind`; on the first two, `facing` is the way the player looks |
//! | `axis` | `x`, `y`, `z` | the axis of the face clicked |
//! | `half` | `bottom`, `top` | `bottom` on a top face, `top` on a bottom face, else the hit point's half |
//! | `half_cell` | `bottom`, `top`, `double`, `north`, `south`, `east`, `west` | as `half`, never `double`; sneaking on a side (`PlaceAim::sneak`, step M1), the vertical half against the clicked block |
//!
//! Every other property keeps its default value: only its owner system writes it. A property
//! or value a registry lacks (a hostile or modified one) leaves the default: the output is
//! always a state of the requested block.
//!
//! Attached blocks (step B3-5b, ADR 0034): when the state the table gives needs a support
//! (`requires_support`) on another face than `face.opposite()` (from the cell written: the
//! clicked block when placing beside it, the cell behind a replaced block when placing into
//! it), the state changes one orientation property (`facing`, then `rotation`, `axis`, `half`)
//! to a value whose need faces that way: for `facing`, the look's horizontal value first (so a
//! block needing the floor, looked at steeply, still faces the player), then the values in
//! order; for `rotation`, the four sides in order; for the others, the values in order. It
//! reads only the registry, never the world:
//! a state the table gave that would have stood on another neighbour is still turned toward
//! the clicked block (the player chose it). So a wall mount
//! (`requires_support(side: behind)` with a `facing`) placed on a wall's side stands with its
//! back against it whatever the look, and a six-way one also on a floor or a ceiling. Nothing
//! is named after a block: the rule reads the states' needs, which the client has from the
//! snapshot as the server does. When no orientation faces the clicked block, the table's state
//! stays (the support rule then judges it where it points).

use game_protocol::PlaceAim;
use game_voxel::{BlockId, BlockRegistry, BlockType, Face};

/// A look steeper than this (strictly, 45°) faces a six-way block up or down.
pub const STEEP_PITCH: i16 = 8192;

/// The heading quarter the yaw lies in: 0 north (−Z), 1 west (−X), 2 south (+Z), 3 east (+X);
/// each quarter is centred on its direction, a boundary (45° off) belonging to the next one
/// counter-clockwise.
#[must_use]
pub const fn look_quarter(yaw: u16) -> u8 {
    // The top two bits of the yaw turned 45° clockwise: 0..=3.
    (yaw.wrapping_add(8192) >> 14) as u8
}

/// `rotation`'s values, in sixteenths of a turn from north, clockwise seen from above.
const SIXTEENTHS: [&str; 16] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
];

/// Whether `value` of `rotation` faces a side.
fn faces_a_side(value: &str) -> bool {
    SIXTEENTHS.iter().step_by(4).any(|side| *side == value)
}

/// The state of `block` (its default state, as a placement names it) that a placement against
/// `face` (of the clicked block: its normal points to the new cell) aimed as `aim` places;
/// `block` itself when it has no type or no trait property.
#[must_use]
pub fn placement_state(
    registry: &BlockRegistry,
    block: BlockId,
    face: Face,
    aim: &PlaceAim,
) -> BlockId {
    let Some(block_type) = registry.block_type(block) else {
        return block;
    };
    let mut state = block;
    // Laid on what is under it or hung from what is over it, it lies the way the player looks.
    let lies = face.offset()[1] != 0 && registry.property_id(block_type, "mount").is_some();
    for property in registry.properties(block_type) {
        let Some(id) = registry.property_id(block_type, &property.name) else {
            continue;
        };
        let wanted = match property.name.as_str() {
            "facing" if lies => ahead(aim),
            "mount" => mount(face),
            "facing" => facing(aim, property.values.iter().any(|value| value == "up")),
            "rotation" => {
                let leans = registry
                    .required_support(block)
                    .is_some_and(|need| need.face.offset()[1] == 0);
                let ways = if aim.sneak || leans {
                    4
                } else {
                    property.values.len()
                };
                match rotation(aim.yaw, ways) {
                    Some(wanted) => wanted,
                    None => continue,
                }
            }
            "axis" => axis(face),
            // `half_cell` (step B3-2b) is placed as a half; `double` only by completing a cell
            // (`resolve_place`).
            "half" => half(face, aim),
            // Step M1 (ADR 0036 amendment): sneaking on a side, a vertical half against the
            // clicked block; otherwise a half as for `half`.
            "half_cell" if aim.sneak && face.offset()[1] == 0 => side_name(face.opposite()),
            "half_cell" => half(face, aim),
            // The `placed` trait (ADR 0045's open point, the owner's choice of 2026-12-21): a
            // block a player places is marked, what world generation writes is not.
            "placed" => "true",
            _ => continue,
        };
        let Some(value) = property
            .values
            .iter()
            .position(|value| value == wanted)
            .and_then(|index| u16::try_from(index).ok())
        else {
            continue;
        };
        if let Some(next) = registry.with_property(state, id, value) {
            state = next;
        }
    }
    attach(registry, block_type, state, face, aim)
}

/// The orientation properties [`attach`] may turn, in the order it tries them.
const ORIENTATIONS: [&str; 4] = ["facing", "rotation", "axis", "half"];

/// `state`, or the state of the same block differing in one orientation property whose need
/// faces `face`'s opposite (step B3-5b; module doc).
fn attach(
    registry: &BlockRegistry,
    block_type: BlockType,
    state: BlockId,
    face: Face,
    aim: &PlaceAim,
) -> BlockId {
    let toward = face.opposite();
    match registry.required_support(state) {
        Some(need) if need.face != toward => {}
        _ => return state,
    }
    for name in ORIENTATIONS {
        let Some(property) = registry.property_id(block_type, name) else {
            continue;
        };
        let values: &[String] = registry
            .properties(block_type)
            .iter()
            .find(|candidate| candidate.name == name)
            .map_or(&[], |candidate| candidate.values.as_slice());
        // The look's horizontal facing first, then every value in order.
        let preferred = (name == "facing")
            .then(|| {
                let wanted = facing(aim, false);
                values.iter().position(|value| value == wanted)
            })
            .flatten();
        // What leans on a block stands straight against it.
        let straight = |&value: &usize| {
            name != "rotation" || values.get(value).is_some_and(|value| faces_a_side(value))
        };
        let order = preferred
            .into_iter()
            .chain((0..values.len()).filter(straight));
        for value in order.filter_map(|value| u16::try_from(value).ok()) {
            if let Some(next) = registry.with_property(state, property, value)
                && registry
                    .required_support(next)
                    .is_some_and(|need| need.face == toward)
            {
                return next;
            }
        }
    }
    state
}

/// The front of a `facing` block: toward the player.
fn facing(aim: &PlaceAim, six_way: bool) -> &'static str {
    if six_way {
        if aim.pitch < -STEEP_PITCH {
            return "up";
        }
        if aim.pitch > STEEP_PITCH {
            return "down";
        }
    }
    // The opposite of the direction the player looks toward.
    match look_quarter(aim.yaw) {
        0 => "south",
        1 => "east",
        2 => "north",
        _ => "west",
    }
}

/// The side the player looks toward.
fn ahead(aim: &PlaceAim) -> &'static str {
    match look_quarter(aim.yaw) {
        0 => "north",
        1 => "west",
        2 => "south",
        _ => "east",
    }
}

/// The `mount` of a block placed against `face`: where the block clicked is.
fn mount(face: Face) -> &'static str {
    match face {
        Face::PosY => "below",
        Face::NegY => "above",
        _ => "behind",
    }
}

/// The `rotation` of a block of `ways` ways to face (4, 8 or 16; `None` for another count)
/// that is nearest to facing the player: the opposite of the look's, clockwise where the yaw is
/// counter-clockwise. Halfway between two looks counts as the next one counter-clockwise, as in
/// [`look_quarter`].
fn rotation(yaw: u16, ways: usize) -> Option<&'static str> {
    let ways = u32::try_from(ways)
        .ok()
        .filter(|ways| [4, 8, 16].contains(ways))?;
    let each = (1 << 16) / ways;
    let look = (u32::from(yaw) + each / 2) / each % ways;
    let front = (ways / 2 + ways - look) % ways;
    SIXTEENTHS
        .get(usize::try_from(front * (16 / ways)).ok()?)
        .copied()
}

fn axis(face: Face) -> &'static str {
    match face {
        Face::NegX | Face::PosX => "x",
        Face::NegY | Face::PosY => "y",
        Face::NegZ | Face::PosZ => "z",
    }
}

/// The `half_cell` value of the vertical half against `side` of the cell.
fn side_name(side: Face) -> &'static str {
    match side {
        Face::NegX => "west",
        Face::PosX => "east",
        Face::NegZ => "north",
        Face::PosZ => "south",
        Face::NegY => "bottom",
        Face::PosY => "top",
    }
}

fn half(face: Face, aim: &PlaceAim) -> &'static str {
    match face {
        Face::PosY => "bottom",
        Face::NegY => "top",
        _ if aim.hit[1] >= 128 => "top",
        _ => "bottom",
    }
}

#[cfg(test)]
mod tests;
