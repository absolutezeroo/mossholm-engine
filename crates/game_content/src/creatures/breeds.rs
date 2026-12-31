//! How creatures have young, and what the young has of the two it was born of (`breeds` and `traits` of
//! `creatures/<name>.ron`, ADR 0102).

use std::ops::RangeInclusive;

use serde::Deserialize;

use super::{CreatureTest, TakesGauge};

/// The most traits of a creature (`game_persistence::MAX_CREATURE_TRAITS`).
pub const MAX_TRAITS: usize = 8;
/// The most bytes of the name of a trait (`game_persistence::MAX_TRAIT_NAME_LEN`).
pub const MAX_TRAIT_NAME_BYTES: usize = 32;
/// What a trait may multiply by, in thousandths.
pub const TRAIT_RANGE: RangeInclusive<i32> = 100..=4000;
/// How many are born at once.
pub const BORN_RANGE: RangeInclusive<u8> = 1..=8;
/// Among how many of them none is born any more, and how far these are counted, in blocks.
pub const BREEDS_MOST_RANGE: RangeInclusive<u8> = 2..=64;
pub const BREEDS_WITHIN_RANGE: RangeInclusive<f32> = 4.0..=48.0;

/// With whom a creature has young, and what it takes. Two of them are ready when the `when` of each holds, each by its own
/// file; one that does the step `breed` beside the other then has them.
///
/// ```ron
/// breeds: (
///     with: ["other_walker"],
///     when: all([gauge(name: "ease", at_least: 60), gauge(name: "hunger", at_least: 40)]),
///     gauges: [(gauge: "ease", by: -100)],
///     young: "small_walker",
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breeds {
    /// The kinds of the other: names of creatures, `name` or `pack:name`, or of groups, `"#pack:name"`. Its own alone
    /// without it. One of them at least must have a `breeds` that names it back; one that has all of this of the creature it is
    /// `based_on` has no young until one does.
    #[serde(default)]
    pub with: Vec<String>,
    /// When it is ready; always without it.
    #[serde(default)]
    pub when: Option<CreatureTest>,
    /// What each birth does to its gauges, 1 to 8: what `when` asks for is best spent here, or it is ready again at once. The
    /// other pays what its own file says.
    pub gauges: Vec<TakesGauge>,
    /// The creature that is born, `name` or `pack:name`: of its own kind without it. The file of the one that does the step
    /// says it.
    #[serde(default)]
    pub young: Option<String>,
    /// How many are born at once, the least and the most, 1 to 8.
    #[serde(default = "a_single_one")]
    pub count: (u8, u8),
    /// None is born where so many of its kind, of those it breeds with and of their young are together already, 2 to 64.
    #[serde(default = "a_dozen")]
    pub most: u8,
    /// How far around it these are counted, in blocks: 4 to 48.
    #[serde(default = "a_pen_away")]
    pub within: f32,
}

const fn a_single_one() -> (u8, u8) {
    (1, 1)
}

const fn a_dozen() -> u8 {
    12
}

const fn a_pen_away() -> f32 {
    12.0
}

/// Something that differs from one creature of a kind to another, for all of its life: a number that multiplies what it
/// `moves`. One that was born has the middle of what its parents have, more or less (`strays`); any other has one of its own,
/// drawn between the two.
///
/// ```ron
/// traits: {
///     "timid": (from: 0.7, to: 1.4, moves: feels("fear")),
///     "giving": (from: 0.6, to: 1.8, moves: gives),
/// }
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureTrait {
    /// The least, 0.1 to 4: 1 changes nothing.
    #[serde(deserialize_with = "crate::gauges::thousandths")]
    pub from: i32,
    /// The most, 0.1 to 4, above `from`.
    #[serde(deserialize_with = "crate::gauges::thousandths")]
    pub to: i32,
    /// How far from the middle of its parents one that is born may be, on either side: a part of the way from `from` to `to`,
    /// 0 to 1. A tenth without it. The more, the sooner a flock is made better, or worse.
    #[serde(default = "a_tenth", deserialize_with = "crate::gauges::thousandths")]
    pub strays: i32,
    pub moves: TraitMoves,
}

const fn a_tenth() -> i32 {
    100
}

impl CreatureTrait {
    /// `strays`, in thousandths of what it multiplies by.
    #[must_use]
    pub fn may_stray(&self) -> i32 {
        let most = i64::from(self.to.saturating_sub(self.from)) * i64::from(self.strays) / 1000;
        i32::try_from(most).unwrap_or(0)
    }
}

/// What a trait multiplies.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum TraitMoves {
    /// What it `feels`, and the calls it `heeds`, do to this gauge of its own.
    Feels(String),
    /// How fast this gauge of its own goes by itself, by its `changes`: up or down. Those that are a harm go as they do.
    Needs(String),
    /// How much its rules and its deeds give, of whatever they `gives`: one of each thing at least. What it leaves as it dies
    /// stays as it is.
    Gives,
    /// Nothing of its own: it only hands it on to its young.
    Nothing,
}
