//! What a bot does (ADR 0030; one file per behaviour since step B3 of
//! `docs/specs/ai-control-and-bots.md`): a profile and a seeded random source decide its input
//! and its edits, the same way for the same seed, so that two runs load the server the same
//! way.
//!
//! **To add a behaviour**: one file with a type that implements [`Decide`], its `mod` line, and
//! one line **at the end** of the `behaviours!` list below. The list makes its [`Profile`], its
//! weight in the [`Mix`] of `bots.ron`, its section of parameters ([`Params`]) and its lines in
//! the template. Its default weight is 0: the runs recorded before it must keep their bots.
//!
//! **What a behaviour does goes through [`Act`]**: a movement input, and any action of
//! the protocol. `Act` numbers the edits and commands, holds back what would exceed the
//! server's pace, and counts what is sent and answered, per behaviour and per action
//! ([`IntentTable`], in the run's rows). The answers come back in [`Seen::answers`].
//!
//! The decision is pure ([`Behaviour::decide`]); the system that applies it reads the bot's own
//! player position (corrected by the server through prediction, since the bot never
//! simulates) and sends the input and the actions.

mod act;
mod builder;
mod commander;
mod crowd;
mod idle;
mod intents;
mod params;
mod rng;
mod script;
mod settler;
mod spread;
#[cfg(test)]
mod tests;
mod traveller;
mod walk;

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;

use bevy::prelude::*;
use game_content::config::{ConfigErrors, ConfigOrigin, Template};
use game_content::items::{ItemRegistry, ItemType};
use game_net::{IntentChannel, LocalInputMarker};
use game_protocol::{ClientIntent, CommandLine, CommandOutcome};
use game_sim::{SimPos, Tick};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ItemTypeId};
use lightyear::prelude::MessageSender;
use serde::{Deserialize, Serialize};

use self::act::Desk;
pub use self::act::{Act, Decision};
pub use self::builder::BuilderParams;
pub use self::commander::CommanderParams;
pub use self::intents::{Answer, IntentCounts, IntentKind, IntentTable};
pub use self::params::{Check, Params};
pub use self::rng::BotRng;
pub use self::script::{ScriptParams, Step};
pub use self::settler::SettlerParams;
pub use self::traveller::TravellerParams;
use crate::bot::{Answers, BotInput, BotStats, MayRun, Placeable};

/// What a bot knows when it decides.
#[derive(Clone, Copy, Debug)]
pub struct Seen<'a> {
    /// Ticks since the bot started deciding.
    pub tick: u64,
    /// The block of its feet, once it knows its player's position.
    pub feet: Option<BlockPos>,
    /// The server's answers to what the bot sent, received since the last decision.
    pub answers: &'a [Answer],
    /// The names of the commands the server lets it run now.
    pub commands: &'a [String],
    /// A block of the server's content that it may place, for a behaviour that places some
    /// ([`Params::places`]).
    pub block: Option<BlockId>,
    /// The blocks its parameters name ([`Params::blocks`]) that the server's content has, in their
    /// default state.
    pub named: &'a BTreeMap<String, BlockId>,
}

impl Seen<'_> {
    pub fn may_run(&self, command: &str) -> bool {
        self.commands.iter().any(|name| name == command)
    }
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
                $(self.$name.check(&mut Check::new(
                    concat!("behaviours.", stringify!($name)).to_owned(),
                    origin,
                    errors,
                ));)+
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

            /// The capabilities that `profile`'s actions need and a player does not have.
            pub fn needs(&self, profile: Profile) -> &[String] {
                match profile {
                    $(Profile::$profile => self.$name.needs(),)+
                }
            }

            pub(crate) fn places(&self, profile: Profile) -> bool {
                match profile {
                    $(Profile::$profile => self.$name.places(),)+
                }
            }

            /// The blocks that `profile`'s actions name.
            pub(crate) fn blocks(&self, profile: Profile) -> Vec<String> {
                match profile {
                    $(Profile::$profile => self.$name.blocks(),)+
                }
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
    commander: Commander(commander::Commander), default 0, "walks away and runs one command";
    settler: Settler(settler::Settler), default 0, "walks away, breaks what holds it and places blocks behind it";
    script: Script(script::Script), default 0, "stands still and does the steps it is given";
    traveller: Traveller(traveller::Traveller), default 0, "goes to a realm and back, again and again";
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
    needs: Vec<String>,
    places: bool,
    /// The blocks its parameters name, and those of them the server's content has.
    blocks: Vec<String>,
    named: BTreeMap<String, BlockId>,
    /// The stacks of the blocks it places that it did not take yet: placing asks for the item in every mode
    /// (ADR 0099). A mode whose blocks are free leaves it what it took.
    to_take: Vec<(ItemTypeId, NonZeroU16)>,
    /// Its player's number, asked for only if it needs a right.
    player: Option<u32>,
}

