//! The `features` section of `worldgen.ron` (ADR 0015 amendment of 2026-12-20, step W5): tree
//! species, each an engine shape kind with bounded integer ranges, and where each biome grows
//! them. This module parses and validates them; `game_worldgen` places and draws them.
//!
//! A species is drawn around its **anchor**, the air cell right above its column's terrain top:
//! a straight trunk of logs from the anchor up, and a crown of leaves whose top layer sits
//! `top` cells above the last log. Offsets below are counted from the anchor (0 = the anchor
//! itself), so a trunk of height `h` holds offsets `0..h`.

use std::collections::BTreeSet;

use game_voxel::{BlockId, BlockRegistry};
use serde::Deserialize;

use super::{BiomeSettings, NoiseSettings, check_noise};
use crate::ContentError;

/// How far a tree may reach sideways from its anchor, in blocks. A chunk draws the anchors of
/// the 3×3 chunk columns around its own, and each anchor lies in its own chunk column (grid
/// cells divide 32), so a reach of at most 32 is always seen.
pub const MAX_FEATURE_REACH: i32 = 32;
/// A tree's height above its anchor, at most: its highest offset is below this (the same
/// bound as its reach, so a tree fits a 65 × 32 × 65 box from its anchor up).
pub const MAX_FEATURE_HEIGHT: i32 = 32;
/// At most this many species, placements, species per placement and soil blocks per
/// placement: the generator walks these lists for every candidate.
pub const MAX_SPECIES: usize = 64;
pub const MAX_PLACEMENTS: usize = 64;
pub const MAX_PLACEMENT_SPECIES: usize = 16;
pub const MAX_SOIL: usize = 16;
/// A trunk is 1 to this many logs tall.
pub const MAX_TRUNK_HEIGHT: i32 = 32;
/// A crown is 1 to this many layers tall.
pub const MAX_CROWN_HEIGHT: i32 = 16;
/// A crown's top layer is 0 to this many cells above the trunk's last log.
pub const MAX_CROWN_TOP: i32 = 4;
/// A placement's slope limit, in blocks of height difference between the anchor's neighbours.
pub const MAX_SLOPE: i32 = 16;
/// A species' weight in a placement is 1 to this.
pub const MAX_WEIGHT: u32 = 1000;
/// The grid cells a placement may use: each divides 32, so every cell lies in one chunk column.
pub const GRID_CELLS: [i32; 4] = [4, 8, 16, 32];
/// The most tree cells the placements of one biome may draw per chunk column, at their worst
/// (trees per chunk column times each one's largest cell count): a chunk column's view reads
/// its 3×3 neighbours' trees, so this bounds the generator's work and memory per chunk column
/// whatever a pack writes. About twenty times a dense forest of round oaks.
pub const MAX_FEATURE_CELLS: i64 = 65_536;
// The validation messages spell these bounds out (`&'static str`): changing a constant must
// change its message too.
const _: () = assert!(
    MAX_FEATURE_REACH == 32
        && MAX_FEATURE_HEIGHT == 32
        && MAX_SPECIES == 64
        && MAX_PLACEMENTS == 64
        && MAX_PLACEMENT_SPECIES == 16
        && MAX_SOIL == 16
        && MAX_TRUNK_HEIGHT == 32
        && MAX_CROWN_HEIGHT == 16
        && MAX_CROWN_TOP == 4
        && MAX_SLOPE == 16
        && MAX_WEIGHT == 1000
        && MAX_FEATURE_CELLS == 65_536
);

/// `features: (species: [..], placements: [..])`; left out, no feature is generated.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureSettings {
    /// The trees the placements may grow, by name.
    #[serde(default)]
    pub species: Vec<TreeSpecies>,
    /// Where they grow: one entry per biome and grid (a biome may have several).
    #[serde(default)]
    pub placements: Vec<TreePlacement>,
}

/// One kind of tree. Its random choices (heights, radius, skipped leaves) come from position
/// hashes salted by its name, so renaming it changes every such tree.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeSpecies {
    /// `namespace:path`, unique among species and every salt of the file.
    pub name: String,
    /// The trunk's block, by full state key (`mossholm_survival:oak_log[axis=y]`).
    pub log: String,
    /// The crown's block, by full state key.
    pub leaves: String,
    pub trunk: Trunk,
    pub crown: Crown,
}

