//! What a bot does (ADR 0030, step LT-5; one file per behaviour since step B3 of
//! `docs/specs/ai-control-and-bots.md`): a profile and a seeded random source decide its input
//! and its edits, the same way for the same seed, so that two runs load the server the same
//! way.
//!
//! **To add a behaviour**: one file with a type that implements [`Decide`], its `mod` line, and
//! one line **at the end** of the `behaviours!` list below. The list makes its [`Profile`], its
//! weight in the [`Mix`] of `bots.ron` and its line in the template. Its default weight is 0:
//! the runs recorded before it must keep their bots.
//!
//! The decision is pure ([`Behaviour::next`]); the system that applies it reads the bot's own
//! player position (corrected by the server through prediction, since the bot never
//! simulates) and sends the input and the edit.

mod builder;
mod crowd;
mod idle;
mod rng;
mod spread;
#[cfg(test)]
mod tests;

use bevy::prelude::*;
use game_net::{IntentChannel, LocalInputMarker};
use game_protocol::{ClientIntent, Edit, MoveInput};
use game_sim::{EDIT_COOLDOWN_TICKS, SimPos};
use game_voxel::BlockPos;
use lightyear::prelude::MessageSender;
use serde::{Deserialize, Serialize};

pub use self::rng::BotRng;
use crate::bot::{BotInput, BotStats};

/// What a bot knows when it decides.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// Ticks since the bot started deciding.
    pub tick: u64,
    /// The block of its feet, once it knows its player's position.
    pub feet: Option<BlockPos>,
}

/// What a bot does this tick: nothing, unless its behaviour says otherwise.
#[derive(Clone, Copy, Debug, Default)]
pub struct Act {
    pub input: MoveInput,
    pub edit: Option<Edit>,
}

/// What every bot draws before its behaviour exists, used or not: the draws that follow, and so
/// the recorded runs, depend on it. A behaviour that needs more draws it in its first
/// [`Decide::decide`]; nothing is ever added here.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub heading: u16,
    /// Ticks between two edits, at least [`EDIT_COOLDOWN_TICKS`].
    pub edit_interval: u64,
    /// The first edit's tick: builders do not all dig in the same one.
    pub first_edit: u64,
}

impl Start {
    fn draw(rng: &mut BotRng, edit_interval_ticks: u32) -> Self {
        let edit_interval = u64::from(edit_interval_ticks.max(EDIT_COOLDOWN_TICKS));
        Self {
            heading: rng.yaw(),
            edit_interval,
            first_edit: rng.below(edit_interval),
        }
    }
}

/// One behaviour. Pure: what it decides depends only on its own state, on what the bot sees
/// and on the bot's random source (no clock, no other source).
pub trait Decide {
    fn new(start: &Start) -> Self;

    fn decide(&mut self, seen: Seen, rng: &mut BotRng, act: &mut Act);
}

/// Makes everything that must know every behaviour from one list. An enum and not a
/// `Box<dyn Decide>`: a behaviour missing somewhere does not compile.
macro_rules! behaviours {
    ($($name:ident: $profile:ident($behaviour:ty), default $weight:literal, $what:literal;)+) => {
        /// A bot's profile.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Profile {
            $(#[doc = $what] $profile,)+
        }

        impl Profile {
            pub const ALL: [Self; [$(stringify!($name)),+].len()] = [$(Self::$profile),+];

            /// Its name in `bots.ron`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$profile => stringify!($name),)+
                }
            }

            /// What it does, in a few words.
            pub fn what(self) -> &'static str {
                match self {
                    $(Self::$profile => $what,)+
                }
            }
        }

        /// How many bots of a run play each profile: relative weights, drawn per bot from the
        /// run's seed (so the same seed gives every bot the same profile). A profile the file
        /// does not name is not played: files written before a behaviour existed keep their
        /// bots.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct Mix {
            $(#[serde(default)] pub $name: u32,)+
        }

        impl Default for Mix {
            fn default() -> Self {
                Self { $($name: $weight,)+ }
            }
        }

        impl Mix {
            /// Each profile's weight, in the order the draw goes through them.
            pub(crate) fn weights(self) -> [(Profile, u32); Profile::ALL.len()] {
                [$((Profile::$profile, self.$name)),+]
            }
        }

        /// The state of the behaviour a bot plays.
        #[derive(Clone, Debug)]
        enum Plan {
            $($profile($behaviour),)+
        }

        impl Plan {
            fn new(profile: Profile, start: &Start) -> Self {
                match profile {
                    $(Profile::$profile => Self::$profile(Decide::new(start)),)+
                }
            }

            fn decide(&mut self, seen: Seen, rng: &mut BotRng, act: &mut Act) {
                match self {
                    $(Self::$profile(behaviour) => behaviour.decide(seen, rng, act),)+
                }
            }

            fn profile(&self) -> Profile {
                match self {
                    $(Self::$profile(_) => Profile::$profile,)+
                }
            }
        }
    };
}

// Append only: the draw from the mix goes through the list in this order.
behaviours! {
    idle: Idle(idle::Idle), default 10, "stands still";
    crowd: Crowd(crowd::Crowd), default 50, "walks around the spawn";
    spread: Spread(spread::Spread), default 30, "walks away in one direction";
    builder: Builder(builder::Builder), default 10, "digs under its feet";
}

impl Mix {
    pub(crate) fn total(self) -> u64 {
        self.weights().iter().map(|&(_, w)| u64::from(w)).sum()
    }

    /// The profile of the bot drawing from `rng` (a valid mix: some weight above zero).
    pub fn pick(self, rng: &mut BotRng) -> Profile {
        let mut left = rng.below(self.total());
        for (profile, weight) in self.weights() {
            let weight = u64::from(weight);
            if left < weight {
                return profile;
            }
            left -= weight;
        }
        Profile::Idle
    }
}

/// One bot's behaviour: its plan, its random source, and the numbering of what it sends.
#[derive(Resource, Clone, Debug)]
pub struct Behaviour {
    plan: Plan,
    rng: BotRng,
    /// Ticks since the bot started deciding.
    tick: u64,
    seq: u32,
}

impl Behaviour {
    /// A behaviour of `profile` drawing from `rng`; a builder breaks a block every
    /// `edit_interval_ticks`, at least [`EDIT_COOLDOWN_TICKS`] apart.
    pub fn new(profile: Profile, mut rng: BotRng, edit_interval_ticks: u32) -> Self {
        let start = Start::draw(&mut rng, edit_interval_ticks);
        Self {
            plan: Plan::new(profile, &start),
            rng,
            tick: 0,
            seq: 0,
        }
    }

    pub fn profile(&self) -> Profile {
        self.plan.profile()
    }

    /// This tick's input and, maybe, an edit with its sequence number. `feet` is the block of
    /// the bot's feet if it knows its player's position.
    pub fn next(&mut self, feet: Option<BlockPos>) -> (MoveInput, Option<(u32, Edit)>) {
        let seen = Seen {
            tick: self.tick,
            feet,
        };
        self.tick += 1;
        let mut act = Act::default();
        self.plan.decide(seen, &mut self.rng, &mut act);
        let edit = act.edit.map(|edit| {
            self.seq = self.seq.wrapping_add(1);
            (self.seq, edit)
        });
        (act.input, edit)
    }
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
