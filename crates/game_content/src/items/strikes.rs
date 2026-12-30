//! The `strikes` of an item: how its player strikes others with it (ADR 0101). A weapon is a chain of blows, one
//! after the other. Both sides know how far, how wide and how fast they go, by which a press strikes or mines and
//! the arm moves; what they do to who is struck is the server's alone, neither hashed nor sent.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use game_voxel::SUB_BLOCK_UNITS;
use serde::{Deserialize, Serialize};

use crate::bodies::units::blocks;
use crate::gauges::{may_name, thousandths};
use crate::pack::PackManifest;

/// The most blows one chain has.
pub const MAX_BLOWS: usize = 8;
/// How far one strikes, in 1/4096 of a block: a half to eight blocks.
pub const STRIKE_REACH: RangeInclusive<i32> = SUB_BLOCK_UNITS / 2..=8 * SUB_BLOCK_UNITS;
/// The widest arc, in degrees: all around.
pub const MAX_ARC: u16 = 360;
/// The time from one blow to the next, in milliseconds.
pub const BLOW_MS: RangeInclusive<u32> = 100..=10_000;
/// How long a chain may wait for its next blow, in milliseconds.
pub const MAX_CHAIN_MS: u32 = 10_000;
/// The most one blow strikes at once.
pub const MAX_STRUCK: u8 = 16;
/// The most one blow takes, in thousandths.
const MAX_AMOUNT: i32 = 1_000_000;
/// The fastest one blow pushes, in thousandths of a block a second.
pub const MAX_PUSH: u16 = 20_000;

/// What both sides know of how an item strikes.
///
/// Postcard writes it in the registry snapshot: the order of the fields is part of the format.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Strikes {
    /// In 1/4096 of a block, from the eyes.
    pub reach: i32,
    /// How long after a blow the next of the chain may still follow it, in milliseconds.
    pub chain_ms: u32,
    /// One at least.
    pub blows: Vec<StrikeBlow>,
}

/// What both sides know of one blow.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
pub struct StrikeBlow {
    /// In degrees, from one side to the other; 0: only what is aimed at.
    pub arc: u16,
    /// Before the next one may begin, in milliseconds.
    pub every_ms: u32,
    /// From the press to when it strikes, in milliseconds: no more than `every_ms`.
    pub lands_ms: u32,
}

impl Strikes {
    /// Why it cannot be, whoever made it: a pack's file or a server's snapshot.
    pub(super) fn problem(&self) -> Option<String> {
        if !STRIKE_REACH.contains(&self.reach) {
            return Some("`reach` is from 0.5 to 8 blocks".to_owned());
        }
        if self.chain_ms > MAX_CHAIN_MS {
            return Some("`chain_s` is from 0 to 10".to_owned());
        }
        let count = self.blows.len();
        if !(1..=MAX_BLOWS).contains(&count) {
            return Some(format!("{count} `blows`, expected 1 to {MAX_BLOWS}"));
        }
        for (number, blow) in (1..).zip(&self.blows) {
            let wrong = if blow.arc > MAX_ARC {
                "`arc` is from 0 to 360 degrees"
            } else if !BLOW_MS.contains(&blow.every_ms) {
                "`every_s` is from 0.1 to 10"
            } else if blow.lands_ms > blow.every_ms {
                "`lands_s` is from 0 to its `every_s`"
            } else {
                continue;
            };
            return Some(format!("blow {number}: {wrong}"));
        }
        None
    }
}

