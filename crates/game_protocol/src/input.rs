//! Per-tick player inputs (client -> server, unreliable and redundant channel).

use serde::{Deserialize, Serialize};

/// Movement intent for one simulation tick (ADR 0008).
///
/// Every value is valid: any `yaw` and any bit pattern of `buttons` decodes to a legal input,
/// so the *value* needs no validation beyond decoding. The server must still apply at most one
/// input per server tick (deduplicated by tick number, future or stale ticks rejected) and rate
/// limit the sender, otherwise extra inputs per tick become a speed hack. There are no
/// floats on the wire, hence no NaN or infinity, and the client predicts with exactly the bytes
/// the server simulates. Encoded size: at most 7 bytes with postcard (varint `u16` + `u8` +
/// `i8` + `u8` + `i8`, the last four one raw byte each).
///
/// Wire format: field order is part of the protocol. Adding a field (e.g. analog
/// `move_x: i8, move_z: i8`) goes at the end and bumps `PROTOCOL_VERSION`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct MoveInput {
    /// Camera heading sampled for this tick (not the pitch). The full `u16` range maps to one
    /// turn, `[0, 2π)`: one unit is `2π / 65536` rad. `0` faces −Z and the angle grows
    /// counter-clockwise seen from above (right-handed rotation around +Y, the same sense as
    /// Bevy's `Quat::from_rotation_y`). The simulation turns it into a direction with an integer
    /// sine table, never with `f32::sin` (ADR 0007).
    pub yaw: u16,
    /// Held buttons, one bit each: see the associated constants ([`MoveInput::FORWARD`]...).
    /// All eight bits are used since protocol v5 (bit 7 = [`MoveInput::FLY`]): a new button
    /// needs a new field (protocol bump).
    pub buttons: u8,
    /// Requested fly speed **level** (protocol v6, ADR 0026 amendment of 2026-12-09), relative
    /// to the base fly speed: `0` is the base speed (the `Default`, so an input that never
    /// sets it flies as before), each step up or down multiplies or divides it by about √2.
    /// Only a wish, like [`MoveInput::FLY`]: the simulation reads it only while flying, and
    /// flies at `min(requested, server-granted maximum)` (`game_sim::MoveAbilities`), within
    /// its own table of levels. Every `i8` is valid: out-of-table values are clamped there.
    pub fly_speed: i8,
    /// Held **modes** (protocol v13, ADR 0031 "Noclip and spectator"), one bit each: see
    /// [`MoveInput::NOCLIP`]. Like [`MoveInput::FLY`], wishes the simulation honours only with
    /// the server-granted ability, and otherwise clears before reading anything. Bits outside
    /// [`MoveInput::ALL_MODES`] are ignored: six spare bits, a
    /// meaning given to one later is a protocol bump.
    pub modes: u8,
    /// How far up the camera looks (protocol v23, ADR 0074): `127` is straight up, `-127`
    /// straight down, and `-128` counts as `-127`. The simulation never reads it: it moves
    /// nothing, and is there for the other players to see.
    pub pitch: i8,
}

impl MoveInput {
    /// Move forward (towards `yaw`).
    pub const FORWARD: u8 = 1 << 0;
    /// Move backward.
    pub const BACK: u8 = 1 << 1;
    /// Strafe left.
    pub const LEFT: u8 = 1 << 2;
    /// Strafe right.
    pub const RIGHT: u8 = 1 << 3;
    /// Jump, sent as **held** (not as a press event). The simulation detects the rising edge by
    /// comparing with the previous tick's buttons stored in its state, so a lost or duplicated
    /// input cannot create a phantom jump.
    pub const JUMP: u8 = 1 << 4;
    /// Sprint (its legality, e.g. stamina, is decided by the simulation).
    pub const SPRINT: u8 = 1 << 5;
    /// Sneak / crouch. While flying: move down instead (ADR 0026).
    pub const SNEAK: u8 = 1 << 6;
    /// Wants to fly (protocol v5, ADR 0026): a **held mode**, not a key. The client keeps a
    /// local toggle and sends this bit at every tick while it is on. The simulation flies only
    /// if the player's server-granted capability (`game_sim::MoveAbilities`) allows it, and
    /// otherwise clears the bit before reading anything, so setting it without the capability
    /// changes nothing. While flying, JUMP moves up and SNEAK moves down.
    pub const FLY: u8 = 1 << 7;
    /// Union of every defined button bit.
    pub const ALL_BUTTONS: u8 = 0b1111_1111;
    /// Wants noclip (protocol v13, ADR 0031), in [`MoveInput::modes`]: a held mode like
    /// [`MoveInput::FLY`]. The simulation honours it only while flying and with the
    /// server-granted ability (`game_sim::MoveAbilities::noclip`): solid blocks then stop
    /// nothing, the world's border and unloaded chunks still do.
    pub const NOCLIP: u8 = 1 << 0;
    /// Holds on to the solid block it faces, or to the one just over it (protocol v78, ADR 0097), in
    /// [`MoveInput::modes`]: honoured only for a body whose file lets it, which is no player's unless a
    /// pack gives them such a body.
    pub const CLING: u8 = 1 << 1;
    /// Union of every defined mode bit.
    pub const ALL_MODES: u8 = Self::NOCLIP | Self::CLING;

    /// Returns `true` if every bit of `button` is held (`button` is one of the constants above,
    /// or several of them OR-ed together).
    pub const fn pressed(self, button: u8) -> bool {
        self.buttons & button == button
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_bits_are_distinct_and_cover_the_byte() {
        let all = [
            MoveInput::FORWARD,
            MoveInput::BACK,
            MoveInput::LEFT,
            MoveInput::RIGHT,
            MoveInput::JUMP,
            MoveInput::SPRINT,
            MoveInput::SNEAK,
            MoveInput::FLY,
        ];
        let union = all.iter().fold(0u8, |acc, b| {
            assert_eq!(b.count_ones(), 1);
            assert_eq!(acc & b, 0, "overlapping bit {b:#010b}");
            acc | b
        });
        assert_eq!(union, MoveInput::ALL_BUTTONS);
    }

    #[test]
    fn pressed_checks_all_requested_bits() {
        let input = MoveInput {
            yaw: 0,
            buttons: MoveInput::FORWARD | MoveInput::JUMP,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        };
        assert!(input.pressed(MoveInput::FORWARD));
        assert!(input.pressed(MoveInput::FORWARD | MoveInput::JUMP));
        assert!(!input.pressed(MoveInput::BACK));
        assert!(!input.pressed(MoveInput::FORWARD | MoveInput::SPRINT));
    }
}
