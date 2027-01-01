//! Gauges (ADR 0086): what measures a body, and what makes it go up or down. `rules/gauges/<name>.ron`
//! ([`GaugeRules`]) is the gauge `pack:name`, and `rules/gauge_changes/<name>.ron` ([`GaugeChangeFile`]) what a pack
//! changes of those of others.
//!
//! The rules are the server's alone. What a client needs to show a gauge, its name and its bounds
//! ([`GaugeTable`]), is in the content hash and in the registry snapshot; both sides number the
//! gauges by their place in it.
//!
//! An author writes decimals; a value is held in thousandths, and a rate in thousandths a second,
//! so that the simulation counts with integers alone (INV-05).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

mod changes;
mod load;

#[cfg(test)]
mod tests;

pub use changes::{GaugeChangeFile, GaugeSays, MAX_GAUGE_CHANGE_FILES, MAX_GAUGES_CHANGED};
pub use load::{GaugeSource, LoadedGauges, load_gauges};
pub(crate) use load::{may_name, problems, reachable};

/// The most gauges a set of packs may have: each player may hold them all.
pub const MAX_GAUGES: usize = 64;
/// The most bytes one gauge file may have, checked before it is parsed.
pub const MAX_GAUGE_FILE_BYTES: usize = 16 * 1024;
/// The most bytes of a gauge's name, `pack:name`.
pub const MAX_GAUGE_NAME_BYTES: usize = 64;
/// The furthest a bound may be from 0, in thousandths: a million.
pub const MAX_GAUGE_VALUE: i32 = 1_000_000_000;
/// The most changes a gauge may list.
pub const MAX_GAUGE_CHANGES: usize = 32;
/// The most bytes of the `name` of a change.
pub const MAX_GAUGE_CHANGE_NAME_BYTES: usize = 32;
/// The most tests a gauge may hold in all, those inside another counted.
pub const MAX_GAUGE_TESTS: usize = 128;
/// The most statuses the gauges of a set of packs may give, all together.
pub const MAX_GAUGE_STATUSES: usize = 32;
/// How many tests may stand inside one another.
pub const MAX_TEST_DEPTH: usize = 8;

/// Contents of a `rules/gauges/<name>.ron` file.
///
/// ```ron
/// // content/mymod/rules/gauges/breath.ron: 15 seconds under, back in 4
/// (
///     max: 15,
///     changes: [
///         (each_s: -1, when: breathless),
///         (each_s: 4, when: not(breathless)),
///     ],
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GaugeRules {
    /// Its lowest value; 0 without it.
    #[serde(default, deserialize_with = "thousandths")]
    pub min: i32,
    /// Its highest value.
    #[serde(deserialize_with = "thousandths")]
    pub max: i32,
    /// What a new player has of it; its highest value without it.
    #[serde(default, deserialize_with = "thousandths_or_none")]
    pub start: Option<i32>,
    /// What makes it go up or down as time passes. Those that hold at once add up.
    #[serde(default)]
    pub changes: Vec<GaugeChange>,
    /// The statuses its player has as long as something is so: how it is seen, heard and slowed by what it
    /// lacks. The gauge alone decides of them: what else gives one or takes one off is undone at once.
    #[serde(default)]
    pub gives: Vec<GaugeStatus>,
    /// Whether it goes down and gives its statuses whatever the mode of its player says; without this, one whose
    /// mode says `harmed: false` or `drained: false` is spared.
    #[serde(default)]
    pub in_every_mode: bool,
    /// What happens at its lowest value; nothing without it.
    #[serde(default)]
    pub at_min: Option<AtMin>,
    /// What a player has of it as it comes back from death.
    #[serde(default)]
    pub after_death: AfterDeath,
    /// What becomes of what a player has of it as a status moves its highest value (`max` of a status's
    /// `gauges`), up as down.
    #[serde(default)]
    pub when_max_moves: MaxMoves,
    /// Which players are told of it.
    #[serde(default)]
    pub shown_to: ShownTo,
}

/// A change of a gauge as time passes.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GaugeChange {
    /// What another pack calls it by to change it or take it away (`rules/gauge_changes/`): 1 to 32 of `[a-z0-9_]`, once in a
    /// gauge. Without it, it can only go with all the others. A creature's own gauge has none: it is changed whole, in
    /// `creature_changes/`.
    #[serde(default)]
    pub name: Option<String>,
    /// How much it goes up in a second, or down under 0.
    #[serde(deserialize_with = "thousandths")]
    pub each_s: i32,
    /// When it does; always without it.
    #[serde(default)]
    pub when: Option<GaugeTest>,
    /// The kind of harm it is when it goes down, `pack:name`, a file of `rules/harms/` that takes from this
    /// gauge: what is said of a death by it.
    #[serde(default)]
    pub harm: Option<String>,
}

