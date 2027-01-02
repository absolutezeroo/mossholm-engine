//! The creatures of a set of packs: `creatures/<name>.ron` ([`CreatureFile`]) is the creature `pack:name`, the
//! body it moves with, what it needs, what it senses and what it does by itself (ADR 0096, ADR 0097).
//! `creature_changes/<name>.ron` ([`CreatureChangeFile`]) changes those of another pack.
//! `tags/creatures/<name>.ron` declares a group of them, which a creature of any pack joins from its own file, or by a change.
//!
//! Read by the server alone, whose creatures think: neither in the content hash nor sent. A client is told
//! the name, the body and the act of each one near it; what it looks like is an entry of `assets/creatures/`
//! ([`crate::creature_looks`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use serde::Deserialize;

use crate::ContentError;
use crate::gauges::{GaugeRules, PackGauges, thousandths, thousandths_or_none};
use crate::harms::PackHarms;
use crate::loot::PackLoot;
use crate::pack::PackManifest;
use crate::projectiles::FlightTable;
use crate::statuses::PackStatuses;

mod breeds;
mod load;
mod spawns;

#[cfg(test)]
mod tests;

pub use crate::between::Between;
pub use breeds::{
    BORN_RANGE, BREEDS_MOST_RANGE, BREEDS_WITHIN_RANGE, Breeds, CreatureTrait,
    MAX_TRAIT_NAME_BYTES, MAX_TRAITS, TRAIT_RANGE, TraitMoves,
};
pub use load::load_creatures;
pub use spawns::{
    LEAVES_AFTER_S_RANGE, LEAVES_BEYOND_RANGE, MAX_ONE_IN, MAX_SPAWN_GROUP, MAX_SPAWN_WITH,
    MAX_SPAWNS, POPULATION_MOST_RANGE, POPULATION_S_RANGE, REGION_RANGE, REGION_STEP,
    SPAWN_AWAY_RANGE, SPAWN_EVERY_S_RANGE, SPAWN_NEAR_RANGE, SpawnBeside, SpawnFile, SpawnLeaves,
    SpawnOverTime, SpawnPlace, SpawnPopulation, SpawnWithLand, unknown_biomes, unknown_realms,
};

/// The most creatures a set of packs may have.
pub const MAX_CREATURES: usize = 1024;
/// The most bytes one creature's file may have, checked before it is parsed.
pub const MAX_CREATURE_FILE_BYTES: usize = 64 * 1024;
/// The most bytes of a creature's name, `pack:name` (`game_protocol::MAX_CONTENT_NAME_BYTES`, checked where
/// both are known).
pub const MAX_CREATURE_NAME_BYTES: usize = 64;
/// The most deeds of a creature.
pub const MAX_DEEDS: usize = 64;
/// The most steps of a deed.
pub const MAX_STEPS: usize = 8;
/// The most gauges of a creature.
pub const MAX_CREATURE_GAUGES: usize = 16;
/// The most kinds of harm a creature resists.
pub const MAX_CREATURE_RESISTS: usize = 16;
/// The most others a creature feels something for.
pub const MAX_FEELINGS: usize = 16;
/// The most worths that make the weight of a deed.
pub const MAX_WORTHS: usize = 8;
/// The most tests a creature's file may hold, those inside another counted.
pub const MAX_CREATURE_TESTS: usize = 256;
/// The most names one list of kinds or of blocks holds.
pub const MAX_CREATURE_NAMES: usize = 64;
/// The most bytes of the name of an act (`game_protocol::MAX_ACT_NAME_BYTES`).
pub const MAX_ACT_NAME_BYTES: usize = 32;
/// How far a step may lead, in blocks.
pub const WITHIN_RANGE: RangeInclusive<f32> = 1.0..=64.0;
/// How far a creature looks for a block to go to, in blocks.
pub const SEEKS_RANGE: RangeInclusive<f32> = 1.0..=32.0;
/// The most calls a creature has, and the most it does by itself with them, or makes of those of others.
pub const MAX_CALLS: usize = 16;
/// The most rules of what may be done to a creature.
pub const MAX_TAKES: usize = 16;
/// The most items that one kind of creature takes (`game_protocol::MAX_TAKEN_ITEMS`).
pub const MAX_TAKEN_ITEMS: usize = 256;
/// The most names one kind shows ([`Shows`]).
pub const MAX_SHOWS: usize = 8;
/// The most statuses a file gives its own creature.
pub const MAX_CREATURE_STATUSES: usize = 8;
/// The least that one of them lasts, in milliseconds: it is given again as the creature thinks, once a second at the least.
const LEAST_OF_A_STATUS_MS: i32 = 2_000;
/// The most gauges one rule moves.
pub const MAX_TAKES_GAUGES: usize = 8;
/// The most files of changes of a set of packs.
pub const MAX_CREATURE_CHANGES: usize = 256;
/// How many files may be based one on the other.
pub const MAX_BASED_ON: usize = 8;
/// The most ways of striking of a creature.
pub const MAX_CREATURE_STRIKES: usize = 8;
/// The most a blow of a creature takes, in thousandths.
pub const MAX_CREATURE_BLOW: i32 = 1_000_000;
/// How far a creature strikes, from its body to the other's, in blocks.
pub const CREATURE_REACH_RANGE: RangeInclusive<f32> = 0.1..=6.0;
/// The same of what it throws.
pub const CREATURE_THROW_RANGE: RangeInclusive<f32> = 1.0..=40.0;
/// The most projectiles of one blow.
pub const MAX_CREATURE_SHOTS: u8 = 8;
/// The most blocks that one step breaks.
pub const MAX_CREATURE_BREAKS: u8 = 8;
/// How many a step of a deed has come at most, and how many there may be of them around one.
pub const MAX_CREATURE_BRINGS: u8 = 8;
pub const MAX_CREATURE_BROUGHT: u8 = 16;
/// How far from it those come, in blocks.
pub const BRINGS_AWAY_RANGE: RangeInclusive<f32> = 2.0..=32.0;
/// The time from one blow of a creature to the next, in seconds.
pub const CREATURE_BLOW_EVERY_S_RANGE: RangeInclusive<f32> = 0.2..=10.0;
/// The most blows one step strikes before it is over.
pub const MAX_STEP_BLOWS: u8 = 32;
/// How long a creature takes to grow, in seconds.
pub const GROWS_S_RANGE: RangeInclusive<f32> = 1.0..=604_800.0;
/// The most a creature trusts a player, in thousandths.
pub const MAX_TRUST: i32 = 100_000;
/// How seldom a creature may look about it, in seconds.
pub const SENSES_EVERY_S_RANGE: RangeInclusive<f32> = 0.0..=5.0;
/// How far the others of its group may be, in blocks.
pub const GROUP_WITHIN_RANGE: RangeInclusive<f32> = 4.0..=48.0;
/// How many one group may hold.
pub const GROUP_MOST_RANGE: RangeInclusive<u8> = 2..=32;
/// How long between two calls that a creature makes by itself, in seconds.
pub const VOICE_EVERY_S_RANGE: RangeInclusive<f32> = 0.5..=3600.0;
/// How long a creature may remember one it senses no more, or hold one to be the cause of what it feels, in seconds.
pub const REMEMBERS_S_RANGE: RangeInclusive<f32> = 0.1..=600.0;
/// How far a creature may sense another, in blocks.
pub const SENSES_RANGE: RangeInclusive<f32> = 0.0..=48.0;
/// How deep a creature may go down at once, in blocks.
pub const DROPS_RANGE: RangeInclusive<f32> = 0.0..=32.0;
/// How high one may fly above the ground, in blocks.
pub const FLIES_RANGE: RangeInclusive<f32> = 1.0..=32.0;
/// How deep under the surface of a fluid one swims, in blocks.
pub const DEEP_RANGE: RangeInclusive<f32> = 0.0..=48.0;
/// How far from the middle one goes round in the air, and how high above the ground, in blocks.
pub const CIRCLE_RADIUS_RANGE: RangeInclusive<f32> = 3.0..=32.0;
pub const CIRCLE_HIGH_RANGE: RangeInclusive<f32> = 1.0..=48.0;
/// How high above the ground one holds on to a block, in blocks.
pub const CLINGS_UP_RANGE: RangeInclusive<f32> = 1.0..=24.0;
/// How long a step, or the rest after a deed, may last, in seconds.
pub const DEED_S_RANGE: RangeInclusive<f32> = 0.0..=3600.0;
/// How long ago a harm may be asked about, in seconds.
pub const HARMED_S_RANGE: RangeInclusive<f32> = 0.1..=3600.0;

