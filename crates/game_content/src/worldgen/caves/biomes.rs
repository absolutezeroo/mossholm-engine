//! Cave biomes (`caves.biomes`, caves step C6 of `docs/specs/caves.md`): what a cave looks like
//! where it is, never its shape. A cave cell's biome is the one whose climate point is nearest
//! the column's (temperature, humidity) among those whose depth window (blocks below the
//! column's top) holds the cell; none: the plain cave, bare rock. A biome covers the floor and
//! the ceiling (the solid cell under or over cave air) with its blocks, in patches if it says
//! so, and scatters blocks over them (such as glowing blocks). Only full opaque cubes: a
//! covered cell stays rock to everything that reads rock (supports, light, sight).

use std::collections::BTreeSet;

use game_voxel::{BlockRegistry, light::Emission, registry::is_valid_name, shape::ALL_FACES};
use serde::Deserialize;

use super::super::NoiseSettings;
use super::super::validate::check_noise;
use super::Land;
use crate::ContentError;

/// At most this many cave biomes: the generator picks among them at every cave surface cell.
pub const MAX_CAVE_BIOMES: usize = 16;
/// At most this many scatters per biome.
pub const MAX_CAVE_SCATTERS: usize = 8;
/// The deepest a depth window reaches, in blocks below the column's top.
pub const MAX_CAVE_DEPTH: i32 = 1024;
/// The longest tapered stack a `column` decoration grows, in blocks. A rising stack's length
/// depends on the hanging one above it in the same gap, so a chunk reads the caves twice this
/// far above and below itself (its field holds 32 + 2 × 16 heights in 64 bits).
pub const MAX_COLUMN_LENGTH: i32 = 8;
/// At most this many column decorations per biome.
pub const MAX_CAVE_COLUMNS: usize = 8;
/// At most this many formations per biome.
pub const MAX_CAVE_FORMATIONS: usize = 4;
/// A formation's widest radius, in blocks: it stays inside its chunk column, anchored at
/// least this far from its sides.
pub const MAX_FORMATION_RADIUS: i32 = 3;
/// The deepest foundation of a formation, in blocks: a chunk reads the caves that much past the
/// tallest one.
pub const MAX_FORMATION_SINK: i32 = 2;
/// At most this many widths in a formation's outline.
pub const MAX_FORMATION_TIERS: usize = 8;
/// The highest chance of a scatter whose block emits light: every glowing cell costs the
/// client's light engine (ADR 0042), so glow stays sparse.
pub const MAX_GLOW_CHANCE: f32 = 0.02;
const _: () = assert!(
    MAX_CAVE_BIOMES == 16
        && MAX_CAVE_SCATTERS == 8
        && MAX_CAVE_DEPTH == 1024
        && MAX_COLUMN_LENGTH == 8
        && MAX_CAVE_COLUMNS == 8
        && MAX_CAVE_FORMATIONS == 4
        && MAX_FORMATION_RADIUS == 3
        && MAX_FORMATION_SINK == 2
        && MAX_FORMATION_TIERS == 8
);

/// One cave biome.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveBiome {
    /// `namespace:path`, unique among cave biomes.
    pub name: String,
    /// Of the biomes allowed at a place and a depth, the one whose climate is nearest to the column's is taken; those
    /// that say `within` or `provinces` come before the others.
    pub climate: CaveClimate,
    /// The blocks below the column's top where the biome may be: `min` to `max`.
    pub depth: CaveDepth,
    /// Only under these biomes, by name or by tag (`"#ns:tag"`); under every one when empty.
    #[serde(default)]
    pub within: Vec<String>,
    /// Only in these provinces of the `geology`; in every one when empty.
    #[serde(default)]
    pub provinces: Vec<String>,
    /// The solid cell under cave air.
    #[serde(default)]
    pub floor: Option<CaveCover>,
    /// The solid cell over cave air.
    #[serde(default)]
    pub ceiling: Option<CaveCover>,
    /// Blocks scattered over the floor or the ceiling, replacing the cover there.
    #[serde(default)]
    pub scatter: Vec<CaveScatter>,
    /// Tapered stacks hanging from the ceiling or rising from the floor.
    #[serde(default)]
    pub columns: Vec<CaveColumn>,
    /// Large formations: stepped cones of a block, such as clusters.
    #[serde(default)]
    pub formations: Vec<CaveFormation>,
}