impl TreeSpecies {
    /// How far the tree reaches sideways from its anchor, at most.
    #[must_use]
    pub fn reach(&self) -> i32 {
        match self.crown {
            Crown::Blob { radius, .. } => radius.max,
        }
    }

    /// The highest offset above its anchor the tree reaches: its tallest trunk's last log
    /// plus its crown's top.
    #[must_use]
    pub fn top_offset(&self) -> i32 {
        let Trunk::Straight { height } = self.trunk;
        let Crown::Blob { top, .. } = self.crown;
        // Saturating: meaningful only on validated settings, never a panic on others.
        height.max.saturating_sub(1).saturating_add(top)
    }

    /// The lowest offset above its anchor its crown can reach: its shortest trunk's last log
    /// plus its top, minus its tallest crown below that.
    #[must_use]
    pub fn crown_bottom_offset(&self) -> i32 {
        let Trunk::Straight { height: trunk } = self.trunk;
        let Crown::Blob { top, height, .. } = self.crown;
        trunk
            .min
            .saturating_sub(1)
            .saturating_add(top)
            .saturating_sub(height.max.saturating_sub(1))
    }

    /// The most cells one tree of the species draws: its tallest trunk and the squares of its
    /// largest radius on every crown layer (a bound, the disks are smaller).
    #[must_use]
    pub fn cells_bound(&self) -> i64 {
        let Trunk::Straight { height: trunk } = self.trunk;
        let Crown::Blob { radius, height, .. } = self.crown;
        let side = 2 * i64::from(radius.max) + 1;
        i64::from(trunk.max).saturating_add(i64::from(height.max).saturating_mul(side * side))
    }
}

/// A trunk shape the engine draws.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Trunk {
    /// One column of logs from the anchor up, `height` logs tall.
    Straight { height: Span },
}

/// A crown shape the engine draws.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Crown {
    /// Layers of leaves around the trunk, `height` layers whose top one sits `top` cells above
    /// the trunk's last log, round in plan, narrower at the top and bottom layers, each outer
    /// cell skipped with probability `skip` (a position hash: the round oak's ragged edge).
    Blob {
        radius: Span,
        height: Span,
        top: i32,
        skip: f32,
    },
}

/// An inclusive range of whole numbers, `(min: 4, max: 6)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub min: i32,
    pub max: i32,
}

/// Where trees grow: a jittered grid over a biome, one candidate anchor per cell.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreePlacement {
    /// A biome of the file's `biomes`, by name.
    pub biome: String,
    /// Name hashed into the world seed for this grid's anchors and choices: renaming it moves
    /// every tree it places. Unique among every salt of the file.
    pub salt: String,
    /// The grid cell's side, in blocks: 4, 8, 16 or 32.
    pub cell: i32,
    /// How far an anchor may move from its cell's centre, 0 to `cell / 2 - 1`: an anchor lies
    /// `cell / 2 - spread` to `cell / 2 + spread - 1` from its cell's origin (`cell / 2` for
    /// 0), so at least one column from its cell's sides: its four neighbours, which the slope
    /// test reads, are in its own chunk column, and two trunks of one grid are at least three
    /// apart (trees of two placements may meet: the generator's merge decides each cell).
    pub spread: i32,
    /// The chance a cell grows a tree, 0 to 1 (before `groves`).
    pub chance: f32,
    /// Groves: the chance is multiplied by this noise mapped from `low` (0) to `high` (1),
    /// clamped; left out, the chance is even.
    pub groves: Option<Groves>,
    /// The largest height difference between the anchor's opposite neighbours, in blocks.
    pub max_slope: i32,
    /// The blocks a tree may stand on (the column's top block), by full state key.
    pub soil: Vec<String>,
    /// The species grown, each with its weight.
    pub species: Vec<SpeciesWeight>,
}

/// A noise that gathers trees into groves.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Groves {
    pub noise: NoiseSettings,
    /// At or below this noise value, no tree.
    pub low: f32,
    /// At or above this noise value, the full chance.
    pub high: f32,
}

