//! Projectiles (ADR 0106): what a thing is while it flies. `projectiles/<name>.ron` ([`ProjectileRules`]) says its way,
//! which both sides compute ([`Flight`], in the content hash), and what it does where it ends, the server's alone.

mod load;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use game_voxel::{
    BlockId, BlockRegistry, SUB_BLOCK_UNITS,
    registry::{MAX_BLOCK_NAME_LEN, is_valid_name},
};
use serde::{Deserialize, Serialize};

use crate::bodies::units::blocks;
use crate::gauges::{may_name, thousandths, thousandths_or_none};
use crate::pack::PackManifest;
use crate::statuses::MAX_STATUS_MS;

pub(crate) use load::{LoadedProjectiles, ProjectilePack, load_projectiles};

/// The most projectiles one set of packs has.
pub const MAX_PROJECTILES: usize = 1024;
/// The most bytes one file may have, checked before it is parsed.
pub const MAX_PROJECTILE_FILE_BYTES: usize = 16 * 1024;
/// How large one is, in 1/4096 of a block: a twentieth of a block to a whole one.
pub const FLIGHT_SIZE: RangeInclusive<i32> = SUB_BLOCK_UNITS / 20..=SUB_BLOCK_UNITS;
/// How large one is whose file does not say: a tenth of a block.
const SIZE: i32 = SUB_BLOCK_UNITS / 10;
/// The most one weighs, in percent of a player.
pub const MAX_FLIGHT_GRAVITY: u16 = 300;
/// The most of its speed one loses in a tick, in percent.
pub const MAX_DRAG: u8 = 50;
/// How long one may fly, in milliseconds.
pub const FLIGHT_MS: RangeInclusive<u32> = 100..=60_000;
/// The most times one bounces.
pub const MAX_BOUNCES: u8 = 16;
/// The most names its `through` lists.
pub const MAX_THROUGH: usize = 64;
/// The most types of blocks one goes through.
pub const MAX_THROUGH_BLOCKS: usize = 8_192;
/// The most bodies one goes through.
pub const MAX_BODIES_THROUGH: u8 = 16;
/// The most one takes from a gauge, in thousandths.
const MAX_AMOUNT: i32 = 1_000_000;
/// The fastest one pushes who it strikes, in thousandths of a block a second.
const MAX_PUSH: i32 = 20_000;
/// The furthest its end is felt, in 1/4096 of a block.
pub const MAX_AROUND: i32 = 8 * SUB_BLOCK_UNITS;
/// The most statuses one end gives.
pub const MAX_GIVEN_STATUSES: usize = 16;

/// What both sides know of a projectile: its way.
///
/// Postcard writes it in the registry snapshot: the order of the fields is part of the format.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Flight {
    /// Its weight, in percent of a player's.
    pub gravity: u16,
    /// The share of its speed the air takes in a tick, in percent.
    pub drag: u8,
    /// The side of its box, in 1/4096 of a block.
    pub size: i32,
    pub lasts_ms: u32,
    /// Against a block, how often and how strongly it is thrown back before it ends.
    pub bounces: Option<Bounces>,
    /// The blocks that do not stop it, by type name, sorted.
    pub through: Vec<String>,
    /// The item it is drawn as when what flies is none.
    pub shows: Option<String>,
}

/// For how long a creature aims one at most, in seconds: what gets there later is not aimed high enough.
pub const MAX_AIMED_S: u32 = 10;
/// The steps of a flight in a second, those of the simulation.
const STEPS_A_SECOND: u32 = 30;

impl Flight {
    /// How far it goes at most in the time it lasts and is aimed for, in blocks, when it leaves at `speed` thousandths of a block
    /// a second: the air slows it until it hardly moves.
    pub(crate) fn goes(&self, speed: u32) -> f32 {
        let steps = (self.lasts_ms / 1000 * STEPS_A_SECOND
            + self.lasts_ms % 1000 * STEPS_A_SECOND / 1000)
            .min(MAX_AIMED_S * STEPS_A_SECOND);
        let kept = 1.0 - f32::from(self.drag.min(100)) / 100.0;
        let mut pace = speed as f32 / 1000.0 / STEPS_A_SECOND as f32;
        let mut far = 0.0;
        for _ in 0..steps {
            pace *= kept;
            far += pace;
        }
        far
    }
}

/// How a projectile is thrown back by blocks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
pub struct Bounces {
    /// The share of its speed it keeps, in percent, 1 to 100.
    pub percent: u8,
    /// How often, 1 to 16; after that it ends as one that `falls`.
    pub times: u8,
}

