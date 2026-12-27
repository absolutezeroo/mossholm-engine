//! The `pours` section of an item file (ADR 0047, amendment of 2026-12-27): the fluid one of it holds. What takes
//! that fluid is the item it names as `empty`, which says nothing itself.

use std::collections::BTreeMap;

use serde::Deserialize;

/// ```ron
/// // content/mymod/items/jar_of_oil.ron: poured, it leaves its jar; a jar used on a source of oil is one again
/// (pours: (fluid: "mymod:oil", empty: "mymod:jar"))
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoursRules {
    /// The fluid, a block with a `fluid`, `pack:name`: a whole source of it is taken and poured.
    pub fluid: String,
    /// The item it is without its fluid, `pack:name`.
    pub empty: String,
    /// The sound heard where the fluid was taken, `pack:name`, a file of `assets/sounds/`.
    #[serde(default)]
    pub taken_sound: Option<String>,
    /// The sound heard where it is poured.
    #[serde(default)]
    pub poured_sound: Option<String>,
}

/// The `pours` of the items that hold a fluid, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PouringItems(pub(super) BTreeMap<String, PoursRules>);

impl PouringItems {
    /// Each with its item's name, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &PoursRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }
}