/// One species of a placement and how often it is picked.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeciesWeight {
    /// A species of `features.species`, by name.
    pub species: String,
    /// 1 to 1000, relative to the placement's other species.
    pub weight: u32,
}

impl FeatureSettings {
    /// Every salt the features hash into the seed, with its path: species names, placement
    /// salts and grove noises. `validate_worldgen` checks them with the other salts.
    pub(super) fn salts(&self) -> impl Iterator<Item = (String, &String)> {
        let species = self
            .species
            .iter()
            .enumerate()
            .map(|(i, species)| (format!("features.species[{i}].name"), &species.name));
        let placements = self
            .placements
            .iter()
            .enumerate()
            .flat_map(|(i, placement)| {
                let groves = placement.groves.as_ref().map(|groves| {
                    (
                        format!("features.placements[{i}].groves.noise.salt"),
                        &groves.noise.salt,
                    )
                });
                std::iter::once((format!("features.placements[{i}].salt"), &placement.salt))
                    .chain(groves)
            });
        species.chain(placements)
    }

    /// These features with every block name replaced through `canonical`.
    pub(super) fn canonicalize(&mut self, canonical: impl Fn(&str) -> String) {
        for species in &mut self.species {
            species.log = canonical(&species.log);
            species.leaves = canonical(&species.leaves);
        }
        for placement in &mut self.placements {
            for soil in &mut placement.soil {
                *soil = canonical(soil);
            }
        }
    }
}

