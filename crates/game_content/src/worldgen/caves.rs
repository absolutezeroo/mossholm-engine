//! The `caves` section of `worldgen.ron` (ADR 0015 caves amendment, plan `docs/specs/caves.md`,
//! step C1): where caves may be (a band below each column's own terrain, an optional region
//! mask) and the engine kinds that carve them (`tunnels`, `noodles`, `chambers`, `pillars`),
//! each with bounded parameters. This module parses and validates them; `game_worldgen` carves.
//!
//! A cell is cave air when it lies in the band, the region mask lets caves there, at least one
//! carving term (`tunnels`, `noodles`, `chambers`) opens it, and no `pillars` term keeps it.
//! Every noise is 3D, sampled on the generator's 4×8×4 lattice with its height scaled by the
//! term's `y_scale` (below 1 stretches shapes vertically), then interpolated per voxel.

use game_voxel::{WORLD_MAX_Y, WORLD_MIN_Y};
use serde::Deserialize;

use super::validate::{check_mask, check_noise};
use super::{BiomeSettings, FieldGraph, GeologySettings, NoiseSettings};
use crate::ContentError;

mod biomes;
mod entrances;
mod pools;

pub use biomes::{
    CaveBiome, CaveClimate, CaveColumn, CaveCover, CaveDepth, CaveFormation, CaveLength,
    CavePatches, CaveScatter, CaveSurface, MAX_CAVE_BIOMES, MAX_CAVE_COLUMNS, MAX_CAVE_DEPTH,
    MAX_CAVE_FORMATIONS, MAX_CAVE_SCATTERS, MAX_COLUMN_LENGTH, MAX_FORMATION_RADIUS,
    MAX_FORMATION_SINK, MAX_FORMATION_TIERS, MAX_GLOW_CHANCE, column_reach,
};
pub use entrances::{
    CaveEntrances, ENTRANCE_CELLS, MAX_ENTRANCE_DEPTH, MAX_ENTRANCE_RADIUS, MAX_ENTRANCE_SEARCH,
};

pub use pools::{CavePools, MAX_CAVE_POOLS, PoolSurfaces};

/// At most this many terms: the generator samples each term's noises for every cave chunk.
pub const MAX_CAVE_TERMS: usize = 8;
/// A term's finest octave is at least this many blocks long, vertically scaled: the lattice
/// samples every 4 blocks across and 8 up, so a finer octave is lost (or aliased) between its
/// nodes.
pub const MIN_CAVE_WAVELENGTH: f32 = 16.0;
/// The most blocks the band keeps between caves and each column's own terrain band.
pub const MAX_CAVE_CLEARANCE: i32 = 64;
/// The most blocks over which chambers grow to full size below the band's top.
pub const MAX_CAVE_TAPER: i32 = 256;
/// The most noise octaves all the terms sample together (a chunk in the band samples each
/// octave at about 400 lattice nodes): the work bound of a pack, about three times a dense
/// set of every kind.
pub const MAX_CAVE_OCTAVES: u32 = 32;
/// The most noise octaves behind every `where` and `also` of the caves together: a chunk column asks each at the
/// corners of squares of 16 blocks.
pub const MAX_CAVE_FIELD_OCTAVES: u32 = 192;
// The validation messages spell these bounds out (`&'static str`): changing a constant must
// change its message too.
const _: () = assert!(
    MAX_CAVE_TERMS == 8
        && MAX_CAVE_CLEARANCE == 64
        && MAX_CAVE_TAPER == 256
        && MAX_CAVE_OCTAVES == 32
        && MAX_CAVE_FIELD_OCTAVES == 192
);

/// `caves: (band: (..), region: .., terms: [..])`; left out, no cave is carved.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveSettings {
    /// The heights caves may reach.
    pub band: CaveBand,
    /// Caves only where this noise is above its threshold; `None`: everywhere in the band.
    pub region: Option<CaveRegion>,
    /// What carves the caves, or keeps rock in them.
    pub terms: Vec<CaveTerm>,
    /// What caves look like by depth and climate; none: bare rock everywhere.
    #[serde(default)]
    pub biomes: Vec<CaveBiome>,
    /// Sited descents from the surface into the caves; none: caves stay sealed.
    #[serde(default)]
    pub entrances: Option<CaveEntrances>,
    /// Still fluid lying in the caves; none: dry caves.
    #[serde(default)]
    pub pools: Vec<CavePools>,
}