/// A large formation: from a floor (rising) or a ceiling (hanging), a stepped cone of
/// `block` into the cave air: as wide as its `tiers` say, then one column to its height, its
/// foundation sunk into the surface's dips; cut to its gap, written only into cave air, inside one chunk column (anchored at least its radius from
/// the column's sides). Where two meet, a fixed priority of their hashes decides each cell.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveFormation {
    /// A full opaque cube, by full state key.
    pub block: String,
    /// Where it starts: `floor` (rising) or `ceiling` (hanging).
    pub from: CaveSurface,
    /// 1 to 3 blocks.
    pub radius: CaveLength,
    /// 1 to 8 blocks.
    pub height: CaveLength,
    /// Its outline, from its foot: `(share, less)` is `less` blocks narrower than `radius` up to
    /// that `share` of its height (0 to 1, growing). Past the last, one column. Left out: whole
    /// over its first fifth, one block less up to three fifths. `[(1.0, 0)]` is a pillar.
    #[serde(default = "default_tiers")]
    pub tiers: Vec<(f32, i32)>,
    /// How many cells its foundation goes into the rock's dips, 0 to 2.
    #[serde(default = "default_sunk")]
    pub sunk: i32,
    /// The chance of each floor or ceiling cell, 0 to 1; at most 0.02 for a block that emits
    /// light.
    pub chance: f32,
    /// Name hashed into the seed: unique among every salt of the file.
    pub salt: String,
}

fn default_tiers() -> Vec<(f32, i32)> {
    vec![(0.2, 0), (0.6, 1)]
}

fn default_sunk() -> i32 {
    MAX_FORMATION_SINK
}

/// A tapered stack decoration: from a ceiling (hanging, the block's `half=top` states) or a
/// floor (rising, `half=bottom`), a stack of `length` blocks into the cave air, cut where the
/// air ends; in one gap the hanging stack comes first and the rising one takes what it leaves
/// (they meet when it leaves nothing).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveColumn {
    /// A block type with `half` (its `[half=bottom]` and `[half=top]` states), by name: a
    /// `tapered` stack, its segments standing on each other.
    pub block: String,
    /// Where it starts: `floor` (rising) or `ceiling` (hanging).
    pub from: CaveSurface,
    /// 1 to 8 blocks.
    pub length: CaveLength,
    /// The chance of each floor or ceiling cell, 0 to 1.
    pub chance: f32,
    /// Name hashed into the seed: unique among every salt of the file.
    pub salt: String,
}

/// A range of lengths, inclusive.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveLength {
    pub min: i32,
    pub max: i32,
}

/// The longest column any biome grows (0 without columns): how far a chunk reads the caves
/// above and below itself.
#[must_use]
pub fn column_reach(biomes: &[CaveBiome]) -> i32 {
    let columns = biomes
        .iter()
        .flat_map(|biome| &biome.columns)
        .map(|column| column.length.max);
    let formations = biomes
        .iter()
        .flat_map(|biome| &biome.formations)
        .map(|formation| formation.height.max);
    columns
        .chain(formations)
        .map(|length| length.clamp(0, MAX_COLUMN_LENGTH))
        .max()
        .unwrap_or(0)
}

/// A climate point, read against the column's temperature and humidity.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveClimate {
    pub temperature: f32,
    pub humidity: f32,
}

/// A depth window below the column's top, in blocks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveDepth {
    pub min: i32,
    pub max: i32,
}

/// A block covering a cave surface, everywhere or in patches.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveCover {
    /// A full opaque cube, by full state key.
    pub block: String,
    /// Only where this 2D noise is above its threshold; `None`: everywhere.
    #[serde(default)]
    pub patches: Option<CavePatches>,
}

/// A 2D noise making soft-edged patches.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CavePatches {
    /// One value for each block column.
    pub noise: NoiseSettings,
    /// -1 to 1.
    pub threshold: f32,
}

/// A block scattered over a cave surface with a chance per cell.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveScatter {
    /// A full opaque cube, by full state key.
    pub block: String,
    /// Where it lies: `floor` or `ceiling`.
    pub on: CaveSurface,
    /// 0 to 1; at most 0.02 for a block that emits light.
    pub chance: f32,
    /// Name hashed into the seed for this scatter's cells: unique among every salt of the file.
    pub salt: String,
}

/// A cave surface.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaveSurface {
    Floor,
    Ceiling,
}

