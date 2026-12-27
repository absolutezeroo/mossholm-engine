//! The `cooldown` of an item: what its player waits for before they use it again, or anything of its group. The
//! time is the player's, not the stack's (`game_server::session`), and both sides know the rule.

use std::ops::RangeInclusive;

use game_voxel::registry::{MAX_BLOCK_NAME_LEN, is_valid_name};
use serde::Deserialize;

use crate::gauges::thousandths;

/// How long one may last, in milliseconds.
pub const COOLDOWN_MS: RangeInclusive<u32> = 50..=3_600_000;

/// What both sides know of an item's cooldown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cooldown {
    /// In milliseconds, within [`COOLDOWN_MS`].
    pub lasts_ms: u32,
    /// What it shares its cooldown with, `pack:name`: the item's own name for one that shares it with nothing.
    pub group: String,
}

impl Cooldown {
    /// Why it cannot be, whoever made it: a pack's file or a server's snapshot.
    pub(super) fn problem(&self) -> Option<String> {
        if !COOLDOWN_MS.contains(&self.lasts_ms) {
            return Some("`lasts_s` is from 0.05 to 3600".to_owned());
        }
        let group = &self.group;
        (!is_valid_name(group) || group.len() > MAX_BLOCK_NAME_LEN)
            .then(|| format!("`{group}` is no name of a group, `pack:name`"))
    }
}

/// The `cooldown` section of an item's file.
///
/// ```ron
/// // content/mymod/items/horn.ron: any horn sounded makes them all wait
/// (stack: (max: 1), cooldown: (lasts_s: 30, group: "mymod:horns"))
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CooldownRules {
    /// How long its player waits after a use before the next one, in seconds, from 0.05 to 3600.
    #[serde(deserialize_with = "thousandths")]
    pub lasts_s: i32,
    /// The items of the same group wait together, whichever was used, each for its own `lasts_s`. A name of
    /// yours, `pack:name`, that no file declares; without it, the item waits alone.
    #[serde(default)]
    pub group: Option<String>,
}

impl CooldownRules {
    /// What both sides know of it, for the item `name`.
    pub(super) fn told(self, name: &str) -> Cooldown {
        Cooldown {
            // Under 0, it is refused as too short.
            lasts_ms: u32::try_from(self.lasts_s).unwrap_or(0),
            group: self.group.unwrap_or_else(|| name.to_owned()),
        }
    }
}