/// A status a gauge gives for as long as something is so, `(status: "mymod:weak", when: gauge(name:
/// "mymod:food", under: 6))`. None is given to a player whose mode says `drained: false`, unless the gauge
/// goes `in_every_mode`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GaugeStatus {
    /// `pack:name`, a file of `rules/statuses/` without `lasts_s`: this pack's, or one it depends on. One gauge
    /// alone gives it.
    pub status: String,
    /// When its player has it.
    pub when: GaugeTest,
    /// Once its player has it, what ends it: it then stays while `when` no longer holds, until this does and `when` does
    /// not. Without it, it ends as soon as `when` no longer holds. For a status that pushes its own gauge, which
    /// would otherwise go on and off: `when: gauge(name: "mymod:food", under: 6), until: gauge(name: "mymod:food",
    /// at_least: 9)`. A player who enters the world or comes back from death has it by `when` alone.
    #[serde(default)]
    pub until: Option<GaugeTest>,
}

impl GaugeStatus {
    /// What it asks.
    pub(crate) fn tests(&self) -> impl Iterator<Item = &GaugeTest> {
        std::iter::once(&self.when).chain(&self.until)
    }
}

/// What happens to a player whose gauge is at its lowest value.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtMin {
    /// It dies.
    Die,
}

/// What a player has of a gauge as it comes back from death.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterDeath {
    /// What a new player has.
    #[default]
    Start,
    /// What it had.
    Keep,
}

/// What becomes of what a player has of a gauge as its highest value moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaxMoves {
    /// It stays, and what is over a highest value that came down is lost: 10 of 20 is 10 of 40, and 30 of 40
    /// is 20 of 20.
    #[default]
    Stay,
    /// It is as full as it was: 10 of 20 is 20 of 40, and 30 of 40 is 15 of 20.
    Share,
}

/// Which players are told of a gauge.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShownTo {
    /// The player it measures.
    #[default]
    Owner,
    /// Nobody: only the server knows.
    Nobody,
}

/// What a gauge may ask of the player it measures, for a change or for a status.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum GaugeTest {
    /// The player moves over the ground, sprinting or not.
    Walking,
    /// The player sprints, on the ground, in the air or in a fluid.
    Sprinting,
    /// The player sneaks.
    Sneaking,
    /// The player swims.
    Swimming,
    /// The player flies.
    Flying,
    /// The player glides, as a status allows.
    Gliding,
    /// The player stands where they are.
    Still,
    /// The body is in a fluid.
    InFluid,
    /// The eyes are in a fluid that cannot be breathed.
    Breathless,
    /// Another gauge is at this value or above, or under it.
    Gauge {
        /// Its name, `pack:name`: this pack's, or one it depends on.
        name: String,
        /// It is at this value or above.
        #[serde(default, deserialize_with = "thousandths_or_none")]
        at_least: Option<i32>,
        /// It is under this value.
        #[serde(default, deserialize_with = "thousandths_or_none")]
        under: Option<i32>,
    },
    /// Every one of these holds.
    All(Vec<GaugeTest>),
    /// One of these holds at least.
    Any(Vec<GaugeTest>),
    /// This does not hold.
    Not(Box<GaugeTest>),
}

impl GaugeRules {
    /// What a new player has of it.
    #[must_use]
    pub fn first(&self) -> i32 {
        self.start.unwrap_or(self.max)
    }

    /// What its changes and its statuses ask.
    pub(crate) fn tests(&self) -> impl Iterator<Item = &GaugeTest> {
        let changes = self
            .changes
            .iter()
            .filter_map(|change| change.when.as_ref());
        changes.chain(self.gives.iter().flat_map(GaugeStatus::tests))
    }

    #[must_use]
    pub const fn bounds(&self) -> GaugeBounds {
        GaugeBounds {
            min: self.min,
            max: self.max,
        }
    }
}

impl GaugeTest {
    /// Calls `visit` on this test and on each one inside it, with how deep it stands (1 for this
    /// one). Goes no deeper than one past [`MAX_TEST_DEPTH`], whatever the file holds.
    pub(crate) fn walk<'a>(&'a self, depth: usize, visit: &mut impl FnMut(&'a Self, usize)) {
        visit(self, depth);
        if depth > MAX_TEST_DEPTH {
            return;
        }
        match self {
            Self::All(tests) | Self::Any(tests) => {
                for test in tests {
                    test.walk(depth + 1, visit);
                }
            }
            Self::Not(test) => test.walk(depth + 1, visit),
            Self::Walking
            | Self::Sprinting
            | Self::Sneaking
            | Self::Swimming
            | Self::Flying
            | Self::Gliding
            | Self::Still
            | Self::InFluid
            | Self::Breathless
            | Self::Gauge { .. } => {}
        }
    }
}

