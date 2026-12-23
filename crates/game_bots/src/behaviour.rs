//! What a bot does (ADR 0030, step LT-5; one file per behaviour since step B3 of
//! `docs/specs/ai-control-and-bots.md`): a profile and a seeded random source decide its input
//! and its edits, the same way for the same seed, so that two runs load the server the same
//! way.
//!
//! **To add a behaviour**: one file with a type that implements [`Decide`], its `mod` line, and
//! one line **at the end** of the `behaviours!` list below. The list makes its [`Profile`], its
//! weight in the [`Mix`] of `bots.ron`, its section of parameters ([`Params`]) and its lines in
//! the template. Its default weight is 0: the runs recorded before it must keep their bots.
//!
//! **What a behaviour does goes through [`Act`]** (step B4): a movement input, and any action of
//! the protocol. `Act` numbers the edits and commands, holds back what would exceed the
//! server's pace, and counts what is sent and answered, per behaviour and per action
//! ([`IntentTable`], in the run's rows). The answers come back in [`Seen::answers`].
//!
//! The decision is pure ([`Behaviour::decide`]); the system that applies it reads the bot's own
//! player position (corrected by the server through prediction, since the bot never
//! simulates) and sends the input and the actions.

mod act;
mod builder;
mod crowd;
mod idle;
mod intents;
mod params;
mod rng;
mod spread;
#[cfg(test)]
mod tests;

use bevy::prelude::*;
use game_content::config::{ConfigErrors, ConfigOrigin, Template};
use game_net::{IntentChannel, LocalInputMarker};
use game_protocol::ClientIntent;
use game_sim::SimPos;
use game_voxel::BlockPos;
use lightyear::prelude::MessageSender;
use serde::{Deserialize, Serialize};

use self::act::Desk;
pub use self::act::{Act, Decision};
pub use self::builder::BuilderParams;
pub use self::intents::{Answer, IntentCounts, IntentKind, IntentTable};
pub use self::params::{Check, Params};
pub use self::rng::BotRng;
use crate::bot::{Answers, BotInput, BotStats};

/// What a bot knows when it decides.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    /// Ticks since the bot started deciding.
    pub tick: u64,
    /// The block of its feet, once it knows its player's position.
    pub feet: Option<BlockPos>,
    /// The server's answers to what the bot sent, received since the last decision.
    pub answers: &'a [Answer],
}

/// What every bot draws before its behaviour exists, used or not: the draws that follow, and so
/// the recorded runs, depend on it. A behaviour that needs more draws it in its first
/// [`Decide::decide`]; nothing is ever added here.
#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub heading: u16,
    phase: u64,
}

impl Start {
    fn draw(rng: &mut BotRng) -> Self {
        Self {
            heading: rng.yaw(),
            phase: rng.next_u64(),
        }
    }

    /// The first tick of something done every `interval` ticks: somewhere in the first
    /// interval, so that the bots of a run do not all do it in the same tick.
    pub fn first(&self, interval: u64) -> u64 {
        self.phase % interval.max(1)
    }
}

/// One behaviour. Pure: what it decides depends only on its own state, on what the bot sees
/// and on the bot's random source (no clock, no other source).
pub trait Decide {
    /// What `bots.ron` may set for it.
    type Params: Params;

    fn new(start: &Start, params: &Self::Params) -> Self;

    fn decide(&mut self, seen: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>);
}

/// Makes everything that must know every behaviour from one list. An enum and not a
/// `Box<dyn Decide>`: a behaviour missing somewhere does not compile.
macro_rules! behaviours {
    ($($name:ident: $profile:ident($behaviour:ty), default $weight:literal, $what:literal;)+) => {
        /// A bot's profile.
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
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

        /// Each behaviour's parameters. A field the file leaves out takes its default.
        #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct BehaviourParams {
            $(pub $name: <$behaviour as Decide>::Params,)+
        }

        impl BehaviourParams {
            pub(crate) fn check(&self, origin: &ConfigOrigin, errors: &mut ConfigErrors) {
                $(self.$name.check(&mut Check::new(stringify!($name), origin, errors));)+
            }

            /// The behaviours' sections of the template: those with something to set.
            pub(crate) fn describe(&self, mut template: Template) -> Template {
                $(if <$behaviour as Decide>::Params::ANY {
                    template = self
                        .$name
                        .describe(template.section(stringify!($name), concat!("It ", $what, ".")))
                        .end_section();
                })+
                template
            }

            /// `profile`'s parameters in JSON, its fields in the order of their type.
            pub(crate) fn json(&self, profile: Profile) -> serde_json::Result<String> {
                match profile {
                    $(Profile::$profile => serde_json::to_string(&self.$name),)+
                }
            }
        }

        /// The state of the behaviour a bot plays.
        #[derive(Clone, Debug)]
        enum Plan {
            $($profile($behaviour),)+
        }

        impl Plan {
            fn new(profile: Profile, start: &Start, params: &BehaviourParams) -> Self {
                match profile {
                    $(Profile::$profile => {
                        Self::$profile(Decide::new(start, &params.$name))
                    })+
                }
            }

            fn decide(&mut self, seen: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>) {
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

/// One bot's behaviour: its plan, its random source, and what it sent.
#[derive(Resource, Clone, Debug)]
pub struct Behaviour {
    plan: Plan,
    rng: BotRng,
    /// Ticks since the bot started deciding.
    tick: u64,
    desk: Desk,
}

impl Behaviour {
    /// A behaviour of `profile` drawing from `rng`.
    pub fn new(profile: Profile, mut rng: BotRng, params: &BehaviourParams) -> Self {
        let start = Start::draw(&mut rng);
        Self {
            plan: Plan::new(profile, &start, params),
            rng,
            tick: 0,
            desk: Desk::default(),
        }
    }

    pub fn profile(&self) -> Profile {
        self.plan.profile()
    }

    /// Counts the server's `answers`; the next decision sees them too.
    pub fn hear(&mut self, answers: &[Answer]) {
        self.desk.hear(answers);
    }

    /// What the bot sent and what the server answered, since it plays.
    pub fn counts(&self) -> &IntentTable {
        &self.desk.counts
    }

    /// This tick's decision. `feet` is the block of the bot's feet if it knows its player's
    /// position, `answers` the server's since the last decision.
    pub fn decide(&mut self, feet: Option<BlockPos>, answers: &[Answer]) -> Decision {
        let seen = Seen {
            tick: self.tick,
            feet,
            answers,
        };
        let mut act = Act::new(self.tick, &mut self.desk);
        self.tick += 1;
        self.plan.decide(&seen, &mut self.rng, &mut act);
        act.done()
    }
}

/// Once per frame (outside the fixed loop, so a rollback never draws again): the bot's
/// decision. Its input is written into [`BotInput`] (sent at every tick by the input system),
/// its actions are sent on the intent channel.
pub(crate) fn drive(
    mut behaviour: ResMut<'_, Behaviour>,
    mut input: ResMut<'_, BotInput>,
    stats: Res<'_, BotStats>,
    answers: Res<'_, Answers>,
    players: Query<'_, '_, &SimPos, With<LocalInputMarker>>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>>,
) {
    // Counted even out of the game: an answer may come after the player is gone.
    behaviour.hear(&answers.0);
    let Ok(mut sender) = senders.single_mut() else {
        return;
    };
    if !stats.in_game {
        return;
    }
    let feet = players.iter().next().map(|pos| pos.0.block());
    let decision = behaviour.decide(feet, &answers.0);
    if input.0 != decision.input {
        input.0 = decision.input;
    }
    for intent in decision.intents {
        sender.send::<IntentChannel>(intent);
    }
}
