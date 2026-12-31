//! The `drawn`, `throws` and `projectile` of an item file (ADR 0105): a use that is held to gather power, what leaves
//! the hand as it is let go, and what the item is while it flies.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use game_voxel::ItemTypeId;
use serde::{Deserialize, Serialize};

use super::MAX_GIVEN;
use crate::gauges::{may_name, thousandths};
use crate::pack::PackManifest;

/// The longest a drawing takes to its full power, in milliseconds.
pub const MAX_DRAWN_MS: u32 = 60_000;
/// How fast one is thrown at full power, in thousandths of a block a second.
pub const THROW_SPEED: RangeInclusive<u32> = 1_000..=100_000;
/// The furthest one goes astray, in thousandths of a degree.
pub const MAX_SPREAD: u32 = 45_000;

/// What both sides know of an item that is drawn.
///
/// Postcard writes it in the registry snapshot: the order of the fields is part of the format.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Drawn {
    /// Let go before this, it does nothing; in milliseconds.
    pub least_ms: u32,
    /// From when it has all its power.
    pub full_ms: u32,
}

/// What both sides know of an item that throws.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Throws {
    /// The items it takes one of, sorted; none: it is thrown itself. Known once the packs' tags of items are read.
    pub takes: Vec<ItemTypeId>,
    /// At full power, in thousandths of a block a second.
    pub speed: u32,
}

impl Drawn {
    /// Why it cannot be, whoever made it: a pack's file or a server's snapshot.
    pub(super) fn problem(self) -> Option<String> {
        let sound = self.least_ms <= self.full_ms && (1..=MAX_DRAWN_MS).contains(&self.full_ms);
        (!sound).then(|| "`full_s` is above 0, up to 60, and no less than `least_s`".to_owned())
    }

    /// The power of one let go `after` milliseconds, in percent; `None`: too soon to do anything.
    #[must_use]
    pub fn power(self, after: u32) -> Option<u8> {
        if after < self.least_ms {
            return None;
        }
        if after >= self.full_ms {
            return Some(100);
        }
        // Under `full_ms`, which is above `least_ms` then; one at least, as it does something.
        let (gone, whole) = (after - self.least_ms, self.full_ms - self.least_ms);
        let percent = u64::from(gone) * 100 / u64::from(whole.max(1));
        Some(u8::try_from(percent.clamp(1, 100)).unwrap_or(100))
    }
}

impl Throws {
    pub(super) fn problem(&self) -> Option<String> {
        if !THROW_SPEED.contains(&self.speed) {
            return Some("`speed` is from 1 to 100".to_owned());
        }
        let sorted = self.takes.is_sorted_by(|one, next| one < next);
        (!sorted).then(|| "what it takes is out of order".to_owned())
    }

    /// Whether it is thrown itself.
    #[must_use]
    pub fn itself(&self) -> bool {
        self.takes.is_empty()
    }

    /// Whether it takes one of `item`.
    #[must_use]
    pub fn takes(&self, item: ItemTypeId) -> bool {
        self.takes.binary_search(&item).is_ok()
    }
}

/// The `drawn` section of an item file: its use is held, and does something as it is let go. Alone, only scripts hear of
/// that (`items.on_released`), with its power; its `gives` may also make a shield of it.
///
/// ```ron
/// // content/mymod/items/sling.ron
/// (
///     durability: (max: 120),
///     drawn: (least_s: 0.2, full_s: 1, gives: ["mymod:aiming"]),
///     throws: (takes: "#mymod:pebbles", speed: 40, spread: 1),
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawnRules {
    /// Let go before this many seconds, nothing happens; 0.2 without this.
    #[serde(default = "least", deserialize_with = "thousandths")]
    pub least_s: i32,
    /// From when it has all its power, in seconds, up to 60: from `least_s` to there it goes from 1 to 100 percent.
    #[serde(deserialize_with = "thousandths")]
    pub full_s: i32,
    /// The statuses its player has for as long as it is held, `pack:name`, up to 4: files of `rules/statuses/` without a
    /// `lasts_s`, as those of `held`.
    #[serde(default)]
    pub gives: Vec<String>,
}

const fn least() -> i32 {
    200
}

/// The `throws` section of an item file: as its use is let go, or at once when it is not `drawn`, something flies.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThrowsRules {
    /// The item it takes one of and throws, `pack:name`, or `#pack:name` for those of a tag, each with its own `projectile`;
    /// without this, it is thrown itself. The first its player carries: beside the hand first, then in the order of the
    /// slots, then what is in the worn items whose `holds` says `supplies`. Without any, nothing begins.
    #[serde(default)]
    pub takes: Option<String>,
    /// How fast, in blocks a second, 1 to 100, at full power: half drawn, half of it.
    #[serde(deserialize_with = "thousandths")]
    pub speed: i32,
    /// How far it may go astray, in degrees, up to 45; nowhere without this.
    #[serde(default, deserialize_with = "thousandths")]
    pub spread: i32,
}

impl DrawnRules {
    pub(super) fn told(&self) -> Drawn {
        // Under 0, a time is refused as out of its range.
        let ms = |time: i32| u32::try_from(time).unwrap_or(u32::MAX);
        Drawn {
            least_ms: ms(self.least_s),
            full_ms: ms(self.full_s),
        }
    }

    pub(super) fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        if self.gives.len() > MAX_GIVEN {
            found.push(format!("`gives` more than {MAX_GIVEN} statuses"));
        }
        for status in &self.gives {
            found.extend(may_name(pack, "status", status).err());
        }
        found
    }
}

impl ThrowsRules {
    /// What both sides know of it, but for what it takes.
    pub(super) fn told(&self) -> Throws {
        Throws {
            takes: Vec::new(),
            speed: u32::try_from(self.speed).unwrap_or(0),
        }
    }

    pub(super) fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        if let Some(name) = &self.takes {
            let (what, name) = match name.strip_prefix('#') {
                Some(tag) => ("tag", tag),
                None => ("item", name.as_str()),
            };
            found.extend(may_name(pack, what, name).err());
        }
        if !u32::try_from(self.spread).is_ok_and(|spread| spread <= MAX_SPREAD) {
            found.push("`spread` is from 0 to 45".to_owned());
        }
        found
    }
}

/// What the items of a set of packs throw and fly as, by the item's name: the server's part.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ThrownItems {
    pub(super) throws: BTreeMap<String, ThrowsRules>,
    pub(super) projectile: BTreeMap<String, String>,
}

impl ThrownItems {
    /// The items that throw, by name.
    pub fn throws(&self) -> impl Iterator<Item = (&str, &ThrowsRules)> {
        self.throws
            .iter()
            .map(|(name, rules)| (name.as_str(), rules))
    }

    /// The projectile that the item `name` flies as.
    #[must_use]
    pub fn projectile_of(&self, name: &str) -> Option<&str> {
        self.projectile.get(name).map(String::as_str)
    }

    /// Each item that flies, with its projectile.
    pub fn projectiles(&self) -> impl Iterator<Item = (&str, &str)> {
        (self.projectile.iter()).map(|(item, name)| (item.as_str(), name.as_str()))
    }
}