impl Flight {
    /// Why it cannot be, whoever made it: a pack's file or a server's snapshot.
    fn problem(&self) -> Option<String> {
        if self.gravity > MAX_FLIGHT_GRAVITY {
            return Some(format!("`gravity` is from 0 to {MAX_FLIGHT_GRAVITY}"));
        }
        if self.drag > MAX_DRAG {
            return Some(format!("`drag` is from 0 to {MAX_DRAG}"));
        }
        if !FLIGHT_SIZE.contains(&self.size) {
            return Some("`size` is from 0.05 to 1".to_owned());
        }
        if !FLIGHT_MS.contains(&self.lasts_ms) {
            return Some("`lasts_s` is from 0.1 to 60".to_owned());
        }
        let bounds = |bounces: Bounces| {
            !(1..=100).contains(&bounces.percent) || !(1..=MAX_BOUNCES).contains(&bounces.times)
        };
        if self.bounces.is_some_and(bounds) {
            return Some(format!(
                "`bounces` keeps 1 to 100 percent, 1 to {MAX_BOUNCES} times"
            ));
        }
        if self.through.len() > MAX_THROUGH_BLOCKS
            || !self.through.is_sorted_by(|one, next| one < next)
            || self.through.iter().any(|name| !is_valid_name(name))
        {
            return Some("`through`: too many blocks, or names out of order".to_owned());
        }
        let shown = self.shows.as_ref();
        (shown.is_some_and(|name| !is_valid_name(name) || name.len() > MAX_BLOCK_NAME_LEN))
            .then(|| "`shows` is no name of an item, `pack:name`".to_owned())
    }

    /// Whether it flies through the block `id`.
    #[must_use]
    pub fn goes_through(&self, registry: &BlockRegistry, id: BlockId) -> bool {
        if self.through.is_empty() {
            return false;
        }
        let name = (registry.block_type(id)).and_then(|block| registry.type_name(block));
        name.is_some_and(|name| {
            let found = self.through.binary_search_by(|one| one.as_str().cmp(name));
            found.is_ok()
        })
    }
}

/// The projectiles of a set of packs, in name order: each named by its place, the same for a server and its clients.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FlightTable(Vec<(String, Flight)>);

impl FlightTable {
    /// These, checked: in name order with no name twice, each within its bounds.
    pub fn new(flights: Vec<(String, Flight)>) -> Result<Self, String> {
        if flights.len() > MAX_PROJECTILES {
            let count = flights.len();
            return Err(format!("{count} projectiles, at most {MAX_PROJECTILES}"));
        }
        if !flights.is_sorted_by(|(one, _), (next, _)| one < next) {
            return Err("the projectiles are out of name order".to_owned());
        }
        for (name, flight) in &flights {
            if !is_valid_name(name) || name.len() > MAX_BLOCK_NAME_LEN {
                return Err(format!("`{name}` is no name of a projectile, `pack:name`"));
            }
            if let Some(problem) = flight.problem() {
                return Err(format!("projectile `{name}`: {problem}"));
            }
        }
        Ok(Self(flights))
    }

    /// Each with its name, in number order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Flight)> {
        self.0.iter().map(|(name, flight)| (name.as_str(), flight))
    }

    #[must_use]
    pub fn get(&self, number: u16) -> Option<(&str, &Flight)> {
        let (name, flight) = self.0.get(usize::from(number))?;
        Some((name, flight))
    }

    /// The number of the projectile `name`.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<u16> {
        let found = self.0.binary_search_by(|(one, _)| one.as_str().cmp(name));
        u16::try_from(found.ok()?).ok()
    }
}

