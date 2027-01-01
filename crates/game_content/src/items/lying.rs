//! The `lies` section of an item file (ADR 0091): what becomes of the item's stacks when they lie in the
//! world. The server's alone, neither in the content hash nor sent, but for its `motion`: the clients draw the way
//! of each stack with the server's function, so [`super::ItemType`] holds it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use game_voxel::SUB_BLOCK_UNITS;
use game_voxel::motion::{LyingMotion, MAX_LYING_BOUNCE, MAX_LYING_OUT, MAX_LYING_SHARE};
use game_voxel::registry::is_valid_name;
use serde::Deserialize;

use crate::bodies::units::blocks;

/// The seconds a `lasts` may say.
pub const LIES_S: RangeInclusive<u32> = 1..=86_400;
/// The most harms one item may survive.
pub const MAX_SURVIVED: usize = 32;
/// How long nobody picks up a stack that has just come to the ground, in milliseconds, when its item does not
/// say.
pub const TAKEN_AFTER_MS: u32 = 500;
/// How much longer who threw it waits, in milliseconds, when its item does not say.
pub const THROWER_WAITS_MS: u32 = 1500;
/// How far around the box of a player it is picked up, in 1/4096 of a block, when its item does not say.
pub const TAKEN_WITHIN: i32 = SUB_BLOCK_UNITS;
/// The furthest an item may say. The server looks that far around each player at every tick.
pub const MAX_TAKEN_WITHIN: i32 = 4 * SUB_BLOCK_UNITS;

/// How far around one that comes to rest another like it is joined, in 1/4096 of a block, when its item does not say.
pub const JOINS_WITHIN: i32 = SUB_BLOCK_UNITS / 2;
/// The furthest an item may say.
pub const MAX_JOINS_WITHIN: i32 = 2 * SUB_BLOCK_UNITS;

/// ```ron
/// // content/mymod/items/anchor.ron: never goes by itself, and `mymod:burn` does nothing to it
/// (lies: (lasts: Forever, survives: ["mymod:burn"]))
///
/// // content/mymod/items/spark.ron: whoever walks near has it at once, but for who threw it
/// (lies: (taken_after_s: 0, thrower_waits_s: 5, taken_within: 2.5))
///
/// // content/mymod/items/seal.ron: lies there for a player, never for a block
/// (lies: (gathered: false))
///
/// // content/mymod/items/down.ron: drifts to the ground, and stays high in a fluid
/// (lies: (motion: (gravity: 15, floats: 80), joins_within: 1.5))
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LyingRules {
    /// How long a stack lies there before it goes: `S(600)`, 1 to 86400 seconds, or `Forever`; what the
    /// server's settings say (`lying_lifetime_s`) without.
    #[serde(default)]
    pub lasts: Option<LiesFor>,
    /// The harms, `pack:name`, by which no block destroys it, nor by one that is a kind of these.
    #[serde(default)]
    pub survives: BTreeSet<String>,
    /// How long a stack that was thrown or given lies there before anybody, a block that gathers included,
    /// picks it up, in seconds, 0 to 60; 0.5 without. One read again from the save, as the world opens or its chunk
    /// comes back, has no wait left.
    #[serde(default, deserialize_with = "crate::seconds::wait_or_none")]
    pub taken_after_s: Option<u32>,
    /// How much longer than the others who threw it waits to have it back, in seconds, 0 to 60; 1.5 without. Nothing of it
    /// is saved either: once read again, the stack is anybody's.
    #[serde(default, deserialize_with = "crate::seconds::wait_or_none")]
    pub thrower_waits_s: Option<u32>,
    /// How far around its body a player picks it up, in blocks, 0 to 4; 1 without. Half as far above and
    /// below. Past the 1 block (half of one above and below), only when nothing solid is on the way to it from the middle
    /// of that body.
    #[serde(default, deserialize_with = "blocks")]
    pub taken_within: Option<i32>,
    /// Whether the blocks that gather what lies pick it up: `true` without. Players do all the same. A script says otherwise of
    /// one stack (`ground.set_gathered`).
    #[serde(default)]
    pub gathered: Option<bool>,
    /// How near one like it is, both at rest, for the two to become one, in blocks, 0 (never) to 2; 0.5 without. Past
    /// that, only with nothing solid between the two. Looked at once, as a stack comes to rest. Where a part of the world holds too many stacks, those alike join from
    /// anywhere in it.
    #[serde(default, deserialize_with = "blocks")]
    pub joins_within: Option<i32>,
    /// How it moves until it rests.
    #[serde(default)]
    pub motion: MotionRules,
}