/// One pack's `creatures/`, `creature_changes/`, `tags/creatures/` and `world/spawns/` folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct CreatureSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
    /// Those of `creature_changes/`.
    pub changes: &'a [(S, S)],
    /// Those of `tags/creatures/`.
    pub tags: &'a [(S, S)],
    /// Those of `world/spawns/`.
    pub spawns: &'a [(S, S)],
}

/// Contents of a `tags/creatures/<name>.ron` file: the group `pack:name` of creatures, which each joins from
/// its own file, `tags: ["pack:name"]`, or by a file of `creature_changes/`. A file that names creatures names the group `"#pack:name"`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureTagFile {
    /// What its creatures have in common, for whoever reads the pack.
    #[serde(default)]
    pub description: String,
}

/// Contents of a `creature_changes/<name>.ron` file: what this pack changes of the creatures of the packs it depends on.
///
/// ```ron
/// // content/mymod/creature_changes/calm.ron
/// (
///     creatures: ["other:walker", "#other:quiet_ones"],
///     changes: (
///         without: ["does.run", "voice"],
///         does: [(name: "doze", weight: 2, do: stand(s: (4, 9)))],
///     ),
/// )
/// ```
///
/// What a change says holds for the creatures that are `based_on` the changed one too, unless their own files say
/// otherwise. Two files may change one creature, as long as they do not say one thing of it otherwise (the same deed, the
/// same field...): that is refused, unless the pack of one depends on the pack of the other, and then has the last word.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureChangeFile {
    /// Whom it changes, 1 to 64 names: a creature of a pack that this one depends on, `pack:name`, or a group,
    /// `"#pack:name"`: those of these packs that are in it by their own files. One of this pack says it in its own file.
    pub creatures: Vec<String>,
    /// What changes, in the words of a creature's own file; a name without its pack is of this pack, a gauge of
    /// another's too. `without` comes first, and takes away; then an entry of `gauges`, `calls`, `strikes`, `traits`, `resists`, `does`, `takes` or `shows`
    /// takes the place of the one of the same name, and a new one comes after those there, but in `takes` and `shows`, where it comes
    /// before them, since the first that fits is done, or shown; what is in `tags`, `feels`, `voice`, `heeds` and `statuses` is added to theirs
    /// (`without: ["feels"]` first, to have only this); any other field is the whole of it. No `based_on`. What a new act
    /// or a new call looks and sounds like is for a file of `assets/creature_changes/` to say.
    pub changes: CreatureFile,
}

/// Contents of a `creatures/<name>.ron` file.
///
/// ```ron
/// // content/mymod/creatures/walker.ron
/// (
///     body: "walker",
///     tags: ["quiet_ones"],
///     gauges: {
///         "hunger": (max: 100, start: 60, changes: [(each_s: -0.1)]),
///         "fear": (max: 100, start: 0, changes: [(each_s: -8)]),
///         "coat": (max: 100, start: 100, changes: [(each_s: 0.1)]),
///     },
///     senses: (sees: (range: 20, angle: 280), hears: 1, smells: 6),
///     feels: [(of: player, gauge: "fear", within: 8, each_s: 60)],
///     group: (within: 24, most: 8),
///     calls: {
///         "here": (reaches: 24),
///         "alarm": (reaches: 32, about: cause("fear")),
///     },
///     voice: [
///         (call: "here", every_s: (20, 60)),
///         (call: "alarm", when: gauge(name: "fear", at_least: 40), every_s: (3, 6)),
///     ],
///     heeds: [(call: "alarm", gauge: "fear", adds: 60)],
///     does: [
///         (name: "run", rank: 10, when: gauge(name: "fear", at_least: 50), while: gauge(name: "fear", at_least: 15),
///             do: flee(from: cause("fear"), to: 24)),
///         (name: "eat", by: [low("hunger")], do: go_to(blocks: ["#mymod:pasture"], within: 12), then: [
///             act(name: "graze", s: 3),
///             adds(gauge: "hunger", amount: 12),
///         ]),
///         (name: "rejoin", weight: 4, when: not(knows(who: leader, within: 10)), do: approach(who: leader, stops: 5)),
///         (name: "roam", weight: 0.3, do: wander(within: 10), again_s: (4, 12)),
///         (name: "chew", asked: true, do: look_at(who: player, s: 1), then: [act(name: "graze", s: 3)]),
///     ],
///     takes: [
///         (name: "fed", of: ["#mymod:fodder"], takes: 1, when: gauge(name: "hunger", under: 80),
///             gauges: [(gauge: "hunger", by: 30)], trust: 5, does: "chew"),
///         (name: "clipped", of: ["#mymod:clippers"], when: gauge(name: "coat", at_least: 100),
///             gauges: [(gauge: "coat", by: -100)], gives: "mymod:clipped"),
///     ],
///     shows: [(name: "bare", when: gauge(name: "coat", under: 60))],
///     strikes: { "kick": (harm: "mymod:blow", amount: 2, push: 5) },
///     struck: (trust: -40, gauges: [(gauge: "fear", by: 50)]),
///     home: (on: ["#mymod:pasture"]),
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureFile {
    /// Another creature, `name` or `pack:name`: what its file says holds here too, unless this file says otherwise.
    /// `gauges`, `calls`, `strikes`, `traits`, `resists`, `does`, `takes` and `shows` go entry by entry, by their names: one of the same name takes the
    /// place of the other's, a new one comes after them. Any other field that is written here is the whole of it.
    /// 8 files one on the other at most.
    #[serde(default)]
    pub based_on: Option<String>,
    /// What it does not take from the one it is based on: a field (`"group"`), or an entry of one
    /// (`"does.sleep"`, `"takes.fed"`, `"gauges.fear"`, `"calls.here"`, `"traits.timid"`, `"shows.bare"`, `"resists.fall"`).
    #[serde(default)]
    pub without: Vec<String>,
    /// The body it moves with, a file of `bodies/`: `name`, or `pack:name`. It must have one, of its own or of the
    /// creature it is based on.
    #[serde(default)]
    pub body: Option<String>,
    /// The groups it is of, files of `tags/creatures/`: `name`, or `pack:name`.
    #[serde(default)]
    pub tags: Vec<String>,
    /// What it needs and what it feels, 16 at most, each by a name of its own: the rules are those of a file
    /// of `rules/gauges/`, without `gives` and `harm`. The other places of this file name one by the same name. A harm
    /// takes from the one that its `takes_from` names, `pack:name`: in the pack of that gauge, its own `"life"`
    /// is it. A creature without it is not harmed. One of `at_min: die` is what it dies of when it is empty.
    #[serde(default)]
    pub gauges: BTreeMap<String, GaugeRules>,
    /// How it knows of others; without it, of nobody.
    #[serde(default)]
    pub senses: Option<CreatureSenses>,
    /// What those it senses do to its gauges, 16 at most.
    #[serde(default)]
    pub feels: Vec<Feeling>,
    /// Those it keeps to; without it, it lives alone.
    #[serde(default)]
    pub group: Option<CreatureGroup>,
    /// What it says, 16 calls at most, each by a name of its own, `[a-z0-9_]+`: the look of the creature says
    /// what it sounds like.
    #[serde(default)]
    pub calls: BTreeMap<String, CreatureCall>,
    /// When it says it by itself, whatever it is doing, 16 at most. It says nothing while it sleeps, nor twice
    /// in half a second.
    #[serde(default)]
    pub voice: Vec<Voice>,
    /// What the calls of others do to its gauges, 16 at most.
    #[serde(default)]
    pub heeds: Vec<Heeds>,
    /// What it does by itself, 64 deeds at most. It stands still without any.
    #[serde(default)]
    pub does: Vec<Deed>,
    /// What a player who uses what is in hand on it does to it, 16 rules at most: the first that fits is done. An
    /// item that none names is used as if the creature were not there; one that a rule names, while none fits,
    /// does nothing.
    #[serde(default)]
    pub takes: Vec<Takes>,
    /// What may be seen of it besides what it does, 8 at most: the first whose `when` holds is shown, and its look says how
    /// (`shown`, in `assets/creatures/`). As it is without any.
    #[serde(default)]
    pub shows: Vec<Shows>,
    /// What it makes of the ground on its way.
    #[serde(default)]
    pub ways: Option<CreatureWays>,
    /// How it strikes, 8 ways at most, each by a name of its own, `[a-z0-9_]+`: the step `attack` says which, and its
    /// look what it plays meanwhile, the act of that name.
    #[serde(default)]
    pub strikes: BTreeMap<String, CreatureStrike>,
    /// What a blow that takes something from it does to what it feels.
    #[serde(default)]
    pub struck: Option<WhenStruck>,
    /// The statuses it has for as long as something is so, 8 at most: what burns in the light of the day, is stronger by night, rages
    /// once it has little left.
    #[serde(default)]
    pub statuses: Vec<CreatureStatus>,
    /// The place it comes back to; without it, it has none.
    #[serde(default)]
    pub home: Option<CreatureHome>,
    /// What it becomes once it has lived so long: an age is a creature of its own. It keeps its number, whom it trusts
    /// and what it has of the gauges that both have. With no room for its new body, it waits for some. One that only
    /// passes does not grow.
    #[serde(default)]
    pub grows: Option<Grows>,
    /// With whom it has young, and what it takes; it has none without it. The step `breed` of a deed is what brings one.
    #[serde(default)]
    pub breeds: Option<Breeds>,
    /// What differs from one of its kind to another, 8 at most, each by a name of its own, `[a-z0-9_]+`. The young have
    /// theirs of their parents, by the same names.
    #[serde(default)]
    pub traits: BTreeMap<String, CreatureTrait>,
    /// What it leaves where it dies: a table, `pack:name`, a file of `crafting/loot/`. Nothing without it. In that table,
    /// `tool` is what it was struck with last, `by` is `broken` for one that a player struck, `hunted` for one that another
    /// creature did, and `changed` for one that died by itself; an entry of `itself`, or that asks for a `state`, gives nothing.
    #[serde(default)]
    pub gives: Option<String>,
    /// How much it holds its ground when a blow pushes it, in percent: 0, as without this, is pushed as the item
    /// says, 100 not at all.
    #[serde(default)]
    pub resists_push: Option<u8>,
    /// How much of each kind of harm does nothing to it, in percent, 1 to 100, by the name of the harm, a file of
    /// `rules/harms/`: `{"fall": 100}` for one that lands on its feet. A harm that is a `kind_of` it counts too. 16 at most. What hurts by harms that do nothing at all to
    /// it, a fluid or a block, is a way like any other to it. A status it has adds its own to these.
    #[serde(default)]
    pub resists: BTreeMap<String, u8>,
}

