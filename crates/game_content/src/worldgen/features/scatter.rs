//! Small things strewn over the ground, block column by block column (`features.scatters`): where
//! a placement sows one feature per cell of its grid, a scatter asks every column of its biomes
//! for a **stack** of one block, one cell high or more. On the ground, or on the sea.

use std::collections::BTreeSet;

use game_voxel::{BlockId, BlockRegistry, Cell, fluid::FluidState};
use serde::Deserialize;

use super::{Groves, MAX_FEATURE_HEIGHT, MAX_GROUND, MAX_WEIGHT, Span};
use crate::ContentError;
use crate::worldgen::validate::{check_block, check_noise};
use crate::worldgen::{BiomeSettings, MAX_BIOME_DEPTH, MAX_BIOMES, ROCK};

/// At most this many scatters, and stacks in one: each column of a biome walks them.
pub const MAX_SCATTERS: usize = 64;
pub const MAX_STACKS: usize = 16;
// The messages spell these out.
const _: () = assert!(
    MAX_SCATTERS == 64
        && MAX_STACKS == 16
        && MAX_GROUND == 16
        && MAX_WEIGHT == 1000
        && MAX_FEATURE_HEIGHT == 32
        && MAX_BIOME_DEPTH == 1024
        && MAX_BIOMES == 256
);

/// One scatter. A block column holds one stack on its ground and one on the sea at most, each of
/// the first scatter in the file that leaves one there; a stack stops under the first cell a
/// feature takes, and gives up when that leaves it less than its lowest height.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureScatter {
    /// Name hashed into the world seed for its draws: renaming it moves everything it strews.
    /// Unique among every salt of the file.
    pub salt: String,
    /// The biomes it covers, by name or by tag (`"#ns:tag"`).
    pub biomes: Vec<String>,
    /// The blocks it may lie on or over (the column's top block), by full state key, `"rock"` for every rock of the
    /// land; left out, any.
    #[serde(default)]
    pub ground: Vec<String>,
    /// The chance of each block column, 0 to 1 (before `groves`).
    pub chance: f32,
    /// Patches: the chance is multiplied by this noise mapped from `low` (0) to `high` (1),
    /// clamped; left out, the chance is even.
    #[serde(default)]
    pub groves: Option<Groves>,
    /// How many cells of the sea lie over the ground (1 to [`MAX_BIOME_DEPTH`]: nowhere in a world
    /// without one); left out, only ground without any.
    #[serde(default)]
    pub depth: Option<Span>,
    /// Where its stacks start.
    #[serde(default)]
    pub on: ScatterBase,
    /// What it may leave in a column, one of them drawn by weight.
    pub stacks: Vec<ScatterStack>,
}

/// Where a stack's lowest cell is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScatterBase {
    /// The cell over the ground. Under the sea a stack never leaves it.
    #[default]
    Ground,
    /// The highest cell of the sea: a sheet over it. Needs a `depth`.
    SeaTop,
    /// The cell over the sea: what floats on it. Needs a `depth`.
    OverSea,
}

/// What a scatter leaves in a block column.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScatterStack {
    /// The block, by full state key.
    pub block: String,
    /// Another block for its highest cell, by full state key; left out, the same.
    #[serde(default)]
    pub top: Option<String>,
    /// How many cells high, 1 to 32; left out, one.
    #[serde(default = "one")]
    pub height: Span,
    /// 1 to 1000, relative to the scatter's other stacks.
    pub weight: u32,
}

fn one() -> Span {
    Span { min: 1, max: 1 }
}