/// Where caves may be in each column: from `bottom` up to `clearance` blocks below the bottom
/// of the column's own terrain band, so a cave never reaches its column's top (sealed from
/// above; a lower neighbour's cliff may still open into it).
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveBand {
    /// The lowest y a cave may reach: above the floor layers, inside the world.
    pub bottom: i32,
    /// Blocks of rock kept between caves and the terrain band: 1 to 64 (the band's own bottom
    /// block may be air: a clearance of at least one keeps every column's top block).
    pub clearance: i32,
}

/// A slow 2D noise gating caves per block column: whole regions without any cave stay
/// uniform solid terrain (the main dial of the chunks caves cost).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaveRegion {
    /// One value for each block column.
    pub noise: NoiseSettings,
    /// Caves where the noise is above this, -1 to 1.
    pub threshold: f32,
    /// A field: caves where it is above 0 too, whatever the noise. It is read as a term's `where`.
    #[serde(default)]
    pub also: Option<String>,
}

/// One engine kind that carves (or keeps) cave cells.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CaveTerm {
    /// Spaghetti: where two independent noises are both near zero, a tube along the line their
    /// zero sheets share (`max(|a|, |b|) < width`).
    Tunnels {
        /// The first of the two noises.
        a: NoiseSettings,
        /// The second one, with a salt of its own.
        b: NoiseSettings,
        /// Height scale of both noises: 0.25 to 4.
        y_scale: f32,
        /// How near zero: 0 to 0.5 (wider tubes).
        width: f32,
        /// A field: this term is only where it is above 0, read each 16 blocks and straight between. It may read the
        /// biomes and the provinces, not the courses. Left out, everywhere.
        #[serde(default, rename = "where")]
        mask: Option<String>,
    },
    /// Thin tunnels in patches: tunnels where a third noise, `gate`, is above `gate_threshold`.
    Noodles {
        /// The first of the two noises whose shared zeros are the tunnels.
        a: NoiseSettings,
        /// The second one, with a salt of its own.
        b: NoiseSettings,
        /// The noise that says where these tunnels are.
        gate: NoiseSettings,
        /// -1 to 1.
        gate_threshold: f32,
        /// Height scale of the noises: 0.25 to 4.
        y_scale: f32,
        /// How near zero both must be, above 0 to 0.5: more makes wider tunnels.
        width: f32,
        /// A field: this term is only where it is above 0, read each 16 blocks and straight between. It may read the
        /// biomes and the provinces, not the courses. Left out, everywhere.
        #[serde(default, rename = "where")]
        mask: Option<String>,
    },
    /// Large cavities ("cheese"): where a noise is above `threshold`, the threshold rising to 1
    /// over the `taper` blocks below the band's top, so chambers shrink toward the surface.
    Chambers {
        /// A cavity is where it is high: its `period` is their size.
        noise: NoiseSettings,
        /// Height scale of the noise, 0.25 to 4: above 1, flatter cavities.
        y_scale: f32,
        /// -1 to 1.
        threshold: f32,
        /// 0 to 256 blocks.
        taper: i32,
        /// A field: this term is only where it is above 0, read each 16 blocks and straight between. It may read the
        /// biomes and the provinces, not the courses. Left out, everywhere.
        #[serde(default, rename = "where")]
        mask: Option<String>,
    },
    /// Rock kept inside caves where a noise is above `threshold`: columns and ribs.
    Pillars {
        /// Rock stays where it is high: its `period` is the pillars' size.
        noise: NoiseSettings,
        /// Height scale of the noise, 0.25 to 4: below 1, taller pillars.
        y_scale: f32,
        /// -1 to 1.
        threshold: f32,
        /// A field: this term is only where it is above 0, read each 16 blocks and straight between. It may read the
        /// biomes and the provinces, not the courses. Left out, everywhere.
        #[serde(default, rename = "where")]
        mask: Option<String>,
    },
}

impl CaveTerm {
    /// Its noises, with their field names.
    #[must_use]
    pub fn noises(&self) -> Vec<(&'static str, &NoiseSettings)> {
        match self {
            Self::Tunnels { a, b, .. } => vec![("a", a), ("b", b)],
            Self::Noodles { a, b, gate, .. } => vec![("a", a), ("b", b), ("gate", gate)],
            Self::Chambers { noise, .. } | Self::Pillars { noise, .. } => vec![("noise", noise)],
        }
    }

