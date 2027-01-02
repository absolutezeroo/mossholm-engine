//! Where the creatures of a pack come from (`world/spawns/<name>.ron`, ADR 0096): with the land, over time, or both.

use std::ops::RangeInclusive;

use serde::Deserialize;

use super::PackCreatures;
use crate::ContentError;
use crate::between::Between;
use crate::realms::{MAIN_REALM, PackRealms};
use crate::worldgen::{WorldgenSettings, biomes_of};

/// The most `world/spawns/` files a set of packs may have.
pub const MAX_SPAWNS: usize = 1024;
/// How many come together at most.
pub const MAX_SPAWN_GROUP: u8 = 16;
/// How many other kinds a group comes with at most.
pub const MAX_SPAWN_WITH: usize = 8;
/// Of how many pieces of land one is given creatures, at most.
pub const MAX_ONE_IN: u32 = 100_000;
/// How long it is between two that come over time, on average, in seconds.
pub const SPAWN_EVERY_S_RANGE: RangeInclusive<f32> = 1.0..=86_400.0;
/// How far from a player they come over time, in blocks.
pub const SPAWN_AWAY_RANGE: RangeInclusive<f32> = 8.0..=128.0;
/// How far those already there are counted, in blocks.
pub const SPAWN_NEAR_RANGE: RangeInclusive<f32> = 8.0..=128.0;
/// How far from every player one that is not kept goes, in blocks, and after how long, in seconds.
pub const LEAVES_BEYOND_RANGE: RangeInclusive<f32> = 16.0..=512.0;
pub const LEAVES_AFTER_S_RANGE: RangeInclusive<f32> = 0.0..=3600.0;

/// How many of a file live in one region, and how long it takes them to come back, in seconds.
pub const POPULATION_MOST_RANGE: RangeInclusive<u16> = 1..=1000;
pub const POPULATION_S_RANGE: RangeInclusive<f32> = 1.0..=604_800.0;
/// How wide a region is, in blocks, by [`REGION_STEP`].
pub const REGION_RANGE: RangeInclusive<u16> = 64..=1024;
pub const REGION_STEP: u16 = 64;

/// Contents of a `world/spawns/<name>.ron` file: where a kind of creature comes from. A kind may have several files,
/// one for each kind of place; one that has none comes only by a command.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnFile {
    /// The creature that comes: `name` of this pack, or `pack:name`. A file that only `replaces` others has none.
    #[serde(default)]
    pub creature: String,
    /// Files of `world/spawns/` of the packs that this one depends on, `pack:name`, whose place this one takes: what they
    /// bring comes no more. A file that says nothing else takes them away. Two may not take the place of the same one. In
    /// a world that is played already, what they brought stays, and this one comes with the land that was seen before too.
    #[serde(default)]
    pub replaces: Vec<String>,
    /// Some come with the land: once and for all, when a piece of it first comes into the view of a player, in
    /// worlds made before the pack too.
    #[serde(default)]
    pub with_land: Option<SpawnWithLand>,
    /// Some come over time, out of sight of the players.
    #[serde(default)]
    pub over_time: Option<SpawnOverTime>,
    /// Who else comes with each group, beside it, 8 kinds at most: the other sex, the young.
    #[serde(default)]
    pub with: Vec<SpawnBeside>,
    /// The realms they come in, 64 at most: `name` of this pack or `pack:name`, files of `world/realms/`, and `main` for the
    /// land every world has. Without it, `main` alone.
    #[serde(default)]
    pub realms: Vec<String>,
    /// The places they come to there: all that is written must hold.
    #[serde(default, rename = "where")]
    pub place: SpawnPlace,
    /// The hours at which they come over time, `(from, to)`, 0 to 24: `(20, 5)` is the night. Any hour without
    /// it.
    #[serde(default)]
    pub hours: Option<(f32, f32)>,
    /// They are not kept with the world, and go when the players do. Without it, each stays for as long as the
    /// world lasts.
    #[serde(default)]
    pub leaves: Option<SpawnLeaves>,
    /// `true`: what comes is there to harm players. How often it comes over time follows the danger of the world
    /// (`rules/dangers/`), and in a calm one it does not.
    #[serde(default)]
    pub dangerous: bool,
    /// How many live in each region, and how those that died are made up for. Without it nobody counts: they come
    /// `over_time` however many were killed.
    #[serde(default)]
    pub population: Option<SpawnPopulation>,
}

/// How many of a file, those that come `with` them included, live in one region of land, and how it recovers. Each that
/// dies, whatever it dies of, leaves the region it dies in one fewer; one born of two that a player fed does not count. A region where none died has all of them.
///
/// Those that stay (without `leaves`) come `with_land`, then `over_time` only in the place of one that died, once time made
/// up for it: one of its kind or of those `with` it, as often as the file has of each, but no young. Of those that leave, fewer come: in proportion to what is left.
///
/// ```ron
/// population: (most: 8, back_s: 1800, from_beside_s: 7200)
/// ```
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnPopulation {
    /// How many live in a region that nobody hunts in, 1 to 1000. Once so many died there, none is left.
    pub most: u16,
    /// How long until there is one more, in seconds of the world's clock, while some are left: 1 to 604800.
    pub back_s: f32,
    /// How long until one comes over from a region beside, once none is left, if half of them live there: 1 to 604800
    /// seconds. Without it, they are gone from that region for good.
    #[serde(default)]
    pub from_beside_s: Option<f32>,
    /// How many blocks a side a region has, 64 to 1024, by 64. In a world that is played, another size forgets what died.
    #[serde(default = "a_region")]
    pub region: u16,
}