/// The `strikes` section of an item's file, or the whole of `hand.ron`, which a game pack alone has: how a bare hand
/// strikes, and whatever has no `strikes` of its own, a worn-out weapon included. Without that file they strike nobody.
///
/// ```ron
/// // content/mymod/items/blade.ron: two quick blows, then a wide one that pushes
/// (
///     durability: (max: 200),
///     strikes: (harm: "mymod:blow", blows: [
///         (amount: 4, every_s: 0.5, arc: 60),
///         (amount: 4, every_s: 0.5, arc: 60),
///         (amount: 6, every_s: 0.9, lands_s: 0.25, arc: 120, push: 5, most: 3),
///     ]),
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrikesRules {
    /// The kind of harm it does, `pack:name`, a file of `rules/harms/`: which gauge it takes from, what resists it.
    pub harm: String,
    /// How far from the eyes it strikes, in blocks, 0.5 to 8; 3 without this.
    #[serde(default, deserialize_with = "blocks")]
    pub reach: Option<i32>,
    /// How long after a blow the next one of `blows` may still be begun, in seconds, up to 10, counted from
    /// when it may; past it, the first comes again. 0.6 without this.
    #[serde(default = "chain", deserialize_with = "thousandths")]
    pub chain_s: i32,
    /// Its blows, 1 to 8, one after the other, the first again after the last. The button held down goes on
    /// striking. The hand that changes what it holds begins again.
    pub blows: Vec<BlowRules>,
}

fn chain() -> i32 {
    600
}

/// One blow of the chain.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlowRules {
    /// How much it takes, in the units of the gauge of its harm, above 0.
    #[serde(deserialize_with = "thousandths")]
    pub amount: i32,
    /// The time before the next blow may begin, in seconds, 0.1 to 10.
    #[serde(deserialize_with = "thousandths")]
    pub every_s: i32,
    /// The time from the press to when it strikes, in seconds, up to its `every_s`; 0.15 without this. The arm's
    /// clip is played so that it touches then.
    #[serde(default = "lands", deserialize_with = "thousandths")]
    pub lands_s: i32,
    /// How wide it goes, in degrees from one side to the other, up to 360; without this, only what is aimed at
    /// is struck. Who is aimed at comes first, then the nearest.
    #[serde(default)]
    pub arc: u16,
    /// How many it strikes at once, 1 to 16; 1 without this.
    #[serde(default = "one")]
    pub most: u8,
    /// How fast it pushes away who it strikes, in blocks a second, up to 20, and a little off the ground; not at all
    /// without this. What the creature struck `resists_push`, or the statuses of the player struck, is taken off.
    #[serde(default, deserialize_with = "thousandths")]
    pub push: i32,
}

fn lands() -> i32 {
    150
}

fn one() -> u8 {
    1
}

impl StrikesRules {
    /// What both sides know of it. Under 0, a time is refused as out of its range.
    pub(crate) fn told(&self) -> Strikes {
        let ms = |time: i32| u32::try_from(time).unwrap_or(u32::MAX);
        Strikes {
            reach: self.reach.unwrap_or(3 * SUB_BLOCK_UNITS),
            chain_ms: ms(self.chain_s),
            blows: (self.blows.iter())
                .map(|blow| StrikeBlow {
                    arc: blow.arc,
                    every_ms: ms(blow.every_s),
                    lands_ms: ms(blow.lands_s),
                })
                .collect(),
        }
    }

    /// What an item of `pack` says that cannot be, besides [`Strikes::problem`].
    pub(super) fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        found.extend(may_name(pack, "harm", &self.harm).err());
        for (number, blow) in (1..).zip(&self.blows) {
            if !(1..=MAX_AMOUNT).contains(&blow.amount) {
                found.push(format!("blow {number}: `amount` is above 0, up to 1000"));
            }
            if !(1..=MAX_STRUCK).contains(&blow.most) {
                found.push(format!("blow {number}: `most` is from 1 to {MAX_STRUCK}"));
            }
            if !(0..=i32::from(MAX_PUSH)).contains(&blow.push) {
                found.push(format!("blow {number}: `push` is from 0 to 20"));
            }
        }
        found
    }
}

/// How the items of a set of packs strike, by the item's name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StrikingItems {
    pub(super) items: BTreeMap<String, StrikesRules>,
    /// The bare hand (`hand.ron`).
    pub(crate) hand: Option<StrikesRules>,
}

impl StrikingItems {
    /// Each with the name of its item, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &StrikesRules)> {
        self.items
            .iter()
            .map(|(name, rules)| (name.as_str(), rules))
    }

    /// The bare hand, and all that does not strike by itself.
    #[must_use]
    pub fn hand(&self) -> Option<&StrikesRules> {
        self.hand.as_ref()
    }
}
