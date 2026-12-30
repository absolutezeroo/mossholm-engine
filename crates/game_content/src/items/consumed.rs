//! Items that are consumed (ADR 0086): who holds their use long enough loses one, and what the item's
//! file says is done to the player at once. The effects ([`ConsumedRules`]) are the server's alone; a
//! client knows how long it takes and when it may begin ([`Consumed`]).

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

use crate::blocks::LoadedPacks;
use crate::gauges::{MAX_GAUGE_NAME_BYTES, MAX_GAUGE_VALUE, thousandths, thousandths_or_none};
use crate::harms::PackHarms;
use crate::pack::PackManifest;
use crate::statuses::MAX_STATUS_MS;

/// How long consuming an item may take, in milliseconds.
pub const CONSUMED_MS: RangeInclusive<u32> = 100..=60_000;
/// The most entries of each list of a `consumed` section.
pub const MAX_CONSUMED_ENTRIES: usize = 16;

/// What both sides know of an item that is consumed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Consumed {
    /// In milliseconds, within [`CONSUMED_MS`].
    pub takes_ms: u32,
    /// The gauges that must be under a value for it to begin, in thousandths, sorted by name.
    pub while_under: Vec<(String, i32)>,
}

impl Consumed {
    /// Why it cannot be, whoever made it: a pack's file or a server's snapshot.
    pub(super) fn problem(&self) -> Option<String> {
        if !CONSUMED_MS.contains(&self.takes_ms) {
            return Some("`takes_s` is from 0.1 to 60".to_owned());
        }
        if self.while_under.len() > MAX_CONSUMED_ENTRIES {
            return Some(format!(
                "a `while_under` of more than {MAX_CONSUMED_ENTRIES}"
            ));
        }
        let mut before: Option<&str> = None;
        for (gauge, value) in &self.while_under {
            if !is_valid_name(gauge) || gauge.len() > MAX_GAUGE_NAME_BYTES {
                return Some(format!("`{gauge}` is no name of a gauge, `pack:name`"));
            }
            if before.is_some_and(|before| before >= gauge.as_str()) {
                return Some(format!(
                    "`while_under` names `{gauge}` twice, or out of order"
                ));
            }
            if value.unsigned_abs() > MAX_GAUGE_VALUE.unsigned_abs() {
                return Some(format!("`{gauge}`: a value no gauge has"));
            }
            before = Some(gauge);
        }
        None
    }
}

/// The `consumed` section of an item's file.
///
/// ```ron
/// // content/mymod/items/broth.ron
/// (
///     stack: (max: 16),
///     consumed: (
///         takes_s: 1.6,
///         while_under: [(gauge: "mymod:calm", value: 19)],
///         gauges: [(gauge: "mymod:calm", by: 5)],
///         gives: [(status: "mymod:warmth", lasts_s: 20, chance: 50)],
///         leaves: "mymod:bowl",
///     ),
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsumedRules {
    /// How long its use must be held, in seconds, from 0.1 to 60.
    #[serde(deserialize_with = "thousandths")]
    pub takes_s: i32,
    /// It can only begin while every one of these gauges is under its value, and not full if a status brought
    /// its highest value lower: without this, at any time.
    #[serde(default)]
    pub while_under: Vec<ConsumedUnder>,
    /// What it adds to gauges, or takes from them, at once.
    #[serde(default)]
    pub gauges: Vec<ConsumedGauge>,
    /// The statuses it gives.
    #[serde(default)]
    pub gives: Vec<ConsumedStatus>,
    /// The statuses it ends, by name; before it gives any.
    #[serde(default)]
    pub ends: Vec<String>,
    /// Whether it ends every status its player has; before it gives any.
    #[serde(default)]
    pub ends_all: bool,
    /// The item, by full name, that its player gets for each one gone; of an item that wears, at its last
    /// use. Without room for it, nothing is consumed.
    #[serde(default)]
    pub leaves: Option<String>,
}

/// A gauge that must be under a value.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsumedUnder {
    /// Its name, `pack:name`: this pack's, or one it depends on.
    pub gauge: String,
    /// The value it must be under.
    #[serde(deserialize_with = "thousandths")]
    pub value: i32,
}

/// What a consumed item does to a gauge.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsumedGauge {
    /// Its name, `pack:name`: this pack's, or one it depends on.
    pub gauge: String,
    /// How much the gauge goes up, or down under 0.
    #[serde(deserialize_with = "thousandths")]
    pub by: i32,
    /// The kind of harm it is when the gauge goes down, `pack:name`, a file of `rules/harms/` that takes from
    /// this gauge: what may be resisted, and what is said of a death by it.
    #[serde(default)]
    pub harm: Option<String>,
}

/// A status that a consumed item gives.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsumedStatus {
    /// Its name, `pack:name`: this pack's, or one it depends on.
    pub status: String,
    /// How long it lasts then, in seconds; as long as its own file says without this.
    #[serde(default, deserialize_with = "thousandths_or_none")]
    pub lasts_s: Option<i32>,
    /// How often it is given, in percent, from 1 to 100; each time without this.
    #[serde(default = "always")]
    pub chance: u8,
}

