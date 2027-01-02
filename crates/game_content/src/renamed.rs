//! Names that what a pack brings had before (`former_names` of its `pack.ron`, and its `former_ids`): what a world keeps by
//! name is found under the name it has today. A block has its own (`aliases`), which a world's table of blocks follows.
//!
//! Here is what a pack says and what comes of it ([`Renames`]); [`crate::pack_rules`] holds it against what the packs
//! have. The server writes the names of today in a world as it opens it, once: no other code knows a former one.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::named::unique_names;

/// The most former names one pack gives.
pub const MAX_FORMER_NAMES: usize = 4_096;

/// What a world keeps by name.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum NameKind {
    /// A block where it is named outside the world's table of blocks: the fluid that another block keeps.
    Block,
    Item,
    Improvement,
    Creature,
    Spawn,
    /// A gauge of players.
    Gauge,
    /// A gauge of creatures, which their files have.
    CreatureGauge,
    Status,
    Mode,
    /// A set of slots that modes name (`inventory` of their files).
    Inventory,
    Danger,
    Realm,
}

impl NameKind {
    pub const ALL: [Self; 12] = [
        Self::Block,
        Self::Item,
        Self::Improvement,
        Self::Creature,
        Self::Spawn,
        Self::Gauge,
        Self::CreatureGauge,
        Self::Status,
        Self::Mode,
        Self::Inventory,
        Self::Danger,
        Self::Realm,
    ];

    /// The field of [`FormerNames`] that gives its names; none there is for blocks.
    #[must_use]
    pub const fn field(self) -> &'static str {
        match self {
            Self::Block => "blocks",
            Self::Item => "items",
            Self::Improvement => "improvements",
            Self::Creature => "creatures",
            Self::Spawn => "spawns",
            Self::Gauge => "gauges",
            Self::CreatureGauge => "creature_gauges",
            Self::Status => "statuses",
            Self::Mode => "modes",
            Self::Inventory => "inventories",
            Self::Danger => "dangers",
            Self::Realm => "realms",
        }
    }
}

/// The names that what a pack brings had before, each with the one it has today. A former name is written alone for one of
/// this pack, or whole (`other_pack:name`) for one that came from another; today's is one of this pack.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FormerNames {
    /// Items: the stacks there are become of the item of today, what they carry and how worn they are kept.
    #[serde(deserialize_with = "unique_names")]
    pub items: BTreeMap<String, String>,
    /// Improvements: on the stacks that carry them, at their level.
    #[serde(deserialize_with = "unique_names")]
    pub improvements: BTreeMap<String, String>,
    /// Creatures: those that live in the world.
    #[serde(deserialize_with = "unique_names")]
    pub creatures: BTreeMap<String, String>,
    /// Files of `world/spawns/`: the land that was given its creatures is not given them again.
    #[serde(deserialize_with = "unique_names")]
    pub spawns: BTreeMap<String, String>,
    /// Gauges: what each player has of them.
    #[serde(deserialize_with = "unique_names")]
    pub gauges: BTreeMap<String, String>,
    /// Gauges of creatures (`gauges` of their files): what each creature that lives in the world has of them. One that a
    /// creature of the pack has still cannot be given up.
    #[serde(deserialize_with = "unique_names")]
    pub creature_gauges: BTreeMap<String, String>,
    /// Statuses: those that last on players and creatures.
    #[serde(deserialize_with = "unique_names")]
    pub statuses: BTreeMap<String, String>,
    /// Modes: the one each player is in, and the one the world was made with.
    #[serde(deserialize_with = "unique_names")]
    pub modes: BTreeMap<String, String>,
    /// Sets of slots that modes name (`inventory`): the stacks each player keeps in them.
    #[serde(deserialize_with = "unique_names")]
    pub inventories: BTreeMap<String, String>,
    /// Dangers: the one chosen for the world.
    #[serde(deserialize_with = "unique_names")]
    pub dangers: BTreeMap<String, String>,
    /// Realms (`world/realms/`): the land each world made of them, and all that was done there.
    #[serde(deserialize_with = "unique_names")]
    pub realms: BTreeMap<String, String>,
}

/// What [`FormerNames`] has for blocks: the file of each says its own (`aliases`).
static OF_BLOCKS: BTreeMap<String, String> = BTreeMap::new();

impl FormerNames {
    /// Those of `kind`, as written.
    #[must_use]
    pub fn of(&self, kind: NameKind) -> &BTreeMap<String, String> {
        match kind {
            NameKind::Block => &OF_BLOCKS,
            NameKind::Item => &self.items,
            NameKind::Improvement => &self.improvements,
            NameKind::Creature => &self.creatures,
            NameKind::Spawn => &self.spawns,
            NameKind::Gauge => &self.gauges,
            NameKind::CreatureGauge => &self.creature_gauges,
            NameKind::Status => &self.statuses,
            NameKind::Mode => &self.modes,
            NameKind::Inventory => &self.inventories,
            NameKind::Danger => &self.dangers,
            NameKind::Realm => &self.realms,
        }
    }
}

impl FromIterator<(NameKind, String, String)> for Renames {
    /// Each as its kind, the name it was and today's: none of today's is a former one too.
    fn from_iter<I: IntoIterator<Item = (NameKind, String, String)>>(all: I) -> Self {
        let mut renames = Self::default();
        for (kind, former, today) in all {
            renames.add(kind, former, today);
        }
        renames
    }
}

/// Every name of a set of packs that was another, by kind: the one it was, then today's. A name of today is never a
/// former one, so the order they are followed in changes nothing.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Renames(BTreeMap<NameKind, BTreeMap<String, String>>);

impl Renames {
    /// The name `former` is `today` from now on.
    fn add(&mut self, kind: NameKind, former: String, today: String) {
        self.0.entry(kind).or_default().insert(former, today);
    }

    /// The name that what was `name` has today: itself unless it was renamed.
    #[must_use]
    pub fn today<'a>(&'a self, kind: NameKind, name: &'a str) -> &'a str {
        let today = self.0.get(&kind).and_then(|names| names.get(name));
        today.map_or(name, String::as_str)
    }

    /// Each as its kind, the name it was and today's.
    pub fn iter(&self) -> impl Iterator<Item = (NameKind, &str, &str)> {
        (self.0.iter()).flat_map(|(&kind, names)| {
            (names.iter()).map(move |(former, today)| (kind, former.as_str(), today.as_str()))
        })
    }
}
