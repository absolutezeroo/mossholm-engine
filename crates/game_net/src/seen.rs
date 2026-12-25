//! What the other players see of one besides its movement (ADR 0074): where it looks
//! ([`PlayerGaze`]), what it holds ([`PlayerHand`]) and what it does ([`PlayerAction`]). Set by the server only, from the inputs
//! and the intents it accepted; replicated, not predicted, and read by no rule.
//!
//! An action is a state, never an event: which one, since when, and a count of the blocks gone. A
//! client that missed updates, or sees the player only from now on, has it right at the next one.

use bevy::prelude::*;
use game_protocol::{ItemTypeId, MoveInput};
use game_sim::{TICK_HZ, Tick};

use serde::{Deserialize, Serialize};

/// Where a player looks, in two bytes on the wire: the others only draw a head turned that way.
///
/// Wire format: postcard, field order is part of the protocol; both fields are one raw byte.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerGaze {
    /// `MoveInput::yaw` in 256ths of a turn.
    pub yaw: u8,
    /// `MoveInput::pitch`.
    pub pitch: i8,
}

impl PlayerGaze {
    /// That of `input`, to the nearest.
    pub fn of(input: MoveInput) -> Self {
        let [yaw, _] = input.yaw.wrapping_add(128).to_be_bytes();
        Self {
            yaw,
            pitch: input.pitch,
        }
    }
}

/// What a player does.
///
/// Wire format: postcard, field order is part of the protocol.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerAction {
    pub act: Act,
    /// The blocks it broke so far, wrapping: a change is a break, those that take no time included.
    pub broken: u8,
    /// The blocks it placed or used so far, wrapping: a change is one more.
    pub used: u8,
}

/// What a player holds, for the others to draw.
///
/// Wire format: postcard.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerHand {
    /// An item of the world's, or nothing.
    pub item: Option<ItemTypeId>,
}

/// What a player is busy with. Wire format: variants are added **at the end** only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Act {
    #[default]
    Nothing,
    /// A block that takes time.
    Mining {
        /// The server's tick it was started at: another one is another start.
        since: u32,
        /// Ticks the block takes with what the player holds.
        needed: u16,
    },
}

impl Act {
    /// Ticks past its time a mining still shows: the cooldown between two breaks and a late
    /// message may hold it, no more. A client that never says it stopped is seen to stop then,
    /// by whoever draws it: nothing has to watch it.
    pub const MINING_KEPT_TICKS: u32 = TICK_HZ;

    /// Mining since `now` what takes `needed` ticks; nothing when it takes none.
    pub fn mining(now: Tick, needed: u32) -> Self {
        match u16::try_from(needed).unwrap_or(u16::MAX) {
            0 => Self::Nothing,
            needed => Self::Mining {
                since: now.0,
                needed,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_is_the_inputs_to_the_nearest_step_and_wraps() {
        let yaw = |yaw| {
            PlayerGaze::of(MoveInput {
                yaw,
                pitch: -7,
                ..MoveInput::default()
            })
        };
        for (sent, seen) in [
            (0, 0),
            (127, 0),
            (128, 1),
            (16_384, 64),
            (65_407, 255),
            (u16::MAX, 0),
        ] {
            assert_eq!(
                yaw(sent),
                PlayerGaze {
                    yaw: seen,
                    pitch: -7
                }
            );
        }
    }

    #[test]
    fn a_block_that_takes_no_time_is_not_mined_and_a_time_too_long_is_the_longest() {
        let now = Tick(9);
        assert_eq!(Act::mining(now, 0), Act::Nothing);
        let longest = Act::Mining {
            since: 9,
            needed: u16::MAX,
        };
        assert_eq!(Act::mining(now, u32::MAX), longest);
    }
}
