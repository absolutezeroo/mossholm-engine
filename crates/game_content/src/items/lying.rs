//! The `lies` section of an item file (ADR 0091): what becomes of the item's stacks when they lie in the
//! world. The server's alone: neither in the content hash nor sent.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

/// The seconds a `lasts` may say.
pub const LIES_S: RangeInclusive<u32> = 1..=86_400;
/// The most harms one item may survive.
pub const MAX_SURVIVED: usize = 32;

/// ```ron
/// // content/mymod/items/anchor.ron: never goes by itself, and `mymod:burn` does nothing to it
/// (lies: (lasts: Forever, survives: ["mymod:burn"]))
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