/// Others that come with a group.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnBeside {
    /// The creature: `name` of this pack, or `pack:name`. One that `grows` has one of the group for a parent.
    pub creature: String,
    /// How many, `(least, most)`, 0 to 16.
    #[serde(default = "alone")]
    pub count: (u8, u8),
}

/// Creatures that are there from the first.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnWithLand {
    /// One piece of land in so many has a group of them, on average: a piece is 64 blocks by 64. One that has no
    /// fit place gets none.
    pub one_in: u32,
    /// How many are together: `(least, most)`.
    #[serde(default = "alone")]
    pub group: (u8, u8),
}

/// Creatures that come while somebody plays.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnOverTime {
    /// How long it is between two times, for each player, in seconds, on average: drawn anew at every second.
    pub every_s: f32,
    /// None comes where there are as many of the kind already.
    pub most_near: u16,
    /// How far around the place these are counted, in blocks.
    #[serde(default = "near")]
    pub near: f32,
    /// How far from the player they come, in blocks: `(least, most)`.
    #[serde(default = "away")]
    pub away: Between,
    /// How many come together: `(least, most)`.
    #[serde(default = "alone")]
    pub group: (u8, u8),
}

/// Where a creature may come: a floor its body has room on, dry and harmless to it, or a fluid, and all of this.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnPlace {
    /// The biomes of the land or of the caves, by the names the land gives them, or all those of the land in a
    /// group: `"#ns:tag"`. Any without it. A world made before its biomes had groups has them too.
    #[serde(default)]
    pub biomes: Vec<String>,
    /// The blocks it stands on: `name`, `pack:name`, or `"#tag"`. Any without it.
    #[serde(default)]
    pub on: Vec<String>,
    /// The fluids it comes in: `name`, `pack:name`, or `"#tag"`. It then has no floor, and no `on`: it comes as deep as the
    /// `ways.deep` of its file says. Those of the land that come in a fluid come beside the others, whatever a biome is asked for.
    #[serde(default, rename = "in")]
    pub fluids: Vec<String>,
    /// `true`: under the open sky alone. `false`: under something alone.
    #[serde(default)]
    pub under_sky: Option<bool>,
    /// How high its feet are, `(lowest, highest)`, 0 being the height of the seas.
    #[serde(default)]
    pub height: Option<(i32, i32)>,
    /// How much light there is, `(least, most)`, from 0 to 15: what blocks give, and the day where it falls.
    #[serde(default)]
    pub lit: Option<(u8, u8)>,
}

/// When one that is not kept goes.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnLeaves {
    /// Farther than this from every player, in blocks...
    pub beyond: f32,
    /// ...for so many seconds.
    #[serde(default)]
    pub after_s: f32,
}

const fn a_region() -> u16 {
    256
}

const fn alone() -> (u8, u8) {
    (1, 1)
}

const fn near() -> f32 {
    64.0
}

const fn away() -> Between {
    Between::new(24.0, 64.0)
}

impl SpawnFile {
    /// Whether they come in `realm`: `pack:name`, or [`MAIN_REALM`].
    #[must_use]
    pub fn comes_in(&self, realm: &str) -> bool {
        if self.realms.is_empty() {
            return realm == MAIN_REALM;
        }
        self.realms.iter().any(|name| name == realm)
    }
}

/// The realms that the `world/spawns/` files name and that are none of `realms`.
pub fn unknown_realms(creatures: &PackCreatures, realms: &PackRealms) -> Vec<ContentError> {
    let named = (creatures.spawns())
        .flat_map(|(name, spawn)| spawn.realms.iter().map(move |realm| (name, realm)));
    named
        .filter(|(_, realm)| *realm != MAIN_REALM && realms.get(realm).is_none())
        .map(|(name, realm)| ContentError::Creature {
            at: format!("spawn `{name}`"),
            message: format!("`realms`: no pack has the realm `{realm}`"),
        })
        .collect()
}

/// The biomes that the `world/spawns/` files name and that no land their creatures come in has: of `lands`, the generation
/// of the game and what the packs make of it, since a pack may take a biome out, and of `realms`.
pub fn unknown_biomes(
    creatures: &PackCreatures,
    lands: &[&WorldgenSettings],
    realms: &PackRealms,
) -> Vec<ContentError> {
    let main = biomes_of(lands);
    let mut errors = Vec::new();
    for (name, spawn) in creatures.spawns() {
        if spawn.place.biomes.is_empty() {
            continue;
        }
        let others: Vec<_> = (realms.iter())
            .filter(|(realm, _)| spawn.comes_in(realm))
            .filter_map(|(_, realm)| realm.land())
            .collect();
        let others = biomes_of(&others);
        let is_there = |biome: &String| {
            (spawn.comes_in(MAIN_REALM) && main.contains(biome)) || others.contains(biome)
        };
        let unknown = spawn.place.biomes.iter().filter(|biome| !is_there(biome));
        errors.extend(unknown.map(|biome| ContentError::Creature {
            at: format!("spawn `{name}`"),
            message: format!("biome `{biome}`: the land has none of this name"),
        }));
    }
    errors
}