/// A way a creature strikes others: a blow of its body, or what it throws.
///
/// ```ron
/// strikes: {
///     "bite": (harm: "bite", amount: 3),
///     "volley": (throws: (projectile: "spine", speed: 22, shots: 3, apart: 6), reach: 16, lands_s: 0.5, every_s: 2.5),
/// }
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureStrike {
    /// The kind of harm, a file of `rules/harms/`: `name`, or `pack:name`. It takes from the gauge of the other that its
    /// `takes_from` names, and nothing from one that has no such gauge. Needed without `throws`; with it, the projectile says it.
    #[serde(default)]
    pub harm: String,
    /// How much each blow takes: above 0, to 1000. Needed without `throws`, as `harm`.
    #[serde(default, deserialize_with = "thousandths")]
    pub amount: i32,
    /// What it throws in place of a blow of its body. It stops as soon as it is near enough (`reach`) and has who it is after in
    /// sight, and the blow counts once it is thrown, whoever it meets.
    #[serde(default)]
    pub throws: Option<CreatureThrows>,
    /// How far from its body the other's may be, in blocks: 0.1 to 6, or 1 to 40 with `throws`. No blow goes through a block.
    #[serde(default = "a_bite_away")]
    pub reach: f32,
    /// How fast who is struck is pushed away, in blocks a second, 0 to 20; what a creature resists is taken off.
    #[serde(default, deserialize_with = "thousandths")]
    pub push: i32,
    /// How long after it begins the blow lands, in seconds: no more than `every_s`. One that is out of reach by then is
    /// missed; what it throws leaves it all the same, while nothing is between.
    #[serde(default = "a_snap")]
    pub lands_s: f32,
    /// How long from one blow to the next, in seconds: 0.2 to 10.
    #[serde(default = "one")]
    pub every_s: f32,
}

/// What a creature throws: a projectile out of nothing, from its eyes to who it is after, where that one is as it leaves. It is
/// aimed high enough to get there, by its weight and the drag of the air. It harms players as the blows of creatures do, and
/// other creatures on its way, never the one that threw it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureThrows {
    /// The projectile, a file of `projectiles/`: `name`, or `pack:name`. It is drawn as the item that it `shows`. At `speed`, with its
    /// `drag` and for as long as it `lasts_s`, 10 seconds at most, it must get as far as `reach` and two blocks.
    pub projectile: String,
    /// How fast it leaves, in blocks a second: 1 to 100.
    #[serde(deserialize_with = "thousandths")]
    pub speed: i32,
    /// How far it goes astray at most, in degrees: 0 to 45.
    #[serde(default, deserialize_with = "thousandths")]
    pub spread: i32,
    /// How many leave at once: 1 to 8.
    #[serde(default = "one_shot")]
    pub shots: u8,
    /// How far apart these are, in degrees, 0 to 45: the first one straight, then one on each side.
    #[serde(default, deserialize_with = "thousandths")]
    pub apart: i32,
}

const fn one_shot() -> u8 {
    1
}

const fn a_bite_away() -> f32 {
    0.8
}

const fn a_snap() -> f32 {
    0.25
}

/// What a blow does to what a creature feels, whatever struck it.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhenStruck {
    /// How much more it trusts the player who struck it, or less under 0, as is usual: -100 to 100.
    #[serde(default, deserialize_with = "thousandths")]
    pub trust: i32,
    /// What it does to its gauges, 8 at most.
    #[serde(default)]
    pub gauges: Vec<TakesGauge>,
    /// What it does back to who struck it from near: what has spines pricks who bites it.
    #[serde(default)]
    pub back: Option<StruckBack>,
}

/// What a blow costs who strikes it. It is spared by what spares from the creature's own blows, and is itself no blow that
/// another would answer.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StruckBack {
    /// The kind of harm, a file of `rules/harms/`: `name`, or `pack:name`.
    pub harm: String,
    /// How much it takes: above 0, to 1000.
    #[serde(deserialize_with = "thousandths")]
    pub amount: i32,
    /// How far from its body the other's may be, in blocks: 0.1 to 6. Who strikes from farther, by a long weapon or by what flies, is
    /// not touched.
    #[serde(default = "a_bite_away")]
    pub within: f32,
}

/// A status a creature has by itself.
///
/// ```ron
/// statuses: [
///     (status: "mymod:burning", when: all([lit(least: 12), under_sky])),
///     (status: "mymod:rage", when: gauge(name: "life", under: 15)),
/// ]
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureStatus {
    /// Its name, a file of `rules/statuses/`: `name`, or `pack:name`. It has a `lasts_s`, of 2 at least: it is given again meanwhile,
    /// and goes that long after `when` no longer holds.
    pub status: String,
    /// When it has it.
    pub when: CreatureTest,
}