/// The salts of the biomes (patch noises and scatters), with their paths.
pub(super) fn salts(biomes: &[CaveBiome]) -> Vec<(String, &String)> {
    let mut salts = Vec::new();
    for (i, biome) in biomes.iter().enumerate() {
        for (field, cover) in [("floor", &biome.floor), ("ceiling", &biome.ceiling)] {
            if let Some(patches) = cover.as_ref().and_then(|cover| cover.patches.as_ref()) {
                salts.push((
                    format!("caves.biomes[{i}].{field}.patches.noise.salt"),
                    &patches.noise.salt,
                ));
            }
        }
        for (j, scatter) in biome.scatter.iter().enumerate() {
            salts.push((
                format!("caves.biomes[{i}].scatter[{j}].salt"),
                &scatter.salt,
            ));
        }
        for (j, column) in biome.columns.iter().enumerate() {
            salts.push((format!("caves.biomes[{i}].columns[{j}].salt"), &column.salt));
        }
        for (j, formation) in biome.formations.iter().enumerate() {
            salts.push((
                format!("caves.biomes[{i}].formations[{j}].salt"),
                &formation.salt,
            ));
        }
    }
    salts
}

/// Where `biome` says it is: biomes and provinces that exist. In a land without a geology it is in no province, and
/// nothing is wrong.
fn check_places(
    biome: &CaveBiome,
    at: impl Fn(&str) -> String,
    land: Land<'_>,
    errors: &mut Vec<ContentError>,
) {
    let mut unknown = |list: &str, j: usize, kind, name: &String| {
        errors.push(ContentError::UnknownName {
            at: at(&format!("{list}[{j}]")),
            kind,
            name: name.clone(),
        });
    };
    for (j, name) in biome.within.iter().enumerate() {
        if !land.biomes.iter().any(|biome| biome.is_named(name)) {
            unknown("within", j, "biome", name);
        }
    }
    let provinces = land.geology.map(|geology| &geology.provinces);
    for (j, name) in biome.provinces.iter().enumerate() {
        if provinces.is_some_and(|all| all.iter().all(|one| one.name != *name)) {
            unknown("provinces", j, "province", name);
        }
    }
}

