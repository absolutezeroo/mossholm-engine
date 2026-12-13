//! What a bot does (ADR 0030, step LT-5): a profile and a seeded random source decide its
//! input and its edits, the same way for the same seed, so that two runs load the server the
//! same way.
//!
//! - `idle` stands still: the cost of a connected player that does nothing.
//! - `crowd` walks short legs in random directions: on average it stays near where it
//!   spawned, so crowd bots gather around the spawn point, the worst case for replication
//!   (every player sees every other).
//! - `spread` walks straight in one direction, sprinting and jumping over steps: it keeps
//!   reaching new chunks, the worst case for streaming, generation and saves.
//! - `builder` stands still and breaks the block under its feet every `edit_interval_ticks`,
//!   digging down: edits, `BlockChanged` broadcasts, journal rows and checkpoints.
//!
//! The decision is pure ([`Behaviour::next`]); the system that applies it reads the bot's own
//! player position (corrected by the server through prediction, since the bot never
//! simulates) and sends the input and the edit.

#[cfg(test)]
mod tests;

use bevy::prelude::*;
use game_net::{IntentChannel, LocalInputMarker};
use game_protocol::{ClientIntent, Edit, MoveInput};
use game_sim::{EDIT_COOLDOWN_TICKS, SimPos};
use game_voxel::BlockPos;
use lightyear::prelude::MessageSender;
use serde::{Deserialize, Serialize};

use crate::bot::{BotInput, BotStats};

/// A bot's profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    Idle,
    Crowd,
    Spread,
    Builder,
}

impl Profile {
    pub const ALL: [Self; 4] = [Self::Idle, Self::Crowd, Self::Spread, Self::Builder];
}

/// A small seeded random source (SplitMix64): the same seed gives the same sequence on every
/// machine. Never for anything but bot behaviour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotRng(u64);

impl BotRng {
    /// The source of bot `index` in a run seeded `seed`.
    pub fn for_bot(seed: u64, index: u64) -> Self {
        let mut mixer = Self(seed ^ index.wrapping_mul(0xD1B5_4A32_D192_ED03));
        // One draw so that neighbouring indices start far apart.
        mixer.next_u64();
        mixer
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..n` (`n` at least 1; a tiny bias is irrelevant here).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
}

/// One bot's behaviour: its profile, its random source and where it is in its plan.
#[derive(Resource, Clone, Debug)]
pub struct Behaviour {
    profile: Profile,
    rng: BotRng,
    /// Ticks since the bot started deciding.
    tick: u64,
    /// The current leg's input and the ticks left in it (`crowd`), or the fixed heading
    /// (`spread`).
    leg: MoveInput,
    leg_left: u64,
    edit_interval: u64,
    next_edit: u64,
    seq: u32,
}

impl Behaviour {
    /// A behaviour of `profile` drawing from `rng`; a builder breaks a block every
    /// `edit_interval_ticks`, at least [`EDIT_COOLDOWN_TICKS`] apart.
    pub fn new(profile: Profile, mut rng: BotRng, edit_interval_ticks: u32) -> Self {
        let edit_interval = u64::from(edit_interval_ticks.max(EDIT_COOLDOWN_TICKS));
        let heading = yaw(&mut rng);
        // Builders do not all dig in the same tick.
        let next_edit = rng.below(edit_interval);
        Self {
            profile,
            rng,
            tick: 0,
            leg: MoveInput {
                yaw: heading,
                buttons: 0,
                fly_speed: 0,
                modes: 0,
            },
            leg_left: 0,
            edit_interval,
            next_edit,
            seq: 0,
        }
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// This tick's input and, maybe, an edit with its sequence number. `feet` is the block of
    /// the bot's feet if it knows its player's position.
    pub fn next(&mut self, feet: Option<BlockPos>) -> (MoveInput, Option<(u32, Edit)>) {
        let tick = self.tick;
        self.tick += 1;
        match self.profile {
            Profile::Idle => (MoveInput::default(), None),
            Profile::Crowd => {
                if self.leg_left == 0 {
                    self.leg_left = 15 + self.rng.below(76);
                    // Two legs in three walk, the third stands.
                    let walks = self.rng.below(3) < 2;
                    self.leg = MoveInput {
                        yaw: yaw(&mut self.rng),
                        buttons: if walks { MoveInput::FORWARD } else { 0 },
                        fly_speed: 0,
                        modes: 0,
                    };
                }
                self.leg_left -= 1;
                (self.leg, None)
            }
            Profile::Spread => {
                // A jump every second gets it over a one-block step.
                let jump = if tick.is_multiple_of(30) {
                    MoveInput::JUMP
                } else {
                    0
                };
                let input = MoveInput {
                    buttons: MoveInput::FORWARD | MoveInput::SPRINT | jump,
                    ..self.leg
                };
                (input, None)
            }
            Profile::Builder => {
                let edit = match feet {
                    Some(feet) if tick >= self.next_edit => {
                        self.next_edit = tick + self.edit_interval;
                        self.seq = self.seq.wrapping_add(1);
                        let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
                        Some((self.seq, Edit::Break { block: below }))
                    }
                    _ => None,
                };
                (MoveInput::default(), edit)
            }
        }
    }
}

/// A random heading.
fn yaw(rng: &mut BotRng) -> u16 {
    u16::try_from(rng.below(u64::from(u16::MAX) + 1)).unwrap_or(0)
}

/// Once per frame (outside the fixed loop, so a rollback never draws again): the bot's
/// decision, written into [`BotInput`] (sent at every tick by the input system) and its edit
/// sent on the intent channel.
pub(crate) fn drive(
    mut behaviour: ResMut<'_, Behaviour>,
    mut input: ResMut<'_, BotInput>,
    mut stats: ResMut<'_, BotStats>,
    players: Query<'_, '_, &SimPos, With<LocalInputMarker>>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>>,
) {
    let feet = players.iter().next().map(|pos| pos.0.block());
    if !stats.in_game {
        return;
    }
    let (next_input, edit) = behaviour.next(feet);
    if input.0 != next_input {
        input.0 = next_input;
    }
    if let Some((seq, edit)) = edit {
        for mut sender in &mut senders {
            sender.send::<IntentChannel>(ClientIntent::EditRequest { seq, edit });
            stats.edits_sent += 1;
        }
    }
}