/// The home of a creature: where it first stood when it had none. It is kept with the creature, and an age hands it to the
/// next. Once it finds no way back to it, it makes another where it is.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureHome {
    /// The blocks it makes it on: names, `pack:name`, or tags, `"#pack:name"`, 64 at most. Any without it.
    #[serde(default)]
    pub on: Vec<String>,
}

/// What a creature becomes.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grows {
    /// The creature it becomes, `name` or `pack:name`.
    pub into: String,
    /// How long after it came to be, or became what it is, in seconds of the world's clock, whether somebody is there or not: a
    /// number, or the least and the most, 1 to 604800. A day of the world is 1200, unless its sky says otherwise.
    pub after_s: Between,
}

/// Something a player may do to a creature with what is in hand.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Takes {
    /// What it is called, `[a-z0-9_]+`, once in the file: `/why` says it.
    pub name: String,
    /// What must be in hand, 64 names at most: items, `pack:name`, or their tags, `"#pack:name"`. An empty hand
    /// without it.
    #[serde(default)]
    pub of: Vec<String>,
    /// How many of the item go, 0 to 64. With 0, the item stays, and one that wears pays its `use`.
    #[serde(default)]
    pub takes: u16,
    /// When it may be done; always without it.
    #[serde(default)]
    pub when: Option<CreatureTest>,
    /// How much it must trust that player at least, 0 to 100.
    #[serde(default, deserialize_with = "thousandths")]
    pub trusts: i32,
    /// What it does to its gauges, 8 at most.
    #[serde(default)]
    pub gauges: Vec<TakesGauge>,
    /// How much more it trusts that player from then on, or less under 0. Trust goes from 0 to 100, is kept with the
    /// creature, and only what is done to it moves it.
    #[serde(default, deserialize_with = "thousandths")]
    pub trust: i32,
    /// The deed it begins, one of its `does`, about that player; it goes on with what it does without it, or when
    /// that is of a higher rank.
    #[serde(default)]
    pub does: Option<String>,
    /// What comes of it, where it stands: a table, `pack:name`, a file of `crafting/loot/`. In that table, `tool` is what was
    /// in hand and `by` is `changed`; an entry of `itself`, or that asks for a `state`, gives nothing.
    #[serde(default)]
    pub gives: Option<String>,
    /// The item, `pack:name`, that comes in hand in place of what goes, as a full one for an empty one: one of it, however
    /// many go. With no room for it, it lies where the creature stands. For a rule that `takes` some.
    #[serde(default)]
    pub leaves: Option<String>,
    /// The creature it becomes at once, `name` or `pack:name`, as one that `grows`: it keeps what both have. One that only
    /// passes stays from then on. Nothing is done, nor spent, without room for its new body. Not with `does`.
    #[serde(default)]
    pub becomes: Option<String>,
    /// How much sooner it grows for it, in seconds, 0 to 604800: for one that `grows`.
    #[serde(default)]
    pub ages_s: f32,
}

/// Something that may be seen of a creature besides what it does.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shows {
    /// What its look knows it by, `[a-z0-9_]+`, once in the file.
    pub name: String,
    /// When it is so.
    pub when: CreatureTest,
}

/// What a rule does to a gauge.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakesGauge {
    pub gauge: String,
    /// What it goes up by, or down under 0.
    #[serde(deserialize_with = "thousandths")]
    pub by: i32,
}

/// What a creature makes of the ground on its way. It never goes over a block that harms who touches it, nor
/// opens anything on its way: the step `opens` of a deed does.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureWays {
    /// The blocks it neither goes over nor jumps, however low: what keeps it in a pen. Names, `pack:name`, or
    /// tags, `"#pack:name"`, 64 at most.
    #[serde(default)]
    pub never: Vec<String>,
    /// The blocks it goes over only when there is no other way but a much longer one: names, `pack:name`, or
    /// tags, `"#pack:name"`, 64 at most.
    #[serde(default)]
    pub avoids: Vec<String>,
    /// The blocks it goes out of its way for, up to twice as far: names or tags, 64 at most.
    #[serde(default)]
    pub likes: Vec<String>,
    /// The fluids it goes into by itself. Unless it `lives` there, it swims only to get somewhere, or away: no walk without an
    /// aim leads it there.
    #[serde(default)]
    pub fluids: FluidWays,
    /// How deep it goes down at once, in blocks, 0 to 32; without it, two of its jumps.
    #[serde(default)]
    pub drops: Option<f32>,
    /// How high it flies, in blocks: a number, or the least and the most, 1 to 32, above the higher of where it left the
    /// ground and where it goes; 2 to 6 without it. Lower on a short way.
    #[serde(default)]
    pub flies: Option<Between>,
    /// How deep it swims, in blocks: how far its feet are under the surface, a number, or the least and the most, 0 to 48; 1
    /// to 4 without it. Less deep where the bottom is nearer. One that is to float has its feet as deep as it sinks in.
    #[serde(default)]
    pub deep: Option<Between>,
    /// `true`: it goes straight, and gives up before what is in its way, in place of looking for a way round: that is
    /// most of what one that goes far costs. For small ones that come in numbers.
    #[serde(default)]
    pub straight: bool,
}

/// How far into a fluid a creature goes by itself. One that is in a fluid already goes through it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FluidWays {
    /// Into none.
    #[default]
    Never,
    /// As long as it stands on the bottom.
    Wades,
    /// Over any.
    Swims,
    /// Into any, and it is at home there: it rests, eats and sleeps in it as on the ground, as deep as it is, and looks for no
    /// way out. Its body is to neither sink nor float by itself (`swim.sink: 0`).
    Lives,
}

impl FluidWays {
    /// Whether it goes where it has no ground under its feet.
    #[must_use]
    pub const fn swims(self) -> bool {
        matches!(self, Self::Swims | Self::Lives)
    }
}

/// Those a creature keeps to. The oldest of them leads, and the next one once it is no more; past `most`, the
/// others make another group beside it. Nothing of it is chosen for good: one that is alone has the first group
/// of its kind that it comes near.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureGroup {
    /// From how far the others are of its group, in blocks: 4 to 48.
    #[serde(default = "a_herd_away")]
    pub within: f32,
    /// How many they are at most, itself counted: 2 to 32.
    #[serde(default = "a_herd")]
    pub most: u8,
    /// The kinds it is of: names of creatures, `name` or `pack:name`, or of groups, `"#pack:name"`. Its own alone
    /// without it.
    #[serde(default)]
    pub of: Vec<String>,
}

const fn a_herd_away() -> f32 {
    24.0
}

const fn a_herd() -> u8 {
    8
}

/// Something a creature says. Every creature that senses it knows of the caller by it as by any noise, who hunts
/// it too.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureCall {
    /// From how far one that hears at 1 heeds it, in blocks: 1 to 48. No wall stops it.
    #[serde(default = "a_herd_away")]
    pub reaches: f32,
    /// Who it is about: those that heed it know where that one is, as if they had sensed it. It is then said only
    /// by one that sensed it by itself: an alarm goes no farther than its call.
    #[serde(default)]
    pub about: Option<Who>,
}

/// A call that a creature makes by itself.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    /// Which, one of its `calls`.
    pub call: String,
    /// When it makes it; always without it.
    #[serde(default)]
    pub when: Option<CreatureTest>,
    /// How long between two of them, in seconds: a number, or the least and the most, 0.5 to 3600.
    pub every_s: Between,
}

/// What hearing a call does to a creature.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heeds {
    /// Which, a name among the `calls` of those that make it.
    pub call: String,
    /// From whom: `one_of([..])`, or `group`, those of its own, near or not.
    #[serde(default = "its_group")]
    pub of: Who,
    /// The gauge it moves.
    pub gauge: String,
    /// What the gauge goes up by each time, or down under 0.
    #[serde(deserialize_with = "thousandths")]
    pub adds: i32,
    /// When it does so; always without it.
    #[serde(default)]
    pub when: Option<CreatureTest>,
}

