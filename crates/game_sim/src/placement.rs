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
//! | `axis` | `x`, `y`, `z` | the axis of the face clicked |
//! | `half` | `bottom`, `top` | `bottom` on a top face, `top` on a bottom face, else the hit point's half |
//!
//! Every other property keeps its default value: only its owner system writes it. A property
//! or value a registry lacks (a hostile or modified one) leaves the default: the output is
//! always a state of the requested block.

use game_voxel::{BlockId, BlockRegistry, Face};

/// How a placement was aimed, in integers (the wire's units, B1-7).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PlaceAim {
    /// The face of the clicked block the new block is placed against: its outward normal
    /// points from the clicked block to the new cell.
    pub face: Face,
    /// Where the ray hit, inside the clicked block's cell, in 1/256 of a block per axis (x, y,
    /// z; 0 is the cell's low side, 255 its high side).
    pub hit: [u8; 3],
    /// The look's heading, `MoveInput::yaw`'s units: `0` faces −Z (north), a quarter turn
    /// (16,384) faces −X (west), the angle grows counter-clockwise seen from above.
    pub yaw: u16,
    /// The look's pitch: `0` level, positive up, 16,384 straight up (a quarter turn per
    /// 16,384, like the yaw); values past ±16,384 are read as straight up or down.
    pub pitch: i16,
}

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

/// The state of `block` (its default state, as a placement names it) that `aim` places; `block`
/// itself when it has no type or no trait property.
#[must_use]
pub fn placement_state(registry: &BlockRegistry, block: BlockId, aim: &PlaceAim) -> BlockId {
    let Some(block_type) = registry.block_type(block) else {
        return block;
    };
    let mut state = block;
    for property in registry.properties(block_type) {
        let Some(id) = registry.property_id(block_type, &property.name) else {
            continue;
        };
        let wanted = match property.name.as_str() {
            "facing" => facing(aim, property.values.iter().any(|value| value == "up")),
            "axis" => axis(aim.face),
            "half" => half(aim),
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

fn axis(face: Face) -> &'static str {
    match face {
        Face::NegX | Face::PosX => "x",
        Face::NegY | Face::PosY => "y",
        Face::NegZ | Face::PosZ => "z",
    }
}

fn half(aim: &PlaceAim) -> &'static str {
    match aim.face {
        Face::PosY => "bottom",
        Face::NegY => "top",
        _ if aim.hit[1] >= 128 => "top",
        _ => "bottom",
    }
}

#[cfg(test)]
mod tests;