    /// Its kind's name, as written in the file.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Tunnels { .. } => "tunnels",
            Self::Noodles { .. } => "noodles",
            Self::Chambers { .. } => "chambers",
            Self::Pillars { .. } => "pillars",
        }
    }

    /// The field that says where it is.
    #[must_use]
    pub fn mask(&self) -> Option<&String> {
        match self {
            Self::Tunnels { mask, .. }
            | Self::Noodles { mask, .. }
            | Self::Chambers { mask, .. }
            | Self::Pillars { mask, .. } => mask.as_ref(),
        }
    }

    /// Its noises' height scale.
    #[must_use]
    pub fn y_scale(&self) -> f32 {
        match self {
            Self::Tunnels { y_scale, .. }
            | Self::Noodles { y_scale, .. }
            | Self::Chambers { y_scale, .. }
            | Self::Pillars { y_scale, .. } => *y_scale,
        }
    }
}

impl CaveSettings {
    /// Every salt the caves hash into the seed, with its path: the region's and each term's
    /// noises. `validate_worldgen` checks them with the other salts.
    pub(super) fn salts(&self) -> Vec<(String, &String)> {
        let region = self
            .region
            .as_ref()
            .map(|region| ("caves.region.noise.salt".to_owned(), &region.noise.salt));
        let terms = self.terms.iter().enumerate().flat_map(|(i, term)| {
            let kind = term.kind();
            term.noises().into_iter().map(move |(field, noise)| {
                (format!("caves.terms[{i}].{kind}.{field}.salt"), &noise.salt)
            })
        });
        region
            .into_iter()
            .chain(terms)
            .chain(biomes::salts(&self.biomes))
            .chain(pools::salts(&self.pools))
            .chain(
                self.entrances
                    .iter()
                    .map(|e| ("caves.entrances.salt".to_owned(), &e.salt)),
            )
            .collect()
    }
}

/// The finest octave's wavelength of `noise` in blocks, its height scaled by `y_scale` (the
/// shortest of the across and the scaled vertical one); `None` when not finite.
fn finest_wavelength(noise: &NoiseSettings, y_scale: f32) -> Option<f32> {
    let mut period = noise.period;
    for _ in 1..noise.octaves.min(super::MAX_OCTAVES) {
        period /= noise.lacunarity;
    }
    // Vertically the noise varies `1 / y_scale` times faster than across in blocks.
    let shortest = period.min(period / y_scale.max(f32::MIN_POSITIVE));
    shortest.is_finite().then_some(shortest)
}

/// What of the rest of the settings the caves read.
#[derive(Clone, Copy)]
pub(super) struct Land<'a> {
    /// `None` when it is refused: its errors are already listed.
    pub graph: Option<&'a FieldGraph>,
    pub biomes: &'a [BiomeSettings],
    pub geology: Option<&'a GeologySettings>,
}

