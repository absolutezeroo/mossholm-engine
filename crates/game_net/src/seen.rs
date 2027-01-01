//! What the other players see of one besides its movement (ADR 0074): where it looks
//! ([`PlayerGaze`]), what it holds ([`PlayerHand`]) and wears ([`PlayerWorn`], ADR 0100), what it does ([`PlayerAction`]), the emote it
//! plays ([`PlayerEmote`]) and the harm that struck it ([`PlayerHurt`], ADR 0086). Set by the server only, from the inputs and the intents it accepted;
//! replicated, not predicted, and read by no rule.
//!
//! An action is a state, never an event: which one, since when, and a count of the blocks gone; so
//! is an emote. A
//! client that missed updates, or sees the player only from now on, has it right at the next one.

use bevy::prelude::*;
use game_protocol::{BoundedList, ContentName, EmoteName, ItemTypeId, MAX_WORN, MoveInput};
use game_sim::{MoveState, TICK_HZ, Tick};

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
    /// The items it consumed so far, wrapping (ADR 0086): a change is one more.
    pub consumed: u8,
    /// The blows it began so far, wrapping (ADR 0101), whether they meet someone or not: a change is one more.
    pub struck: u8,
}

/// What a player holds, for the others to draw.
///
/// Wire format: postcard.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerHand {
    /// An item of the world's, or nothing.
    pub item: Option<ItemTypeId>,
    /// What it is improved by is its own: the others only see that it is improved (ADR 0107).
    pub improved: bool,
}

/// What a player wears, for itself and the others to draw.
///
/// Wire format: postcard.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerWorn {
    /// Items of the world's, in the order of the slots they are worn in: of two that would take one place on the
    /// body, the first is seen.
    pub items: BoundedList<ItemTypeId, MAX_WORN>,
    /// Which of them are improved, a bit for each in the same order, the first the lowest (ADR 0107).
    pub improved: u32,
}

// A bit for each.
const _: () = assert!(MAX_WORN <= u32::BITS as usize);

impl PlayerWorn {
    /// `worn`, each item with whether it is improved: the first ones, as many as are told.
    pub fn of(worn: impl IntoIterator<Item = (ItemTypeId, bool)>) -> Self {
        let (mut items, mut improved) = (Vec::new(), 0);
        for (at, (item, is)) in (0..).zip(worn.into_iter().take(MAX_WORN)) {
            items.push(item);
            improved |= u32::from(is).checked_shl(at).unwrap_or(0);
        }
        Self {
            items: BoundedList::new(items).unwrap_or_default(),
            improved,
        }
    }

    /// Each item worn, with whether it is improved.
    pub fn each(&self) -> impl Iterator<Item = (ItemTypeId, bool)> {
        let is = |at| self.improved.checked_shr(at).unwrap_or(0) & 1 == 1;
        (0..)
            .zip(self.items.as_slice())
            .map(move |(at, &item)| (item, is(at)))
    }
}

/// The emote a player plays, for itself and the others to draw.
///
/// Wire format: postcard, field order is part of the protocol.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerEmote {
    pub played: Option<EmotePlayed>,
}

/// The last harm that struck a player, for itself and the others to see and hear: what it took is its
/// own player's alone.
///
/// Wire format: postcard, field order is part of the protocol.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PlayerHurt {
    /// The kind of harm, `pack:name`; nothing before the first.
    pub by: Option<ContentName>,
    /// How many struck it so far, wrapping: a change is one more. Those of one tick count as one.
    pub times: u8,
}

/// Wire format: postcard, field order is part of the protocol.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct EmotePlayed {
    pub emote: EmoteName,
    /// The server's tick it started at: another one is another start.
    pub since: u32,
    /// Ends when its player moves ([`Self::ends_in`]): its own client shows that at once.
    pub still: bool,
}

impl EmotePlayed {
    /// Whether the movement `state` ends it.
    pub fn ends_in(&self, state: &MoveState) -> bool {
        self.still && asks_to_move(state)
    }
}

