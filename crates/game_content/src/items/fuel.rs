//! The `fuel` section of an item file (ADR 0092): how long one of it burns in a block that works. The
//! server's alone: neither in the content hash nor sent.

use std::collections::BTreeMap;

use serde::Deserialize;

/// ```ron
/// // content/mymod/items/ember.ron: burns for a minute and a half, and leaves its cup
/// (fuel: (burns_s: 90, leaves: "mymod:cup"))
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FuelRules {
    /// The seconds one of it burns, 0.05 to 86400.
    #[serde(rename = "burns_s", deserialize_with = "crate::seconds::seconds")]
    pub burns_ms: u32,
    /// The item it leaves as it is lit, `pack:name`: what held it.
    #[serde(default)]
    pub leaves: Option<String>,
}

/// The `fuel` of the items that burn, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FuelItems(pub(super) BTreeMap<String, FuelRules>);

impl FuelItems {
    /// Those `rules`, checked by nothing: for the tests of who reads them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(rules: impl IntoIterator<Item = (String, FuelRules)>) -> Self {
        Self(rules.into_iter().collect())
    }

    /// Each with its item's name, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &FuelRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }
}