/// `projectiles/<name>.ron`: what a thing is while it flies. An item flies as its `projectile` says; what it does to
/// who holds it, and what it wears, are the item's own.
///
/// ```ron
/// // content/mymod/projectiles/dart.ron
/// (
///     gravity: 100,
///     drag: 1,
///     strikes: (harm: "mymod:blow", amount: 6, push: 3),
///     on_block: stays,
///     on_body: gone,
///     at_block: (sound: "mymod:thud"),
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectileRules {
    /// Its weight, in percent of a player's, 0 to 300; 100 without this. 0: it goes straight ahead.
    #[serde(default = "hundred")]
    pub gravity: u16,
    /// The share of its speed the air takes from it in a tick, a thirtieth of a second, in percent, 0 to 50; 1 without
    /// this. A fluid slows it by its own rules instead, and carries it.
    #[serde(default = "one")]
    pub drag: u8,
    /// How large it is, in blocks, 0.05 to 1; 0.1 without this.
    #[serde(default, deserialize_with = "blocks")]
    pub size: Option<i32>,
    /// How long it flies at most, in seconds, 0.1 to 60; 60 without this. Then it ends as in the air: a stack that may be
    /// picked up again falls, anything else is gone.
    #[serde(default = "minute", deserialize_with = "thousandths")]
    pub lasts_s: i32,
    /// The blocks that do not stop it, `pack:name` or `#pack:name` for those of a tag, up to 64 names. What a body
    /// walks through stops nothing either.
    #[serde(default)]
    pub through: Vec<String>,
    /// The item, by full name, that it is drawn as when what flies is none: what a script or a spell launches. Without
    /// this, such a one is not drawn, but for the particles of the looks of its name.
    #[serde(default)]
    pub shows: Option<String>,
    /// What it does to a body it meets. Without this, it harms nobody, and still ends on one as `on_body` says.
    #[serde(default)]
    pub strikes: Option<StruckRules>,
    /// What becomes of it against a block: `gone` (without this), `falls`, `stays` stuck there until that block is no
    /// more, or `bounces(percent: 60, times: 3)`.
    #[serde(default)]
    pub on_block: OnBlock,
    /// What becomes of it on a body: `gone` (without this), `falls`, or `goes_through(3)`: as many bodies, 1 to 16, each
    /// struck once, `gone` on the next.
    #[serde(default)]
    pub on_body: OnBody,
    /// What it does besides where it ends against a block, each time it bounces included.
    #[serde(default)]
    pub at_block: ImpactRules,
    /// What it does besides on each body it strikes.
    #[serde(default)]
    pub at_body: ImpactRules,
}

const fn hundred() -> u16 {
    100
}

const fn one() -> u8 {
    1
}

const fn minute() -> i32 {
    60_000
}

/// What a projectile does to who it strikes.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StruckRules {
    /// The kind of harm it does, `pack:name`, a file of `rules/harms/`.
    pub harm: String,
    /// How much it takes when it was thrown with all its power, in the units of the gauge of its harm, above 0, up to
    /// 1000. Drawn half, it takes half.
    #[serde(deserialize_with = "thousandths")]
    pub amount: i32,
    /// How fast it pushes away who it strikes, in blocks a second, up to 20; not at all without this.
    #[serde(default, deserialize_with = "thousandths")]
    pub push: i32,
}

/// What becomes of a projectile against a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnBlock {
    /// It is no more.
    #[default]
    Gone,
    /// It lies there, as a stack thrown down.
    Falls,
    /// It stays stuck there until that block is no more, then falls.
    Stays,
    /// It is thrown back `times` times, 1 to 16, keeping `percent` of its speed, 1 to 100; then it falls.
    Bounces { percent: u8, times: u8 },
}

/// What becomes of a projectile on a body.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnBody {
    /// It is no more.
    #[default]
    Gone,
    /// It lies at its feet.
    Falls,
    /// It goes on through as many bodies.
    GoesThrough(u8),
}

/// What the end of a flight does besides.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImpactRules {
    /// The particles seen there, `pack:name`, a file of `assets/particles/`.
    #[serde(default)]
    pub particles: Option<String>,
    /// The sound heard there, `pack:name`, a file of `assets/sounds/`.
    #[serde(default)]
    pub sound: Option<String>,
    /// The statuses given to who it struck, up to 16. Only in `at_body`.
    #[serde(default)]
    pub gives: Vec<GivenAtEnd>,
    /// What is felt all around.
    #[serde(default)]
    pub around: Option<AroundRules>,
}

/// A status that the end of a flight gives.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenAtEnd {
    /// Its name, `pack:name`, a file of `rules/statuses/`.
    pub status: String,
    /// How long it lasts then, in seconds; as long as its own file says without this.
    #[serde(default, deserialize_with = "thousandths_or_none")]
    pub lasts_s: Option<i32>,
}

/// What the bodies around the end of a flight feel, who it struck included. No block is changed: a script does that.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AroundRules {
    /// How far, in blocks, up to 8, from there to the nearest of a body with no block between.
    #[serde(deserialize_with = "blocks")]
    pub within: Option<i32>,
    /// The harm they take: all of `amount` there, less as they are further, nothing at `within`.
    #[serde(default)]
    pub strikes: Option<StruckRules>,
    /// The statuses given to the players among them, up to 16.
    #[serde(default)]
    pub gives: Vec<GivenAtEnd>,
}

impl ProjectileRules {
    /// What both sides know of it, `through` being the blocks its own names.
    fn told(&self, through: Vec<String>) -> Flight {
        Flight {
            gravity: self.gravity,
            drag: self.drag,
            size: self.size.unwrap_or(SIZE),
            // Under 0, it is refused as too short.
            lasts_ms: u32::try_from(self.lasts_s).unwrap_or(0),
            bounces: match self.on_block {
                OnBlock::Bounces { percent, times } => Some(Bounces { percent, times }),
                OnBlock::Gone | OnBlock::Falls | OnBlock::Stays => None,
            },
            through,
            shows: self.shows.clone(),
        }
    }

