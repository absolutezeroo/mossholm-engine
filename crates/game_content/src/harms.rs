//! Harms (ADR 0086): the kinds of harm a player may take. `rules/harms/<name>.ron` ([`HarmRules`]) is the
//! harm `pack:name`: the gauge it takes from, whether a fall does it, and the words of a death by it.
//!
//! The server's alone: neither in the content hash nor sent. Read after the packs are loaded, so that
//! every name is checked in one place ([`load_harms`](crate::pack_rules::load_harms)): the gauge a harm
//! takes from, and the harm a gauge's change, a block's `hurts`, `destroys_items` or rule, a fluid's
//! `contact` or an item's `lies` names.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::gauges::thousandths;

/// The most harms a set of packs may have.
pub const MAX_HARMS: usize = 256;
/// The most bytes one harm file may have, checked before it is parsed.
pub const MAX_HARM_FILE_BYTES: usize = 16 * 1024;
/// The most blocks a fall may go before it harms.
pub const MAX_FREE_BLOCKS: u16 = 512;

/// Contents of a `rules/harms/<name>.ron` file.
///
/// ```ron
/// // content/mymod/rules/harms/fall.ron: a fall of 5 blocks takes 2
/// (
///     takes_from: "mymod:life",
///     fall: (free_blocks: 3, each_block: 1),
///     words: "mymod.death.fall",
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarmRules {
    /// The gauge it takes from, `pack:name`: this pack's, or one it depends on.
    pub takes_from: String,
    /// The harm a fall does; without it, none. A fluid that `resets_fall`, what is climbed and
    /// flight end a fall without harm, and so does a block that sends the body back up.
    #[serde(default)]
    pub fall: Option<FallHarm>,
    /// The harm this one is a kind of, `pack:name`: what a status resists of that one, it resists of
    /// this one too.
    #[serde(default)]
    pub kind_of: Option<String>,
    /// The status it gives to who it takes from, `pack:name`, a file of `rules/statuses/`.
    #[serde(default)]
    pub gives: Option<String>,
    /// What a player reads once it dies of it: the key of a text of the pack's `assets/lang/`.
    /// Without it, the game's own words.
    #[serde(default)]
    pub words: Option<String>,
}

/// The harm of a fall, by how high it was from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FallHarm {
    /// How many blocks a player falls without harm, 512 at most.
    pub free_blocks: u16,
    /// How much each whole block past them takes.
    #[serde(deserialize_with = "thousandths")]
    pub each_block: i32,
}

/// The harms of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackHarms(pub(crate) BTreeMap<String, HarmRules>);

impl PackHarms {
    /// Each with its name, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &HarmRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    /// The one of that full name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&HarmRules> {
        self.0.get(name)
    }
}