const fn its_group() -> Who {
    Who::Group
}

/// How a creature knows that another, or a player, is there. One way is enough. It knows of the 8 nearest
/// that matter to its file, and forgets one it has not sensed for a while (`remembers_s`).
///
/// ```ron
/// // Hard to come up to, by night as by day, and long to calm down
/// senses: (sees: (range: 24, dark: 1, sneaking: 0.9), hears: 2, asleep: 1, remembers_s: 60, blames_s: 120)
/// ```
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureSenses {
    /// What it sees, no block between; it sees nothing without it, nor while it sleeps.
    #[serde(default)]
    pub sees: Option<Sight>,
    /// How well it hears, 0 to 3. At 1, as far as the body of the other says (`noise`, in a file of `bodies/`): a step at
    /// 8 blocks, a run at 16, a block broken or placed at 24 without it. One that sneaks or stands makes no noise. The
    /// same work in the same place is heard less and less.
    #[serde(default)]
    pub hears: f32,
    /// What a wall leaves of how far it hears, 0 to 1. The calls it heeds go through walls.
    #[serde(default = "half")]
    pub through_walls: f32,
    /// What is left of how well it hears while it sleeps or hides, 0 to 1.
    #[serde(default = "half")]
    pub asleep: f32,
    /// How far it smells, in blocks, through walls: 0 to 48.
    #[serde(default)]
    pub smells: f32,
    /// It looks about it no more often than this, in seconds, 0 to 5: from 4 times a second near a player to once
    /// far from all without it. For small ones that come in numbers; what strikes it or what it hears still wakes it.
    #[serde(default)]
    pub every_s: f32,
    /// How long it remembers where one was that it senses no more, in seconds, 0.1 to 600.
    #[serde(default = "ten_seconds")]
    pub remembers_s: f32,
    /// How long the one that struck it, or that a call it heeds was about, is a `cause` of what it feels, whatever this
    /// file says of its kind, in seconds, 0.1 to 600.
    #[serde(default = "half_a_minute")]
    pub blames_s: f32,
}

impl Default for CreatureSenses {
    /// What `()` says: it senses nothing.
    fn default() -> Self {
        Self {
            sees: None,
            hears: 0.0,
            through_walls: half(),
            asleep: half(),
            smells: 0.0,
            every_s: 0.0,
            remembers_s: ten_seconds(),
            blames_s: half_a_minute(),
        }
    }
}

const fn ten_seconds() -> f32 {
    10.0
}

const fn half_a_minute() -> f32 {
    30.0
}

/// What a creature sees.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sight {
    /// How far, in blocks: 0 to 48.
    pub range: f32,
    /// How wide, in degrees, its front in the middle: above 0, to 360.
    #[serde(default = "all_around")]
    pub angle: f32,
    /// What the dark leaves of `range`, 0 to 1: 1 for one that sees at night as by day.
    #[serde(default = "half")]
    pub dark: f32,
    /// The light, from 0 to 15, in which one is in the dark, and the one from which it is seen from the whole of
    /// `range`; between the two, from a part. `(4, 9)` without it: 4 is the light of the night, unless the sky says
    /// otherwise (`daylight`).
    #[serde(default = "night_to_day")]
    pub lit: (u8, u8),
    /// What is left of `range` for one that sneaks, 0 to 1: 1 for one that nobody comes up to unseen.
    #[serde(default = "half")]
    pub sneaking: f32,
}

const fn night_to_day() -> (u8, u8) {
    (4, 9)
}

const fn half() -> f32 {
    0.5
}

const fn all_around() -> f32 {
    360.0
}

/// Those a file speaks of.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Who {
    /// A player.
    Player,
    /// A creature of one of these kinds: names of creatures, `name` or `pack:name`, or of groups,
    /// `"#pack:name"`.
    OneOf(Vec<String>),
    /// The one it knows that moves this gauge of its own the most, by what it `feels`: who it fears, who it
    /// is drawn to. For a while (`blames_s` of its `senses`), also the one that a call it `heeds` was about, and the one
    /// that struck it, by what that adds to the gauge.
    Cause(String),
    /// The one that leads its group; none when it leads it itself, or is alone.
    Leader,
    /// The nearest of its group.
    Group,
    /// A player it trusts this much at least, above 0, to 100.
    Trusted(#[serde(deserialize_with = "thousandths")] i32),
    /// A player it trusts less than this, above 0, to 100: one it never met is trusted 0.
    Stranger(#[serde(deserialize_with = "thousandths")] i32),
    /// A player who has one of these in hand: items, `pack:name`, or their tags, `"#pack:name"`.
    Holding(Vec<String>),
    /// The one that harmed it last, for as long as it knows where that one is.
    Striker,
    /// The one it came with, or was born of, wherever it is within 48 blocks; none once that one is no more.
    Parent,
    /// The nearest of those that came with it, or were born of it, within 24 blocks.
    Young,
    /// The nearest it may have young with now (`breeds`), within 24 blocks: both are ready, and there is room for one more
    /// among them.
    Mate,
}

/// What those it senses do to one of its gauges, for as long as it senses them.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feeling {
    /// Whom it feels this for: `player`, `trusted(..)`, `stranger(..)`, `holding([..])` or `one_of([..])`. A player whose mode is not `sensed` is
    /// seen and moves nothing.
    pub of: Who,
    /// The gauge it moves.
    pub gauge: String,
    /// From how near, in blocks: 1 to 48. Whole from half of it on, then less and less, nothing at that far.
    pub within: f32,
    /// How much the gauge goes up in a second, or down under 0.
    #[serde(default, deserialize_with = "thousandths")]
    pub each_s: i32,
    /// What the gauge goes up by at once, or down under 0, as it finds out that one is there.
    #[serde(default, deserialize_with = "thousandths")]
    pub at_once: i32,
    /// When it feels so; always without it.
    #[serde(default)]
    pub when: Option<CreatureTest>,
}

/// What a file may ask of the creature it is of.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum CreatureTest {
    /// One of its gauges is at this value or above, or under it.
    Gauge {
        name: String,
        /// It is at this value or above.
        #[serde(default, deserialize_with = "thousandths_or_none")]
        at_least: Option<i32>,
        /// It is under this value.
        #[serde(default, deserialize_with = "thousandths_or_none")]
        under: Option<i32>,
    },
    /// The hour is from this one to that one, 0 to 24; over midnight when the first is the later.
    Hours { from: f32, to: f32 },
    /// It knows where one of these is.
    Knows {
        who: Who,
        /// No farther than this, in blocks; however far without it.
        #[serde(default)]
        within: Option<f32>,
        /// The light where that one is, from 0 to 15, the least and the most, as it last sensed it: who stands by what shines, or in the
        /// dark. In any light without it. One of its group that it does not sense is in none.
        #[serde(default)]
        lit: Option<(u8, u8)>,
    },
    /// It stands on one of these blocks: names, `pack:name`, or tags, `"#pack:name"`.
    On(Vec<String>),
    /// Its body is in a fluid.
    InFluid,
    /// It holds on to a block, by its side or under it.
    HoldsOn,
    /// They are so many in its group at least, itself counted: alone is `not(group_of(2))`.
    GroupOf(u8),
    /// The light where it is, from 0 to 15, is from the least to the most: the night sky gives 4, unless its file says
    /// otherwise (`daylight`).
    Lit {
        #[serde(default)]
        least: u8,
        #[serde(default = "brightest")]
        most: u8,
    },
    /// Something took from it by a harm in the last so many seconds, 0.1 to 3600.
    HarmedWithin(f32),
    /// Its `home` is within so many blocks, 1 to 64.
    HomeWithin(f32),
    /// Nothing is over its head: it is rained on when it rains.
    UnderSky,
    /// The weather is one of these: names of a sky's `weathers`, `pack:name`.
    Weather(Vec<String>),
    /// Every one of these holds.
    All(Vec<CreatureTest>),
    /// One of these holds at least.
    Any(Vec<CreatureTest>),
    /// This does not hold.
    Not(Box<CreatureTest>),
}