/// The gauges of a set of packs with their rules, by name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackGauges(BTreeMap<String, GaugeRules>);

impl PackGauges {
    /// Each with its name, sorted by it: the order [`GaugeTable`] numbers them in.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &GaugeRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    /// The gauge of that full name.
    pub(crate) fn get(&self, name: &str) -> Option<&GaugeRules> {
        self.0.get(name)
    }

    /// What the clients know of them.
    #[must_use]
    pub fn table(&self) -> GaugeTable {
        GaugeTable(
            self.iter()
                .map(|(name, rules)| (name.to_owned(), rules.bounds()))
                .collect(),
        )
    }
}

/// The gauges of something else than a player, by name: checked where they are read.
impl FromIterator<(String, GaugeRules)> for PackGauges {
    fn from_iter<I: IntoIterator<Item = (String, GaugeRules)>>(gauges: I) -> Self {
        Self(gauges.into_iter().collect())
    }
}

/// The bounds of a gauge, in thousandths.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GaugeBounds {
    pub min: i32,
    pub max: i32,
}

impl GaugeBounds {
    /// Whether they may be a gauge's: in order, apart, and within [`MAX_GAUGE_VALUE`].
    #[must_use]
    pub const fn valid(self) -> bool {
        self.min < self.max && self.min >= -MAX_GAUGE_VALUE && self.max <= MAX_GAUGE_VALUE
    }
}

/// The gauges both sides know: a gauge's number is its place here.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct GaugeTable(Vec<(String, GaugeBounds)>);

/// Why a list of gauges is none (a snapshot's, from a server that may be hostile).
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum GaugeTableError {
    #[error("{0} gauges, at most {MAX_GAUGES}")]
    TooMany(usize),
    #[error("`{0}` is no name of a gauge")]
    Name(String),
    #[error("gauge `{0}` is not after the one before it")]
    Order(String),
    #[error("gauge `{0}`: its bounds cannot be")]
    Bounds(String),
}

impl GaugeTable {
    /// These gauges if they are sorted, each named once and with bounds that can be.
    pub fn new(gauges: Vec<(String, GaugeBounds)>) -> Result<Self, GaugeTableError> {
        if gauges.len() > MAX_GAUGES {
            return Err(GaugeTableError::TooMany(gauges.len()));
        }
        let mut before: Option<&str> = None;
        for (name, bounds) in &gauges {
            if !game_voxel::registry::is_valid_name(name) || name.len() > MAX_GAUGE_NAME_BYTES {
                return Err(GaugeTableError::Name(name.clone()));
            }
            if before.is_some_and(|before| before >= name.as_str()) {
                return Err(GaugeTableError::Order(name.clone()));
            }
            if !bounds.valid() {
                return Err(GaugeTableError::Bounds(name.clone()));
            }
            before = Some(name);
        }
        Ok(Self(gauges))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, GaugeBounds)> {
        self.0.iter().map(|(name, bounds)| (name.as_str(), *bounds))
    }

    /// The number of the gauge `name`.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<usize> {
        self.0
            .binary_search_by(|(other, _)| other.as_str().cmp(name))
            .ok()
    }

    /// The number of the gauge `name` names: its full name, or the part after the pack when one gauge
    /// alone has it.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<usize> {
        if let Some(number) = self.number(name) {
            return Some(number);
        }
        let mut found = (0..)
            .zip(&self.0)
            .filter(|(_, (full, _))| full.split_once(':').is_some_and(|(_, path)| path == name));
        let (number, _) = found.next()?;
        found.next().is_none().then_some(number)
    }

    /// The name and the bounds of the gauge of this number.
    #[must_use]
    pub fn get(&self, number: usize) -> Option<(&str, GaugeBounds)> {
        self.0
            .get(number)
            .map(|(name, bounds)| (name.as_str(), *bounds))
    }
}

/// `value` in thousandths. A number past what a gauge may hold, an infinity or a NaN is refused
/// here, before it is made an integer.
fn in_thousandths<E: serde::de::Error>(value: f64) -> Result<i32, E> {
    let scaled = (value * 1000.0).round();
    if scaled.abs() <= f64::from(MAX_GAUGE_VALUE) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of at most `MAX_GAUGE_VALUE`, which a NaN is not"
        )]
        Ok(scaled as i32)
    } else {
        Err(E::custom(format!(
            "{value} is far out of what a gauge may hold"
        )))
    }
}

pub(crate) fn thousandths<'de, D: Deserializer<'de>>(from: D) -> Result<i32, D::Error> {
    in_thousandths(f64::deserialize(from)?)
}

pub(crate) fn thousandths_or_none<'de, D: Deserializer<'de>>(
    from: D,
) -> Result<Option<i32>, D::Error> {
    Option::<f64>::deserialize(from)?
        .map(in_thousandths)
        .transpose()
}