/// How a stack moves in the world. Whatever it says, the stack comes to rest in the end.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionRules {
    /// Its weight, in percent of the ordinary, 0 to 400; 100 without. Under 100 it also falls slower; under 7 the air
    /// holds it up.
    #[serde(default)]
    pub gravity: Option<u16>,
    /// How much of it is out of the fluid it floats in, in percent, 0 to 80; 25 without.
    #[serde(default)]
    pub floats: Option<u8>,
    /// Whether it goes to the bottom of a fluid instead of floating.
    #[serde(default)]
    pub sinks: bool,
    /// The part of its speed it keeps as it meets a floor or a wall, in percent, 0 to 90; none without. That of the floor
    /// is added.
    #[serde(default)]
    pub bounce: u8,
    /// How long it slides on a floor, in percent of the ordinary, 0 to 400: at 200 it loses its speed half as fast. 100
    /// without.
    #[serde(default)]
    pub slides: Option<u16>,
}

impl MotionRules {
    /// What the server and the clients move it by.
    pub(super) fn told(&self) -> LyingMotion {
        let ordinary = LyingMotion::DEFAULT;
        LyingMotion {
            gravity: self.gravity.unwrap_or(ordinary.gravity),
            floats: (!self.sinks)
                .then(|| self.floats.or(ordinary.floats))
                .flatten(),
            bounce: self.bounce,
            slides: self.slides.unwrap_or(ordinary.slides),
        }
    }

    fn problem(&self) -> Option<String> {
        if self.sinks && self.floats.is_some() {
            return Some("`motion`: it `floats` or it `sinks`, not both".to_owned());
        }
        (!self.told().is_valid()).then(|| {
            format!(
                "`motion`: `gravity` and `slides` are 0 to {MAX_LYING_SHARE} percent, `floats` 0 to \
                 {MAX_LYING_OUT}, `bounce` 0 to {MAX_LYING_BOUNCE}"
            )
        })
    }
}

/// How long a stack lies in the world.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum LiesFor {
    /// That many seconds, of those a player is near.
    S(u32),
    Forever,
}

impl LyingRules {
    /// What is wrong with it by itself; the harms it names are looked for once they are read
    /// ([`crate::pack_rules::load_harms`]).
    pub(super) fn problem(&self) -> Option<String> {
        if let Some(LiesFor::S(seconds)) = self.lasts
            && !LIES_S.contains(&seconds)
        {
            let (min, max) = LIES_S.into_inner();
            return Some(format!("`lasts: S({seconds})`, expected {min} to {max}"));
        }
        // The two times, in milliseconds once read, are held to theirs by their reader.
        if let Some(within) = self.taken_within
            && !(0..=MAX_TAKEN_WITHIN).contains(&within)
        {
            let unit = f64::from(SUB_BLOCK_UNITS);
            let (within, most) = (f64::from(within) / unit, MAX_TAKEN_WITHIN / SUB_BLOCK_UNITS);
            return Some(format!("`taken_within: {within}`, expected 0 to {most}"));
        }
        if let Some(within) = self.joins_within
            && !(0..=MAX_JOINS_WITHIN).contains(&within)
        {
            let within = f64::from(within) / f64::from(SUB_BLOCK_UNITS);
            let most = MAX_JOINS_WITHIN / SUB_BLOCK_UNITS;
            return Some(format!("`joins_within: {within}`, expected 0 to {most}"));
        }
        if let Some(problem) = self.motion.problem() {
            return Some(problem);
        }
        if self.survives.len() > MAX_SURVIVED {
            let count = self.survives.len();
            return Some(format!("survives {count} harms, at most {MAX_SURVIVED}"));
        }
        let wrong = self.survives.iter().find(|harm| !is_valid_name(harm))?;
        Some(format!("`{wrong}` is no name of a harm, `pack:name`"))
    }
}

/// The `lies` of the items that have one, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LyingItems(pub(super) BTreeMap<String, LyingRules>);

impl LyingItems {
    /// Those `rules`, checked by nothing: for the tests of who reads them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(rules: impl IntoIterator<Item = (String, LyingRules)>) -> Self {
        Self(rules.into_iter().collect())
    }

    /// Each with its item's name, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &LyingRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }
}