const fn brightest() -> u8 {
    game_voxel::light::MAX_LIGHT_LEVEL
}

/// Something a creature may do. Among those it can begin, those of the highest rank are kept, and one is
/// drawn by their weights. It goes to its end, unless one of a higher rank can begin or its `while` no longer
/// holds.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deed {
    /// What it is called, `[a-z0-9_]+`, once in the file.
    pub name: String,
    /// What it does, first.
    #[serde(rename = "do")]
    pub step: Step,
    /// What it does after that, one after the other, 7 at most. One that cannot be done ends the deed. The steps
    /// that name `player` or `one_of` are about the same one from the first of them on, until it is forgotten.
    #[serde(default)]
    pub then: Vec<Step>,
    /// Those of a higher rank go before it, whatever the weights, and cut it short: -100 to 100.
    #[serde(default)]
    pub rank: i8,
    /// How often it is drawn beside the others of its rank: above 0, to 1000. One of 2 comes twice as
    /// often as one of 1.
    #[serde(default = "one")]
    pub weight: f32,
    /// What its weight depends on, 8 at most: each is worth from 0 to 1, and they multiply it. Under a tenth
    /// in all, it is not begun.
    #[serde(default)]
    pub by: Vec<Worth>,
    /// When it may begin; always without it.
    #[serde(default)]
    pub when: Option<CreatureTest>,
    /// What it goes on for only as long as; to its end without it.
    #[serde(default, rename = "while")]
    pub lasts: Option<CreatureTest>,
    /// How long before it may do this again, in seconds: a number, or the least and the most, 0 to 3600.
    #[serde(default)]
    pub again_s: Option<Between>,
    /// It is never drawn: it begins only when a rule of `takes`, or a mod's script (`creatures.request_deed`), asks for it,
    /// whatever `when` and `by` say. One that no rule asks for is `told: true` too.
    #[serde(default)]
    pub asked: bool,
    /// Mods' scripts hear when it begins and how it ends (`creatures.on_deed`).
    #[serde(default)]
    pub told: bool,
}

/// What a deed is worth now, from 0 to 1.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Worth {
    /// 1 when this gauge is at its lowest, 0 at its highest: a need.
    Low(String),
    /// 1 when this gauge is at its highest, 0 at its lowest.
    High(String),
    /// 0 when this gauge is at `zero`, 1 at `one`, whichever is the higher, and evenly between.
    Between {
        gauge: String,
        #[serde(deserialize_with = "thousandths")]
        zero: i32,
        #[serde(deserialize_with = "thousandths")]
        one: i32,
    },
    /// 1 beside the nearest of these that it knows, 0 at this many blocks, 1 to 48, or when it knows of none.
    Near { who: Who, blocks: f32 },
}