const fn always() -> u8 {
    100
}

impl ConsumedRules {
    /// What a client knows of it.
    pub(super) fn told(&self) -> Consumed {
        let mut while_under: Vec<(String, i32)> = (self.while_under.iter())
            .map(|under| (under.gauge.clone(), under.value))
            .collect();
        while_under.sort();
        Consumed {
            // Under 0, it is refused as too short.
            takes_ms: u32::try_from(self.takes_s).unwrap_or(0),
            while_under,
        }
    }

    /// What it says that cannot be, by itself or as a file of `pack`; [`Consumed::problem`] is asked
    /// apart.
    pub(super) fn problems(&self, pack: &PackManifest) -> Vec<String> {
        let mut found = Vec::new();
        for (list, count) in [
            ("gauges", self.gauges.len()),
            ("gives", self.gives.len()),
            ("ends", self.ends.len()),
        ] {
            if count > MAX_CONSUMED_ENTRIES {
                found.push(format!("{count} `{list}`, at most {MAX_CONSUMED_ENTRIES}"));
            }
        }
        for moved in &self.gauges {
            let gauge = &moved.gauge;
            if moved.by == 0 {
                found.push(format!("`{gauge}`: a `by` of 0 does nothing"));
            }
            if moved.harm.is_some() && moved.by >= 0 {
                found.push(format!(
                    "`{gauge}`: a `harm` is for what goes down, under 0"
                ));
            }
        }
        for given in &self.gives {
            let status = &given.status;
            if (given.lasts_s).is_some_and(|lasts| !(1..=MAX_STATUS_MS).contains(&lasts)) {
                let most = MAX_STATUS_MS / 1000;
                found.push(format!("`{status}`: `lasts_s` is from 0.001 to {most}"));
            }
            if !(1..=100).contains(&given.chance) {
                let chance = given.chance;
                found.push(format!(
                    "`{status}`: a `chance` of {chance}, expected 1 to 100"
                ));
            }
        }
        let gauges = (self.while_under.iter().map(|under| &under.gauge))
            .chain(self.gauges.iter().map(|moved| &moved.gauge))
            .map(|name| ("gauge", name));
        let statuses = (self.gives.iter().map(|given| &given.status))
            .chain(&self.ends)
            .map(|name| ("status", name));
        let harms = (self.gauges.iter())
            .filter_map(|moved| moved.harm.as_ref())
            .map(|name| ("harm", name));
        let leaves = self.leaves.iter().map(|name| ("item", name));
        for (what, name) in gauges.chain(statuses).chain(harms).chain(leaves) {
            found.extend(unreachable(pack, what, name));
        }
        found
    }
}

/// Why `pack` may not name `name`, a `what`: it is neither its own nor of a pack it depends on.
fn unreachable(pack: &PackManifest, what: &str, name: &str) -> Option<String> {
    let namespace = (name.split_once(':'))
        .filter(|_| is_valid_name(name))
        .map(|(namespace, _)| namespace);
    let Some(namespace) = namespace else {
        return Some(format!("`{name}` is no name of a {what}, `pack:name`"));
    };
    let reached = namespace == pack.id || pack.depends.iter().any(|dep| dep.id == namespace);
    (!reached).then(|| {
        let id = &pack.id;
        format!("{what} `{name}`: pack `{id}` does not depend on `{namespace}`")
    })
}

/// What the items of a set of packs do as they are consumed, by the item's name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ConsumedItems(pub(super) BTreeMap<String, ConsumedRules>);

impl ConsumedItems {
    /// Each with the name of its item, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &ConsumedRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    /// The gauges, harms and statuses they name that are not there, each with its item: asked once those
    /// are read. `known`: whether a status is one.
    pub(crate) fn unknown_names(
        &self,
        loaded: &LoadedPacks,
        harms: &PackHarms,
        known: impl Fn(&str) -> bool,
    ) -> Vec<(String, String)> {
        let mut found = Vec::new();
        let has_gauge = |name: &str| loaded.gauges.iter().any(|(gauge, _)| gauge == name);
        for (item, rules) in &self.0 {
            let mut add = |message: String| found.push((item.clone(), message));
            let under = rules.while_under.iter().map(|under| &under.gauge);
            for gauge in under.chain(rules.gauges.iter().map(|moved| &moved.gauge)) {
                if !has_gauge(gauge) {
                    add(format!("no loaded pack has the gauge `{gauge}`"));
                }
            }
            for moved in &rules.gauges {
                let Some(name) = &moved.harm else {
                    continue;
                };
                match harms.iter().find(|(harm, _)| harm == name) {
                    Some((_, harm)) if harm.takes_from != moved.gauge => {
                        let takes_from = &harm.takes_from;
                        add(format!("harm `{name}` takes from `{takes_from}`"));
                    }
                    Some(_) => {}
                    None => add(format!("no loaded pack has the harm `{name}`")),
                }
            }
            let given = rules.gives.iter().map(|given| &given.status);
            for status in given.chain(&rules.ends).filter(|status| !known(status)) {
                add(format!("no loaded pack has the status `{status}`"));
            }
        }
        found
    }
}