/// Pushes every violation of the caves' rules onto `errors` (salts are checked by
/// `validate_worldgen` with the file's others). `floor` is the lowest y a cave may reach: above
/// the floor layers when the file has a floor.
pub(super) fn validate_caves(
    caves: &CaveSettings,
    floor: i32,
    land: Land<'_>,
    registry: &game_voxel::BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let band = caves.band;
    if !(floor..WORLD_MAX_Y).contains(&band.bottom) {
        push(
            errors,
            "caves.band.bottom".into(),
            "a height inside the world, above the floor layers",
        );
    }
    if !(1..=MAX_CAVE_CLEARANCE).contains(&band.clearance) {
        push(errors, "caves.band.clearance".into(), "1 to 64");
    }
    let unit = |v: f32| v.is_finite() && (-1.0..=1.0).contains(&v);
    if let Some(region) = &caves.region {
        check_noise(
            errors,
            |what| format!("caves.region.noise.{what}"),
            &region.noise,
        );
        if !unit(region.threshold) {
            push(
                errors,
                "caves.region.threshold".into(),
                "a number from -1 to 1",
            );
        }
        check_mask(
            errors,
            "caves.region.also".into(),
            region.also.as_ref(),
            land.graph,
        );
    }
    if caves.terms.is_empty() {
        errors.push(ContentError::EmptyTable("caves.terms".into()));
    } else if caves.terms.len() > MAX_CAVE_TERMS {
        push(errors, "caves.terms".into(), "at most 8 terms");
    }
    for (i, term) in caves.terms.iter().enumerate() {
        let kind = term.kind();
        let at = |what: &str| format!("caves.terms[{i}].{kind}.{what}");
        check_mask(errors, at("where"), term.mask(), land.graph);
        let y_scale = term.y_scale();
        let y_valid = y_scale.is_finite() && (0.25..=4.0).contains(&y_scale);
        if !y_valid {
            push(errors, at("y_scale"), "a number from 0.25 to 4");
        }
        for (field, noise) in term.noises() {
            let before = errors.len();
            check_noise(errors, |what| at(&format!("{field}.{what}")), noise);
            // Only a valid noise has a meaningful wavelength.
            // Each octave at most as long as the one before: the finest is the last.
            if errors.len() == before && noise.lacunarity < 1.0 {
                push(
                    errors,
                    at(&format!("{field}.lacunarity")),
                    "at least 1 (cave octaves grow finer)",
                );
            }
            let valid = errors.len() == before;
            if valid
                && y_valid
                && finest_wavelength(noise, y_scale).is_none_or(|w| w < MIN_CAVE_WAVELENGTH)
            {
                push(
                    errors,
                    at(&format!("{field}.period")),
                    "a finest octave of at least 16 blocks, vertically scaled (period / lacunarity^(octaves - 1), divided by y_scale when above 1)",
                );
            }
        }
        match term {
            CaveTerm::Tunnels { width, .. } | CaveTerm::Noodles { width, .. }
                if !(width.is_finite() && *width > 0.0 && *width <= 0.5) =>
            {
                push(errors, at("width"), "a number above 0, at most 0.5");
            }
            _ => {}
        }
        match term {
            CaveTerm::Noodles { gate_threshold, .. } if !unit(*gate_threshold) => {
                push(errors, at("gate_threshold"), "a number from -1 to 1");
            }
            CaveTerm::Chambers {
                threshold, taper, ..
            } => {
                if !unit(*threshold) {
                    push(errors, at("threshold"), "a number from -1 to 1");
                }
                if !(0..=MAX_CAVE_TAPER).contains(taper) {
                    push(errors, at("taper"), "0 to 256");
                }
            }
            CaveTerm::Pillars { threshold, .. } if !unit(*threshold) => {
                push(errors, at("threshold"), "a number from -1 to 1");
            }
            _ => {}
        }
    }
    let octaves: u32 = caves
        .terms
        .iter()
        .flat_map(|term| term.noises().into_iter().map(|(_, noise)| noise.octaves))
        .sum();
    if octaves > MAX_CAVE_OCTAVES {
        push(
            errors,
            "caves.terms".into(),
            "at most 32 noise octaves over all the terms (the work of a chunk)",
        );
    }
    if !caves
        .terms
        .iter()
        .any(|term| !matches!(term, CaveTerm::Pillars { .. }))
        && !caves.terms.is_empty()
    {
        push(
            errors,
            "caves.terms".into(),
            "at least one term that carves (tunnels, noodles or chambers)",
        );
    }
    biomes::validate(&caves.biomes, land, registry, errors);
    if let Some(entrances) = &caves.entrances {
        entrances::validate(entrances, errors);
    }
    pools::validate(&caves.pools, land.graph, registry, errors);
    check_told(caves, land.graph, errors);
}

/// What the conditions ask together: each asks its own field, and is counted for it.
fn check_told(caves: &CaveSettings, graph: Option<&FieldGraph>, errors: &mut Vec<ContentError>) {
    let Some(graph) = graph else {
        return;
    };
    let told = caves.terms.iter().filter_map(CaveTerm::mask);
    let told = told.chain(
        caves
            .region
            .iter()
            .filter_map(|region| region.also.as_ref()),
    );
    let told = told.chain(caves.pools.iter().filter_map(|pool| pool.mask.as_ref()));
    let nodes = told.filter_map(|name| graph.field(name));
    let octaves: u32 = nodes.map(|node| graph.octaves_behind(&[node])).sum();
    if octaves > MAX_CAVE_FIELD_OCTAVES {
        push(
            errors,
            "caves".into(),
            "at most 192 noise octaves in all behind the fields of `where` and `also`",
        );
    }
}

fn push(errors: &mut Vec<ContentError>, at: String, expected: &'static str) {
    errors.push(ContentError::OutOfRange { at, expected });
}

/// The lowest y caves may reach in a world whose floor is `floor_layers` thick: above the
/// floor, and never the world's lowest layer (a cave there would open onto the void).
#[must_use]
pub fn cave_floor(floor_layers: Option<i32>) -> i32 {
    WORLD_MIN_Y + floor_layers.unwrap_or(0).max(1)
}

#[cfg(test)]
mod tests;