/// The first item of `items` that places the block `block`, by type name.
pub(crate) fn item_placing<'a>(
    items: &'a ItemRegistry,
    block: &str,
) -> Option<(ItemTypeId, &'a ItemType)> {
    (items.iter()).find(|(_, item)| item.places.as_deref() == Some(block))
}

/// Ticks between two questions about its player's number: its player may not exist yet.
const ASK_PLAYER_TICKS: u64 = 60;

/// The player's number in `answer`, if it answers `/whoami`.
fn player_number(answer: &Answer) -> Option<u32> {
    let Answer::Command {
        outcome: CommandOutcome::Done(reply),
        ..
    } = answer
    else {
        return None;
    };
    (reply.key.as_str() == "mossholm.whoami")
        .then(|| reply.args.as_slice().get(1)?.as_str().parse().ok())
        .flatten()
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
            needs: params.needs(profile).to_vec(),
            places: params.places(profile),
            blocks: params.blocks(profile),
            named: BTreeMap::new(),
            to_take: Vec::new(),
            player: None,
        }
    }

    pub fn profile(&self) -> Profile {
        self.plan.profile()
    }

    /// Whether it places blocks: [`Self::decide`] then needs one.
    pub fn places(&self) -> bool {
        self.places
    }

    /// Whether it reads anything in the server's content.
    pub fn reads_content(&self) -> bool {
        self.places || !self.blocks.is_empty()
    }

    /// Finds the blocks its parameters name in the server's `registry`.
    pub fn learn(&mut self, registry: &BlockRegistry) {
        for name in &self.blocks {
            let found = registry
                .type_of(name)
                .and_then(|block| registry.default_state(block));
            match found {
                Some(id) => {
                    self.named.insert(name.clone(), id);
                }
                None => {
                    warn!(block = %name, "the server's content has no such block: never placed");
                }
            }
        }
    }

    /// Will take, once it plays, a full stack of each block it places: those it named ([`Self::learn`]) and
    /// `block`, by the `items` of the server's content.
    pub fn stock_up(
        &mut self,
        registry: &BlockRegistry,
        items: &ItemRegistry,
        block: Option<BlockId>,
    ) {
        let chosen = block.and_then(|block| registry.type_name(registry.block_type(block)?));
        let named = self.named.keys().map(String::as_str);
        let names: BTreeSet<&str> = named.chain(chosen).collect();
        self.to_take = names
            .into_iter()
            .filter_map(|name| {
                let (item, kind) = item_placing(items, name)?;
                Some((item, NonZeroU16::new(kind.max_stack)?))
            })
            .collect();
    }

    /// Counts the server's `answers`; the next decision sees them too.
    pub fn hear(&mut self, answers: &[Answer]) {
        self.desk.hear(answers);
        if !self.needs.is_empty() && self.player.is_none() {
            self.player = answers.iter().find_map(player_number);
        }
    }

    /// The capabilities it needs and its player's number, once it knows it: whoever runs the
    /// server gives them (`cargo xtask load-test`, on its console).
    pub fn wants(&self) -> Option<(u32, &[String])> {
        self.player.map(|player| (player, self.needs.as_slice()))
    }

    /// What the bot sent and what the server answered, since it plays.
    pub fn counts(&self) -> &IntentTable {
        &self.desk.counts
    }

    /// This tick's decision. `feet` is the block of the bot's feet if it knows its player's
    /// position, `answers` the server's since the last decision, `commands` the names of those
    /// it may run, `block` one that it may place, if it [`places`](Self::places) any.
    pub fn decide(
        &mut self,
        feet: Option<BlockPos>,
        answers: &[Answer],
        commands: &[String],
        block: Option<BlockId>,
    ) -> Decision {
        let seen = Seen {
            tick: self.tick,
            feet,
            answers,
            commands,
            block,
            named: &self.named,
        };
        let mut act = Act::new(self.tick, &mut self.desk);
        if !self.needs.is_empty()
            && self.player.is_none()
            && self.tick.is_multiple_of(ASK_PLAYER_TICKS)
        {
            act.command(CommandLine::truncated("whoami"));
        }
        if let Some(&(item, count)) = self.to_take.last()
            && (self.tick).is_multiple_of(IntentKind::SlotAction.interval_ticks())
            && act.take(item, count)
        {
            self.to_take.pop();
        }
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
    may_run: Res<'_, MayRun>,
    placeable: Res<'_, Placeable>,
    tick: Res<'_, Tick>,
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
    let decision = behaviour.decide(feet, &answers.0, &may_run.0, placeable.0);
    if input.0 != decision.input {
        input.0 = decision.input;
    }
    for mut intent in decision.intents {
        // As the client's own edits: after the last tick simulated (ADR 0070).
        if let ClientIntent::EditRequest { tick: at, .. } = &mut intent {
            *at = tick.0;
        }
        sender.send::<IntentChannel>(intent);
    }
}