/// Pushes every violation of the scatters' rules onto `errors` (salts are checked with the file's
/// others): biomes that exist, chances, a depth where the sea is needed, blocks of one cell, and
/// under the sea none that would leave a hole in it.
pub(super) fn validate_scatters(
    scatters: &[FeatureScatter],
    biomes: &[BiomeSettings],
    sea: Option<&str>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let mut out_of_range = |at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    if scatters.len() > MAX_SCATTERS {
        out_of_range("features.scatters".into(), "at most 64 scatters");
    }
    // A sea of what is no fluid is refused at its own path, once.
    let source = sea
        .and_then(|name| registry.resolve_name(name))
        .and_then(|key| registry.id_of(&key))
        .filter(|&id| registry.fluid(id).is_some_and(FluidState::is_source));
    for (i, scatter) in scatters.iter().enumerate() {
        let at = |what: &str| format!("features.scatters[{i}].{what}");
        let mut out_of_range = |at: String, expected: &'static str| {
            errors.push(ContentError::OutOfRange { at, expected });
        };
        if !(scatter.chance.is_finite() && (0.0..=1.0).contains(&scatter.chance)) {
            out_of_range(at("chance"), "a number from 0 to 1");
        }
        if scatter.ground.len() > MAX_GROUND {
            out_of_range(at("ground"), "at most 16 blocks");
        }
        if scatter.biomes.len() > MAX_BIOMES {
            out_of_range(at("biomes"), "at most 256 biomes");
        }
        match scatter.depth {
            Some(Span { min, max }) if !(1 <= min && min <= max && max <= MAX_BIOME_DEPTH) => {
                out_of_range(at("depth"), "1 to 1024, min <= max");
            }
            None if scatter.on != ScatterBase::Ground => {
                out_of_range(at("on"), "`ground` without a `depth`");
            }
            _ => {}
        }
        if let Some(groves) = &scatter.groves {
            if !(groves.low.is_finite() && groves.high.is_finite() && groves.low < groves.high) {
                out_of_range(at("groves"), "finite numbers with low < high");
            }
            check_noise(
                errors,
                |what| at(&format!("groves.noise.{what}")),
                &groves.noise,
            );
        }
        for (what, empty) in [
            ("biomes", scatter.biomes.is_empty()),
            ("stacks", scatter.stacks.is_empty()),
        ] {
            if empty {
                errors.push(ContentError::EmptyTable(at(what)));
            }
        }
        if scatter.stacks.len() > MAX_STACKS {
            errors.push(ContentError::OutOfRange {
                at: at("stacks"),
                expected: "at most 16 stacks",
            });
        }
        let mut named = BTreeSet::new();
        for (j, name) in scatter.biomes.iter().enumerate() {
            let at = at(&format!("biomes[{j}]"));
            if !biomes.iter().any(|biome| biome.is_named(name)) {
                errors.push(ContentError::UnknownName {
                    at,
                    kind: "biome",
                    name: name.clone(),
                });
            } else if !named.insert(name.as_str()) {
                errors.push(ContentError::DuplicateId {
                    at,
                    name: name.clone(),
                });
            }
        }
        for (j, ground) in scatter.ground.iter().enumerate() {
            if ground != ROCK {
                check_block(errors, at(&format!("ground[{j}]")), ground, registry);
            }
        }
        // Its cells are the sea's own, but over it.
        let drowned =
            source.filter(|_| scatter.depth.is_some() && scatter.on != ScatterBase::OverSea);
        for (j, stack) in scatter.stacks.iter().enumerate() {
            let at = |what: &str| at(&format!("stacks[{j}].{what}"));
            for (what, name) in std::iter::once(("block", &stack.block))
                .chain(stack.top.as_ref().map(|top| ("top", top)))
            {
                check_block(errors, at(what), name, registry);
                let Some(id) = registry.id_of(name) else {
                    continue;
                };
                let expected = if id == BlockId::AIR {
                    "a block other than air"
                } else if drowned.is_some_and(|source| {
                    !registry.fits_fluid(Cell::single(id), source)
                        && !registry.collision(id).is_full()
                }) {
                    "under the sea, a full cube or a block that holds its fluid (`holds_fluid`)"
                } else {
                    continue;
                };
                errors.push(ContentError::OutOfRange {
                    at: at(what),
                    expected,
                });
            }
            let Span { min, max } = stack.height;
            if !(1 <= min && min <= max && max <= MAX_FEATURE_HEIGHT) {
                errors.push(ContentError::OutOfRange {
                    at: at("height"),
                    expected: "1 to 32, min <= max",
                });
            }
            if !(1..=MAX_WEIGHT).contains(&stack.weight) {
                errors.push(ContentError::OutOfRange {
                    at: at("weight"),
                    expected: "1 to 1000",
                });
            }
        }
    }
}