/// What a deed does with the creature's body.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Step {
    /// Goes somewhere near, over what its body steps onto or jumps, and stops before a wall, a fluid or a
    /// drop that would harm it. In the air it goes to a dry place under the open, and cannot when it finds none; in a fluid,
    /// to a place of it that nothing stands before, as deep as its `ways.deep` says. With the pace `climb`, up, down or along the
    /// block it holds on to, and from a side to what is over it and back; it cannot when it holds on to none.
    Wander {
        /// How far at most, in blocks: 1 to 64.
        within: f32,
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// Stays where it is.
    Stand {
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
    /// Stays where it is and turns, now and then.
    LookAround {
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
    /// Stays where it is and plays something: the look of the creature says by which clip.
    Act {
        /// What it plays, a name among the `acts` of its look (`assets/creatures/`).
        name: String,
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
    /// Sleeps: it sees nothing, hears less well (`asleep` of its `senses`), and plays the act `sleep`.
    Sleep {
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
    /// Stays where it is and looks at one it knows, its body turned to it. It cannot when it knows of none.
    LookAt {
        who: Who,
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
    /// Goes away from one it knows. It cannot when it knows of none. In the air, it comes down once it is far enough, or
    /// goes where the next step says.
    Flee {
        from: Who,
        /// How far from it is enough, in blocks: 1 to 64.
        to: f32,
        /// How it goes: `run`, unless it says another pace.
        #[serde(default = "run")]
        pace: Pace,
    },
    /// Goes to one it knows, wherever it goes, round what stands in its way. It cannot when it knows of none,
    /// or when there is no way.
    Approach {
        who: Who,
        /// How near is enough, in blocks: 1 to 48.
        stops: f32,
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// Keeps to one it knows, wherever it goes: comes nearer when it is farther than `most`, goes away from it when
    /// it is nearer than `least`, stands between the two. It cannot when it knows of none; it ends when it loses
    /// it.
    Follow {
        who: Who,
        /// How near is too near, in blocks: 0 to 48.
        #[serde(default)]
        least: f32,
        /// How far is too far, in blocks: 1 to 48, and above `least`.
        most: f32,
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// Goes under something that hides the sky, the nearest it finds; done at once if it is under some. It cannot
    /// when there is none, or no way to it.
    ToCover {
        /// How far it looks for some, in blocks: 1 to 32.
        within: f32,
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// Makes one of its `calls`, at once. Nothing is heard of one that comes too soon after another, nor of one
    /// about somebody it did not sense itself.
    Call(String),
    /// Goes onto one of these blocks, the nearest it finds, round what stands in its way; done at once if it
    /// stands on one. It cannot when there is none, or no way to it.
    GoTo {
        /// Names of blocks, `pack:name`, or of tags, `"#pack:name"`. A fluid is one too: into it, with `beside` to
        /// its edge, and with the pace `swim` to its surface from under it.
        blocks: Vec<String>,
        /// How far it looks for one, in blocks: 1 to 32.
        within: f32,
        /// `true`: to the dry ground beside one, in place of onto it, and turned to it once there: a bank, the foot of
        /// something that stands.
        #[serde(default)]
        beside: bool,
        /// It holds on to one there, in place of standing: to its `side`, up from the ground, or `under` it. On foot it goes to the
        /// foot of one and climbs, on its side alone; with the pace `fly`, straight there. Done at once if it holds on to one. It
        /// stays there for as long as what it does next is done in place. For a body that can (`can.cling`).
        #[serde(default)]
        clings: Option<Clings>,
        /// How high above the ground it holds on, in blocks: a number, or the least and the most, 1 to 24; 2 to 6 without
        /// it. No higher than its blocks go.
        #[serde(default)]
        up: Option<Between>,
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// Goes round and round in the air, beside where it was. Its look says whether it glides (`glides`).
    Circle {
        /// How far from the middle it goes round, in blocks: 3 to 32.
        radius: f32,
        /// How high above the ground, in blocks: a number, or the least and the most, 1 to 48.
        high: Between,
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
        /// How it goes: `fly`, unless it says `fly_fast`.
        #[serde(default = "fly")]
        pace: Pace,
    },
    /// Goes back to its `home`; done at once if it is there. It cannot when it has none yet, or no way to it.
    GoHome {
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// To the cell a mod's script gave with the deed (`creatures.request_deed`): it stands in it, or beside it, turned to it,
    /// when it is a solid block. It cannot when the script gave none. Only for a deed that is `asked: true` and `told: true`.
    GoToPlace {
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// Hides where it stands, in the ground or in a hole: nobody senses it, nor strikes it, nor uses anything on it. It sees
    /// nothing, hears less well (`asleep` of its `senses`), and plays the act `hide`.
    Hide {
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
    /// Goes after one it knows, round what stands in its way, and strikes it each time it is near enough, until that one is
    /// dead. It cannot when it knows of none; it fails when it loses it, or when the time is over. Where a kill lies, each
    /// that was after it has done it: a pack eats together. No player is struck where nothing harms, nor by the settings of a
    /// server that wants none.
    Attack {
        who: Who,
        /// How it strikes, one of its `strikes`.
        by: String,
        /// How long at most, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
        /// After how many blows that struck it is over, dead or not: 1 to 32. As many as it takes without it.
        #[serde(default)]
        blows: Option<u8>,
        /// How it goes: `run`, unless it says another pace.
        #[serde(default = "run")]
        pace: Pace,
    },
    /// Adds to one of its gauges, or takes from it under 0, at once.
    Adds {
        gauge: String,
        #[serde(deserialize_with = "thousandths")]
        amount: i32,
    },
    /// Leaves something where it stands, at once: what a table gives, `pack:name`, a file of `crafting/loot/`. In that table, no
    /// `tool` is in hand and `by` is `changed`; an entry of `itself`, or that asks for a `state`, gives nothing. A gauge says
    /// how often it may (`adds`, in the same deed): both are kept, or neither.
    Gives(String),
    /// Goes to the nearest stack that lies on the ground, of one of these, and eats one of it: that one is gone. What it does to
    /// it is for the steps after it to say (`adds`). It cannot when none lies near, or no way leads there; it fails when
    /// another has the last one before it.
    EatItem {
        /// Items, `pack:name`, or their tags, `"#pack:name"`.
        items: Vec<String>,
        /// How far it looks for some, in blocks: 1 to 32.
        within: f32,
        /// How it goes: `walk`, unless it says another pace.
        #[serde(default)]
        pace: Pace,
    },
    /// Has young with its `mate`, at once, as its `breeds` says: it is to be beside it (`approach(who: mate, stops: 1)`
    /// before). It cannot when it has none within 3 blocks. Nothing is born, nor spent, without room for one, where they are
    /// too many, or once the world has as many creatures as it may.
    Breed,
    /// Breaks the blocks that stand against it, those ahead first, at once: what it plays meanwhile is for an `act` before, and it
    /// is turned to them by a `go_to` with `beside`, or by a `look_at`. A block of several cells goes whole. It gives what its file says of one
    /// that is `crushed`, and leaves in its place what it `becomes` on a break; what it held up is not felled with it, as by a player. One that
    /// changed since it was seen stays. It cannot when none is there, and fails where it may not: in an area that is protected, around the spawn
    /// point where nothing harms, what holds stacks or cannot be broken, or on a server where creatures change no block
    /// (`creatures_change_blocks`).
    Breaks {
        /// Names of blocks, `pack:name`, or of tags, `"#pack:name"`.
        blocks: Vec<String>,
        /// How many at most, 1 to 8.
        #[serde(default = "one_shot")]
        most: u8,
    },
    /// Uses a block that stands in its way, as a player would: one that swings or slides out of it. One that it goes by as it is is left so. It cannot and fails as `breaks` does; an area where anyone may use what is there lets it.
    Opens {
        /// Names of blocks, `pack:name`, or of tags, `"#pack:name"`.
        blocks: Vec<String>,
    },
    /// Has others come around it, at once, on dry ground (or in the fluid, for those that live there) and out of sight of the players where there is
    /// such a place: what it plays as it calls them is for an `act` before. They are not kept with the world, belong to nobody and live by their own file:
    /// one that is to hunt with it says so there. Scripts hear each come as `wild`. None comes past the `most` around it, or once the world has as many creatures as it may.
    Brings {
        /// The creature that comes: `name` of this pack, or `pack:name`.
        creature: String,
        /// How many, `(least, most)`, 1 to 8.
        #[serde(default = "alone")]
        count: (u8, u8),
        /// None comes where as many of the kind are within 36 blocks of it already, 1 to 16.
        most: u8,
        /// How far from it they come, in blocks: a number, or the least and the most, 2 to 32.
        #[serde(default = "brings_away")]
        away: Between,
        /// When each goes, as in `world/spawns/`: 48 blocks from every player for 10 seconds without it.
        #[serde(default = "brought_leaves")]
        leaves: SpawnLeaves,
    },
}

const fn alone() -> (u8, u8) {
    (1, 1)
}

const fn brings_away() -> Between {
    Between::new(8.0, 20.0)
}

const fn brought_leaves() -> SpawnLeaves {
    SpawnLeaves {
        beyond: 48.0,
        after_s: 10.0,
    }
}

/// Where a creature holds on to a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clings {
    /// To one of its four sides.
    Side,
    /// Under it.
    Under,
}

/// How a creature goes, and how fast. `fly` and `fly_fast` ask for a body that can fly (`can.fly`): it takes off, goes over
/// what stands in its way and comes down where it goes. One that flies while what it does is not done flying comes down
/// first, on dry ground. `swim` and `swim_fast` ask for a body that can swim (`can.swim`): it goes straight through the fluid
/// it is in, up and down too, over or beside what stands in its way, and never out of it. It cannot when it is in none.
/// They are not for `to_cover`, `circle`, nor `go_to` with `beside` or `clings`. `climb` is for `wander` alone, and asks for a body
/// that holds on to blocks (`can.cling`). One that holds on while what it does is done on the ground comes down first.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    /// At its body's `walk.speed`.
    #[default]
    Walk,
    /// At its body's sprint.
    Run,
    /// In the air, at its body's `fly.speed`.
    Fly,
    /// In the air, at the sprint of its body's `fly`.
    FlyFast,
    /// In a fluid, at its body's share of the speed one swims at in it (`swim.speed`).
    Swim,
    /// In a fluid, at its body's share of the speed one sprints at in it (`swim.sprint`).
    SwimFast,
    /// Over the block it holds on to, at its body's `cling.speed`.
    Climb,
}

impl Pace {
    /// Whether it is in the air.
    #[must_use]
    pub const fn flies(self) -> bool {
        matches!(self, Self::Fly | Self::FlyFast)
    }

    /// Whether it is in a fluid, up and down as well as across.
    #[must_use]
    pub const fn swims(self) -> bool {
        matches!(self, Self::Swim | Self::SwimFast)
    }
}

impl Step {
    /// How it goes, for one that goes somewhere.
    #[must_use]
    pub const fn pace(&self) -> Option<Pace> {
        match self {
            Self::Wander { pace, .. }
            | Self::Flee { pace, .. }
            | Self::Approach { pace, .. }
            | Self::Follow { pace, .. }
            | Self::ToCover { pace, .. }
            | Self::GoTo { pace, .. }
            | Self::Circle { pace, .. }
            | Self::GoHome { pace }
            | Self::GoToPlace { pace }
            | Self::EatItem { pace, .. }
            | Self::Attack { pace, .. } => Some(*pace),
            Self::Stand { .. }
            | Self::LookAround { .. }
            | Self::Act { .. }
            | Self::Sleep { .. }
            | Self::LookAt { .. }
            | Self::Call(_)
            | Self::Hide { .. }
            | Self::Gives(_)
            | Self::Breed
            | Self::Breaks { .. }
            | Self::Opens { .. }
            | Self::Brings { .. }
            | Self::Adds { .. } => None,
        }
    }
}

const fn one() -> f32 {
    1.0
}

const fn run() -> Pace {
    Pace::Run
}

const fn fly() -> Pace {
    Pace::Fly
}

impl Deed {
    /// Its steps, in order.
    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        std::iter::once(&self.step).chain(&self.then)
    }

    /// The step numbered `at`, from 0.
    #[must_use]
    pub fn step(&self, at: usize) -> Option<&Step> {
        match at {
            0 => Some(&self.step),
            _ => self.then.get(at - 1),
        }
    }
}

/// A creature, checked: its names are whole, its tags are the names of their members, and every one of them is
/// that of something the packs have.
#[derive(Clone, PartialEq, Debug)]
pub struct Creature {
    pub body: String,
    /// The gauges of its own, by their whole names.
    pub gauges: PackGauges,
    pub senses: Option<CreatureSenses>,
    pub feels: Vec<Feeling>,
    /// Its `of` has a kind at least.
    pub group: Option<CreatureGroup>,
    pub calls: BTreeMap<String, CreatureCall>,
    pub voice: Vec<Voice>,
    /// `of` is no [`Who::Group`] left: the kinds of its group, by name.
    pub heeds: Vec<Heeds>,
    pub does: Vec<Deed>,
    /// `of` holds items by their whole names, those of the tags too, sorted.
    pub takes: Vec<Takes>,
    pub shows: Vec<Shows>,
    pub ways: CreatureWays,
    /// `harm` is a kind of harm, by its whole name ([`unknown_harms`]), or empty for one that `throws` a projectile, by its
    /// whole name too ([`unknown_projectiles`]).
    pub strikes: BTreeMap<String, CreatureStrike>,
    /// The harm of its `back` is a kind of harm, by its whole name ([`unknown_harms`]).
    pub struck: Option<WhenStruck>,
    /// By their whole names ([`unknown_statuses`]).
    pub statuses: Vec<CreatureStatus>,
    /// `on` holds blocks by their whole names, those of the tags too.
    pub home: Option<CreatureHome>,
    /// `into` is another creature, by its whole name.
    pub grows: Option<Grows>,
    /// `with` holds a kind at least and `young` is one, by their whole names.
    pub breeds: Option<Breeds>,
    pub traits: BTreeMap<String, CreatureTrait>,
    /// The table it gives from as it dies, `pack:name` ([`unknown_tables`]).
    pub gives: Option<String>,
    /// In percent, 100 at most.
    pub resists_push: u8,
    /// In percent, 100 at most, by the whole name of the harm ([`unknown_harms`]).
    pub resists: BTreeMap<String, u8>,
}

impl Creature {
    /// The tables it gives from, each with the field that names it.
    fn tables(&self) -> Vec<(String, &str)> {
        let dies = (self.gives.iter()).map(|table| ("gives".to_owned(), table.as_str()));
        let used = (self.takes.iter()).filter_map(|rule| {
            Some((format!("takes.{}.gives", rule.name), rule.gives.as_deref()?))
        });
        let done = self.does.iter().flat_map(|deed| {
            deed.steps().filter_map(|step| match step {
                Step::Gives(table) => Some((format!("does.{}", deed.name), table.as_str())),
                _ => None,
            })
        });
        dies.chain(used).chain(done).collect()
    }
}

/// What `creatures` give from that is no table of `loot`, which is read after them.
#[must_use]
pub fn unknown_tables(creatures: &PackCreatures, loot: &PackLoot) -> Vec<ContentError> {
    let given = (creatures.iter()).flat_map(|(name, creature)| {
        let tables = creature.tables().into_iter();
        tables.map(move |(at, table)| (name, at, table))
    });
    given
        .filter(|(_, _, table)| !loot.tables.contains_key(*table))
        .map(|(name, at, table)| ContentError::Creature {
            at: format!("creature `{name}`"),
            message: format!(
                "`{at}`: no loaded pack has the table `{table}`, or its file only changes those of others and is none"
            ),
        })
        .collect()
}

/// What `creatures` strike with, or resist, that is no kind of harm of `harms`, which may be read after them.
#[must_use]
pub fn unknown_harms(creatures: &PackCreatures, harms: &PackHarms) -> Vec<ContentError> {
    let mut unknown = Vec::new();
    for (name, creature) in creatures.iter() {
        let strikes = (creature.strikes.iter())
            .filter(|(_, says)| says.throws.is_none())
            .map(|(strike, says)| (format!("strikes.{strike}.harm"), &says.harm));
        let resists = (creature.resists.keys()).map(|harm| ("resists".to_owned(), harm));
        let back = (creature.struck.iter().flat_map(|struck| &struck.back))
            .map(|back| ("struck.back.harm".to_owned(), &back.harm));
        for (at, harm) in strikes.chain(resists).chain(back) {
            if harms.get(harm).is_none() {
                unknown.push(ContentError::Creature {
                    at: format!("creature `{name}`"),
                    message: format!("`{at}`: no loaded pack has the harm `{harm}`"),
                });
            }
        }
    }
    unknown
}

/// What `creatures` have by themselves that is no status of `statuses`, or one that would not last from one thought to the next.
#[must_use]
pub fn unknown_statuses(creatures: &PackCreatures, statuses: &PackStatuses) -> Vec<ContentError> {
    let given = (creatures.iter())
        .flat_map(|(name, creature)| (creature.statuses.iter()).map(move |has| (name, has)));
    given
        .filter_map(|(name, CreatureStatus { status, .. })| {
            let wrong = match statuses.0.get(status) {
                None => format!("no loaded pack has the status `{status}`"),
                Some(rules) if rules.lasts_s.is_none_or(|ms| ms < LEAST_OF_A_STATUS_MS) => {
                    format!("`{status}` is given again as long as `when` holds: its `lasts_s` is 2 at least")
                }
                Some(_) => return None,
            };
            Some(ContentError::Creature {
                at: format!("creature `{name}`"),
                message: format!("`statuses`: {wrong}"),
            })
        })
        .collect()
}

/// How much farther than the `reach` of a strike what it throws must get, in blocks: to the middle of who it is thrown at, and up.
const THROWN_PAST: f32 = 2.0;

/// What `creatures` throw that is no projectile of `flights`, or that does not get as far as they throw it from.
#[must_use]
pub fn unknown_projectiles(creatures: &PackCreatures, flights: &FlightTable) -> Vec<ContentError> {
    let thrown = creatures.iter().flat_map(|(name, creature)| {
        (creature.strikes.iter()).filter_map(move |(strike, says)| {
            Some((name, strike, says.reach, says.throws.as_ref()?))
        })
    });
    let wrong = |strike: &str, reach: f32, throws: &CreatureThrows| {
        let projectile = &throws.projectile;
        let known = flights.number(projectile);
        let Some((_, flight)) = known.and_then(|number| flights.get(number)) else {
            return Some(format!(
                "`strikes.{strike}.throws.projectile`: no loaded pack has the projectile `{projectile}`"
            ));
        };
        let goes = flight.goes(u32::try_from(throws.speed).unwrap_or(0));
        (goes < reach + THROWN_PAST).then(|| {
            format!(
                "`strikes.{strike}.reach` is {reach}: thrown at this speed, `{projectile}` gets {goes:.1} blocks away at most, and must get {THROWN_PAST} past it"
            )
        })
    };
    thrown
        .filter_map(|(name, strike, reach, throws)| {
            Some(ContentError::Creature {
                at: format!("creature `{name}`"),
                message: wrong(strike, reach, throws)?,
            })
        })
        .collect()
}

/// The creatures of a set of packs, by name (`pack:name`), and where they come from.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PackCreatures {
    creatures: BTreeMap<String, Creature>,
    spawns: BTreeMap<String, SpawnFile>,
    /// The creatures of each group of `tags/creatures/`, both by their whole names.
    tags: BTreeMap<String, BTreeSet<String>>,
}

impl PackCreatures {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Creature> {
        self.creatures.get(name)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Creature)> {
        (self.creatures.iter()).map(|(name, creature)| (name.as_str(), creature))
    }

    /// The groups the creature `name` is in, by their whole names.
    pub fn tags_of<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        (self.tags.iter())
            .filter(move |(_, members)| members.contains(name))
            .map(|(tag, _)| tag.as_str())
    }

    /// The `world/spawns/` files, by name (`pack:name`): what they name is there, by its whole name.
    pub fn spawns(&self) -> impl ExactSizeIterator<Item = (&str, &SpawnFile)> {
        (self.spawns.iter()).map(|(name, spawn)| (name.as_str(), spawn))
    }
}

impl FromIterator<(String, Creature)> for PackCreatures {
    fn from_iter<I: IntoIterator<Item = (String, Creature)>>(creatures: I) -> Self {
        Self {
            creatures: creatures.into_iter().collect(),
            ..Self::default()
        }
    }
}