/// Pushes every violation of the features' rules onto `errors` (salts are checked by
/// `validate_worldgen` with the file's others).
pub(super) fn validate_features(
    features: &FeatureSettings,
    biomes: &[BiomeSettings],
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let out_of_range = |errors: &mut Vec<ContentError>, at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    let check_block = |errors: &mut Vec<ContentError>, at: String, name: &String| {
        if registry.id_of(name).is_none() {
            errors.push(ContentError::UnknownBlock {
                at,
                name: name.clone(),
            });
        }
    };
    let span_in = |span: Span, low: i32, high: i32| {
        low <= span.min && span.min <= span.max && span.max <= high
    };

    if features.species.len() > MAX_SPECIES {
        out_of_range(errors, "features.species".into(), "at most 64 species");
    }
    let mut species_names = BTreeSet::new();
    for (i, species) in features.species.iter().enumerate() {
        let at = |what: &str| format!("features.species[{i}].{what}");
        // Its validity as an id and its uniqueness among every salt: `validate_worldgen`.
        species_names.insert(species.name.as_str());
        check_block(errors, at("log"), &species.log);
        for (field, name) in [("log", &species.log), ("leaves", &species.leaves)] {
            if registry.id_of(name) == Some(BlockId::AIR) {
                out_of_range(errors, at(field), "a block other than air");
            }
        }
        check_block(errors, at("leaves"), &species.leaves);
        let Trunk::Straight { height: trunk } = species.trunk;
        if !span_in(trunk, 1, MAX_TRUNK_HEIGHT) {
            out_of_range(errors, at("trunk.height"), "1 <= min <= max <= 32");
        }
        let Crown::Blob {
            radius,
            height,
            top,
            skip,
        } = species.crown;
        if !span_in(radius, 1, MAX_FEATURE_REACH) {
            out_of_range(
                errors,
                at("crown.radius"),
                "1 <= min <= max <= 32 (the reach)",
            );
        }
        if !span_in(height, 1, MAX_CROWN_HEIGHT) {
            out_of_range(errors, at("crown.height"), "1 <= min <= max <= 16");
        }
        if !(0..=MAX_CROWN_TOP).contains(&top) {
            out_of_range(errors, at("crown.top"), "0 to 4");
        }
        if !(skip.is_finite() && (0.0..=1.0).contains(&skip)) {
            out_of_range(errors, at("crown.skip"), "a number from 0 to 1");
        }
        // The box, once its parts are in range (otherwise the sums mean nothing).
        let parts_valid = span_in(trunk, 1, MAX_TRUNK_HEIGHT)
            && span_in(height, 1, MAX_CROWN_HEIGHT)
            && (0..=MAX_CROWN_TOP).contains(&top);
        if parts_valid && species.top_offset() >= MAX_FEATURE_HEIGHT {
            out_of_range(
                errors,
                at("trunk.height"),
                "a tree at most 32 blocks tall (trunk height.max + crown top)",
            );
        }
        if parts_valid && species.crown_bottom_offset() < 1 {
            out_of_range(
                errors,
                at("crown.height"),
                "a crown above its anchor (height.max <= trunk height.min + top - 1)",
            );
        }
    }

    if features.placements.len() > MAX_PLACEMENTS {
        out_of_range(
            errors,
            "features.placements".into(),
            "at most 64 placements",
        );
    }
    for (i, placement) in features.placements.iter().enumerate() {
        let at = |what: &str| format!("features.placements[{i}].{what}");
        if !biomes.iter().any(|biome| biome.name == placement.biome) {
            errors.push(ContentError::UnknownName {
                at: at("biome"),
                kind: "biome",
                name: placement.biome.clone(),
            });
        }
        if !GRID_CELLS.contains(&placement.cell) {
            out_of_range(errors, at("cell"), "4, 8, 16 or 32");
        } else if !(0..placement.cell / 2).contains(&placement.spread) {
            out_of_range(
                errors,
                at("spread"),
                "0 to cell / 2 - 1 (anchors in their cell, trunks apart)",
            );
        }
        if !(placement.chance.is_finite() && (0.0..=1.0).contains(&placement.chance)) {
            out_of_range(errors, at("chance"), "a number from 0 to 1");
        }
        if let Some(groves) = &placement.groves {
            check_noise(
                errors,
                |what| at(&format!("groves.noise.{what}")),
                &groves.noise,
            );
            if !(groves.low.is_finite() && groves.high.is_finite() && groves.low < groves.high) {
                out_of_range(errors, at("groves"), "finite numbers with low < high");
            }
        }
        if !(0..=MAX_SLOPE).contains(&placement.max_slope) {
            out_of_range(errors, at("max_slope"), "0 to 16");
        }
        if placement.soil.is_empty() {
            errors.push(ContentError::EmptyTable(at("soil")));
        } else if placement.soil.len() > MAX_SOIL {
            out_of_range(errors, at("soil"), "at most 16 blocks");
        }
        for (j, soil) in placement.soil.iter().enumerate() {
            check_block(errors, at(&format!("soil[{j}]")), soil);
        }
        if placement.species.is_empty() {
            errors.push(ContentError::EmptyTable(at("species")));
        } else if placement.species.len() > MAX_PLACEMENT_SPECIES {
            out_of_range(errors, at("species"), "at most 16 species");
        }
        let mut named = BTreeSet::new();
        for (j, entry) in placement.species.iter().enumerate() {
            let at = |what: &str| at(&format!("species[{j}].{what}"));
            if !species_names.contains(entry.species.as_str()) {
                errors.push(ContentError::UnknownName {
                    at: at("species"),
                    kind: "species",
                    name: entry.species.clone(),
                });
            } else if !named.insert(entry.species.as_str()) {
                errors.push(ContentError::DuplicateId {
                    at: at("species"),
                    name: entry.species.clone(),
                });
            }
            if !(1..=MAX_WEIGHT).contains(&entry.weight) {
                out_of_range(errors, at("weight"), "1 to 1000");
            }
        }
    }

    // The work bound, per biome, from the placements whose cell and species are valid.
    for biome in biomes {
        let cells: i64 = features
            .placements
            .iter()
            .filter(|p| p.biome == biome.name && GRID_CELLS.contains(&p.cell))
            .map(|p| {
                let per_side = i64::from(32 / p.cell);
                let worst = p
                    .species
                    .iter()
                    .filter_map(|w| features.species.iter().find(|s| s.name == w.species))
                    .map(TreeSpecies::cells_bound)
                    .max()
                    .unwrap_or(0);
                (per_side * per_side).saturating_mul(worst)
            })
            .fold(0, i64::saturating_add);
        if cells > MAX_FEATURE_CELLS {
            out_of_range(
                errors,
                format!("features.placements (biome {})", biome.name),
                "at most 65536 tree cells per chunk column of a biome (trees per chunk column × cells per tree)",
            );
        }
    }
}

#[cfg(test)]
mod tests;
