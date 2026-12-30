//! What an item does for whoever wears it, `worn`: the slot it goes in (`crate::worn`) and the statuses it gives
//! for as long as it is there (ADR 0086). Read by the server alone, and neither hashed nor sent: a client is
//! told what lies in its slots, and is answered when it puts something where it does not go.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::MAX_GIVEN;
use crate::gauges::may_name;
use crate::pack::PackManifest;

/// The `worn` section of an item file.
///
/// ```ron
/// // content/mymod/items/warm_wrap.ron: worn in a slot `mymod:neck`, put on by its use too
/// (stack: (max: 1), worn: (slot: "mymod:neck", gives: ["mymod:warm"], by_use: true))
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WornRules {
    /// The slot it goes in, `pack:name` (a file of `player/worn_slots/`), one of it at a time. It goes in no other.
    pub slot: String,
    /// The statuses, `pack:name`, whoever wears it has for as long: 8 at most, each without `lasts_s` and
    /// moving no gauge at `once`. One worn out gives none. They are not saved. What is worn and held alone
    /// decides of them: nothing else gives one, and what takes one off is undone at once.
    #[serde(default)]
    pub gives: Vec<String>,
    /// Whether its use puts it on, in exchange for what is there. One that is `consumed`, that `places` a block
    /// or that `pours` has another use.
    #[serde(default)]
    pub by_use: bool,
}

impl WornRules {
    /// What an item of `pack` says that cannot be.
    pub(super) fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        found.extend(may_name(pack, "slot to wear things in", &self.slot).err());
        if self.gives.len() > MAX_GIVEN {
            found.push(format!(
                "{} statuses, at most {MAX_GIVEN}",
                self.gives.len()
            ));
        }
        let mut seen = BTreeSet::new();
        for status in &self.gives {
            found.extend(may_name(pack, "status", status).err());
            if !seen.insert(status) {
                found.push(format!("`{status}` twice"));
            }
        }
        found
    }
}