/// Pushes every violation of the biomes' rules (salts are checked with the file's others).
pub(super) fn validate(
    biomes: &[CaveBiome],
    land: Land<'_>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let push = |errors: &mut Vec<ContentError>, at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    // A full opaque cube of one cell known to the registry; whether it emits light.
    let cube = |errors: &mut Vec<ContentError>, at: String, name: &String| -> bool {
        match registry.id_of(name) {
            None => {
                errors.push(ContentError::UnknownBlock {
                    at,
                    name: name.clone(),
                });
                false
            }
            Some(id) => {
                if registry.occluded_faces(id) != ALL_FACES || registry.is_part(id) {
                    push(
                        errors,
                        at,
                        "a full opaque cube of one cell (it stays rock to supports, light and sight)",
                    );
                }
                registry.emission(id) != Emission::NONE
            }
        }
    };
    if biomes.len() > MAX_CAVE_BIOMES {
        push(errors, "caves.biomes".into(), "at most 16 cave biomes");
    }
    let mut names = BTreeSet::new();
    for (i, biome) in biomes.iter().enumerate() {
        let at = |what: &str| format!("caves.biomes[{i}].{what}");
        check_places(biome, &at, land, errors);
        if !is_valid_name(&biome.name) {
            errors.push(ContentError::InvalidId {
                at: at("name"),
                name: biome.name.clone(),
            });
        } else if !names.insert(biome.name.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: at("name"),
                name: biome.name.clone(),
            });
        }
        if !(biome.climate.temperature.is_finite() && biome.climate.humidity.is_finite()) {
            push(errors, at("climate"), "finite numbers");
        }
        let depth = biome.depth;
        if !(0 <= depth.min && depth.min <= depth.max && depth.max <= MAX_CAVE_DEPTH) {
            push(
                errors,
                at("depth"),
                "0 <= min <= max <= 1024 blocks below the top",
            );
        }
        for (field, cover) in [("floor", &biome.floor), ("ceiling", &biome.ceiling)] {
            let Some(cover) = cover else {
                continue;
            };
            cube(errors, at(&format!("{field}.block")), &cover.block);
            if let Some(patches) = &cover.patches {
                check_noise(
                    errors,
                    |what| at(&format!("{field}.patches.noise.{what}")),
                    &patches.noise,
                );
                if !(patches.threshold.is_finite() && (-1.0..=1.0).contains(&patches.threshold)) {
                    push(
                        errors,
                        at(&format!("{field}.patches.threshold")),
                        "a number from -1 to 1",
                    );
                }
            }
        }
        if biome.scatter.len() > MAX_CAVE_SCATTERS {
            push(errors, at("scatter"), "at most 8 scatters");
        }
        for (j, scatter) in biome.scatter.iter().enumerate() {
            let at = |what: &str| at(&format!("scatter[{j}].{what}"));
            let glows = cube(errors, at("block"), &scatter.block);
            let chance = scatter.chance;
            if !(chance.is_finite() && (0.0..=1.0).contains(&chance)) {
                push(errors, at("chance"), "a number from 0 to 1");
            } else if glows && chance > MAX_GLOW_CHANCE {
                push(
                    errors,
                    at("chance"),
                    "at most 0.02 for a block that emits light",
                );
            }
        }
        if biome.columns.len() > MAX_CAVE_COLUMNS {
            push(errors, at("columns"), "at most 8 columns");
        }
        for (j, column) in biome.columns.iter().enumerate() {
            let at = |what: &str| at(&format!("columns[{j}].{what}"));
            // Both states, each a `tapered` one (its part read from its stack, ADR 0034 amendment);
            // whether either glows.
            let (mut glows, mut found, mut tapered) = (false, true, true);
            for half in ["bottom", "top"] {
                let state = format!("{}[half={half}]", column.block);
                match registry.id_of(&state) {
                    None => {
                        found = false;
                        errors.push(ContentError::UnknownBlock {
                            at: at("block"),
                            name: state,
                        });
                    }
                    Some(id) => {
                        // A registry without types (a generator's test registry) has no
                        // component to check: content registries always have them.
                        tapered &= registry
                            .block_type(id)
                            .is_none_or(|t| registry.type_connects_vertically(t));
                        glows |= registry.emission(id) != Emission::NONE;
                    }
                }
            }
            if found && !tapered {
                push(
                    errors,
                    at("block"),
                    "a `tapered` block type (its part read from its stack)",
                );
            }
            let length = column.length;
            if !(1 <= length.min && length.min <= length.max && length.max <= MAX_COLUMN_LENGTH) {
                push(errors, at("length"), "1 <= min <= max <= 8 blocks");
            }
            if !(column.chance.is_finite() && (0.0..=1.0).contains(&column.chance)) {
                push(errors, at("chance"), "a number from 0 to 1");
            } else if glows && column.chance > MAX_GLOW_CHANCE {
                // A stack hangs up to 8 emitters from one anchor.
                push(
                    errors,
                    at("chance"),
                    "at most 0.02 for a block that emits light",
                );
            }
        }
        if biome.formations.len() > MAX_CAVE_FORMATIONS {
            push(errors, at("formations"), "at most 4 formations");
        }
        for (j, formation) in biome.formations.iter().enumerate() {
            let at = |what: &str| at(&format!("formations[{j}].{what}"));
            let glows = cube(errors, at("block"), &formation.block);
            let span = |s: CaveLength, high: i32| 1 <= s.min && s.min <= s.max && s.max <= high;
            if !span(formation.radius, MAX_FORMATION_RADIUS) {
                push(errors, at("radius"), "1 <= min <= max <= 3 blocks");
            } else if glows && formation.radius.max > 1 {
                // A wide cone is hundreds of emitters (review of C6 to C8): a glowing
                // formation is a cluster, at most nine cells a layer.
                push(
                    errors,
                    at("radius"),
                    "at most 1 for a block that emits light",
                );
            }
            if !span(formation.height, MAX_COLUMN_LENGTH) {
                push(errors, at("height"), "1 <= min <= max <= 8 blocks");
            }
            let tiers = &formation.tiers;
            if tiers.len() > MAX_FORMATION_TIERS
                || !tiers.iter().all(|&(share, less)| {
                    (0.0..=1.0).contains(&share) && (0..=MAX_FORMATION_RADIUS).contains(&less)
                })
                || !tiers.is_sorted_by(|a, b| a.0 < b.0)
            {
                push(
                    errors,
                    at("tiers"),
                    "at most 8 pairs: a share of the height from 0 to 1, growing, and 0 to 3 blocks less",
                );
            }
            if !(0..=MAX_FORMATION_SINK).contains(&formation.sunk) {
                push(errors, at("sunk"), "0 to 2 blocks");
            }
            let chance = formation.chance;
            if !(chance.is_finite() && (0.0..=1.0).contains(&chance)) {
                push(errors, at("chance"), "a number from 0 to 1");
            } else if glows && chance > MAX_GLOW_CHANCE {
                push(
                    errors,
                    at("chance"),
                    "at most 0.02 for a block that emits light",
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