/// Whether its player asked a body in `state` to go somewhere, or to crouch, or it is off the ground.
/// What carries a body that stands still does not make it move.
pub fn asks_to_move(state: &MoveState) -> bool {
    const ASKED: u8 = MoveInput::FORWARD
        | MoveInput::BACK
        | MoveInput::LEFT
        | MoveInput::RIGHT
        | MoveInput::JUMP
        | MoveInput::SNEAK;
    !state.on_ground || state.prev_buttons & ASKED != 0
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
    /// What it holds, an item that takes time to consume (ADR 0086).
    Consuming {
        /// The server's tick it was started at: another one is another start.
        since: u32,
        /// Ticks it takes.
        needed: u16,
    },
    /// What it holds, an item that is drawn (ADR 0106), for as long as it likes.
    Drawing {
        /// The server's tick it was started at: another one is another start.
        since: u32,
        /// Ticks until it has all its power.
        needed: u16,
    },
}

impl Act {
    /// Ticks past its time a mining, or a consuming, still shows: the cooldown between two breaks and a late
    /// message may hold it, no more. A client that never says it stopped is seen to stop then,
    /// by whoever draws it: nothing has to watch it.
    pub const MINING_KEPT_TICKS: u32 = TICK_HZ;

    /// Whether it still shows at `tick` ([`Self::MINING_KEPT_TICKS`]).
    pub fn shows_at(self, tick: Tick) -> bool {
        match self {
            Self::Nothing => false,
            Self::Drawing { .. } => true,
            Self::Mining { since, needed } | Self::Consuming { since, needed } => {
                let most = u32::from(needed).saturating_add(Self::MINING_KEPT_TICKS);
                tick.0.saturating_sub(since) <= most
            }
        }
    }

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

    /// Drawing since `now` what takes `needed` ticks to its full power.
    pub fn drawing(now: Tick, needed: u32) -> Self {
        Self::Drawing {
            since: now.0,
            needed: u16::try_from(needed).unwrap_or(u16::MAX),
        }
    }

    /// Consuming since `now` what takes `needed` ticks.
    pub fn consuming(now: Tick, needed: u32) -> Self {
        Self::Consuming {
            since: now.0,
            needed: u16::try_from(needed).unwrap_or(u16::MAX),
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
    fn a_mining_shows_a_while_past_its_time() {
        let mining = Act::mining(Tick(100), 20);
        for (tick, shows) in [(90, true), (100, true), (150, true), (151, false)] {
            assert_eq!(mining.shows_at(Tick(tick)), shows, "{tick}");
        }
        let consuming = Act::consuming(Tick(100), 20);
        for (tick, shows) in [(100, true), (150, true), (151, false)] {
            assert_eq!(consuming.shows_at(Tick(tick)), shows, "{tick}");
        }
        assert!(!Act::Nothing.shows_at(Tick(0)));
        let last = Act::mining(Tick(u32::MAX), u32::MAX);
        assert!(last.shows_at(Tick(u32::MAX)));
    }

    #[test]
    fn a_body_moves_when_asked_to_or_off_the_ground() {
        let state = |on_ground, prev_buttons| MoveState {
            on_ground,
            prev_buttons,
            ..MoveState::default()
        };
        // Sprinting or ready to fly, it goes nowhere yet.
        let nowhere = MoveInput::SPRINT | MoveInput::FLY;
        assert!(!asks_to_move(&state(true, nowhere)));
        assert!(asks_to_move(&state(false, nowhere)));
        for button in 0..8 {
            let button = 1 << button;
            assert_eq!(asks_to_move(&state(true, button)), nowhere & button == 0);
        }
        let played = |still| EmotePlayed {
            emote: EmoteName::new("a:b").unwrap(),
            since: 0,
            still,
        };
        let walks = state(true, MoveInput::FORWARD);
        assert!(played(true).ends_in(&walks));
        assert!(!played(false).ends_in(&walks));
        assert!(!played(true).ends_in(&state(true, 0)));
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