    /// Whether the stack that flies as it may be picked up again: some end of it leaves it there. One that is `gone`
    /// at every end is no more once it is thrown.
    #[must_use]
    pub fn leaves_it(&self) -> bool {
        self.on_block != OnBlock::Gone || self.on_body == OnBody::Falls
    }

    /// Everything it does where it ends, with the name of the field that says so.
    fn impacts(&self) -> [(&'static str, &ImpactRules); 2] {
        [("at_block", &self.at_block), ("at_body", &self.at_body)]
    }

    /// The harms it does, on who it meets and around.
    fn harms(&self) -> impl Iterator<Item = &StruckRules> {
        let around = self.impacts().into_iter();
        let around = around.filter_map(|(_, impact)| impact.around.as_ref()?.strikes.as_ref());
        self.strikes.iter().chain(around)
    }

    fn given(&self) -> impl Iterator<Item = &GivenAtEnd> {
        self.impacts().into_iter().flat_map(|(_, impact)| {
            let around = impact.around.iter().flat_map(|around| &around.gives);
            impact.gives.iter().chain(around)
        })
    }

    /// What a file of `pack` says that cannot be, besides [`Flight::problem`] and what it goes through.
    fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        for strikes in self.harms() {
            found.extend(may_name(pack, "harm", &strikes.harm).err());
            if !(1..=MAX_AMOUNT).contains(&strikes.amount) {
                found.push("`amount` is above 0, up to 1000".to_owned());
            }
            if !(0..=MAX_PUSH).contains(&strikes.push) {
                found.push("`push` is from 0 to 20".to_owned());
            }
        }
        for given in self.given() {
            let status = &given.status;
            found.extend(may_name(pack, "status", status).err());
            if (given.lasts_s).is_some_and(|lasts| !(1..=MAX_STATUS_MS).contains(&lasts)) {
                let most = MAX_STATUS_MS / 1000;
                found.push(format!("`{status}`: `lasts_s` is from 0.001 to {most}"));
            }
        }
        if let OnBody::GoesThrough(most) = self.on_body
            && !(1..=MAX_BODIES_THROUGH).contains(&most)
        {
            found.push(format!(
                "`on_body`: it goes through 1 to {MAX_BODIES_THROUGH} bodies"
            ));
        }
        for (field, impact) in self.impacts() {
            for (what, name) in [("particles", &impact.particles), ("sound", &impact.sound)] {
                let name = name.as_deref().map(|name| may_name(pack, what, name));
                found.extend(name.and_then(Result::err));
            }
            let around = impact.around.as_ref();
            let far =
                |around: &AroundRules| !(1..=MAX_AROUND).contains(&around.within.unwrap_or(0));
            if around.is_some_and(far) {
                found.push(format!("`{field}`: `within` is above 0, up to 8"));
            }
            let lists = [Some(&impact.gives), around.map(|around| &around.gives)];
            if (lists.into_iter().flatten()).any(|gives| gives.len() > MAX_GIVEN_STATUSES) {
                found.push(format!(
                    "`{field}` gives more than {MAX_GIVEN_STATUSES} statuses"
                ));
            }
        }
        if !self.at_block.gives.is_empty() {
            found.push("`at_block` strikes nobody to give a status to: see `around`".to_owned());
        }
        if let Some(item) = &self.shows {
            found.extend(may_name(pack, "item", item).err());
        }
        found
    }
}

/// What the projectiles of a set of packs do, by name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackProjectiles(BTreeMap<String, ProjectileRules>);

impl PackProjectiles {
    /// These, unchecked.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(projectiles: impl IntoIterator<Item = (String, ProjectileRules)>) -> Self {
        Self(projectiles.into_iter().collect())
    }

    /// Each with its name, sorted by it: in the order of the [`FlightTable`].
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &ProjectileRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ProjectileRules> {
        self.0.get(name)
    }

    /// The harms and statuses they name that are not there, each with its projectile: asked once those are read.
    pub(crate) fn unknown_names(
        &self,
        is_harm: impl Fn(&str) -> bool,
        is_status: impl Fn(&str) -> bool,
    ) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for (name, rules) in &self.0 {
            for StruckRules { harm, .. } in rules.harms().filter(|one| !is_harm(&one.harm)) {
                let message = format!("no loaded pack has the harm `{harm}`");
                found.push((name.clone(), message));
            }
            for GivenAtEnd { status, .. } in rules.given().filter(|one| !is_status(&one.status)) {
                let message = format!("no loaded pack has the status `{status}`");
                found.push((name.clone(), message));
            }
        }
        found
    }
}
