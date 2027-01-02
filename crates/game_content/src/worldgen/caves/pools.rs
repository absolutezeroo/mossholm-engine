//! Cave pools (ADR 0047): the optional `pools` of the `caves` section.
//! A pool family lays still fluid in the caves at a series of heights. At each height a slow 2D
//! noise says where: a bowl, deepest where the noise is highest, its fluid held by rock left
//! uncarved on its sides and under it, so nothing generated can flow (`game_worldgen` keeps
//! that by construction).

use game_voxel::{BlockRegistry, WORLD_MAX_Y, WORLD_MIN_Y};
use serde::Deserialize;

use super::super::validate::{check_mask, check_noise, check_source};
use super::{FieldGraph, NoiseSettings};
use crate::ContentError;

/// At most this many pool families.
pub const MAX_CAVE_POOLS: usize = 8;
/// The deepest bowl, in blocks.
pub const MAX_POOL_DEPTH: i32 = 32;
/// The thickest rock kept under a pool, in blocks.
pub const MAX_POOL_BED: i32 = 4;
/// The least blocks between two heights of one family: what bounds the noises one chunk samples.
pub const MIN_POOL_SPACING: i32 = 16;
// The validation messages spell these bounds out (`&'static str`).
const _: () = assert!(
    MAX_CAVE_POOLS == 8 && MAX_POOL_DEPTH == 32 && MAX_POOL_BED == 4 && MIN_POOL_SPACING == 16
);

/// `(fluid: "ns:fluid", surfaces: (lowest: -180, highest: -20, every: 32), depth: 10, bed: 2,
/// noise: (..), threshold: 0.3, rim: 0.2)`. Where two families meet, the first listed wins.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CavePools {
    /// A block with the `fluid` trait, by name: its source is what lies there.
    pub fluid: String,
    /// The heights the pools' surfaces may be at.
    pub surfaces: PoolSurfaces,
    /// The cells of fluid at a bowl's deepest: 1 to 32.
    pub depth: i32,
    /// The rock kept under the fluid where a cave would open: 1 to 4 blocks.
    pub bed: i32,
    /// Where the pools lie at each height; every height draws its own from this one's salt.
    pub noise: NoiseSettings,
    /// Pools where the noise is above this, -1 to 1.
    pub threshold: f32,
    /// A field: these pools are only where it is above 0, read as a term's `where`. Left out, everywhere.
    #[serde(default, rename = "where")]
    pub mask: Option<String>,
    /// How far above the threshold the noise rises before the bowl is `depth` deep: above 0, at
    /// most 2.
    pub rim: f32,
}

/// The heights of the highest cells of fluid: `lowest`, then one every `every` blocks up to
/// `highest`.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolSurfaces {
    /// The lowest height of a surface, inside the world.
    pub lowest: i32,
    /// No surface is above this height, inside the world.
    pub highest: i32,
    /// At least 16, and more than `depth + bed`.
    pub every: i32,
}

impl CavePools {
    /// The noise octaves that one block column of a box of `height` blocks asks of this family, at the most. Of
    /// numbers out of their bounds too: another check refuses them.
    pub(in crate::worldgen) fn octaves_in(&self, height: f32) -> f32 {
        let PoolSurfaces {
            lowest,
            highest,
            every,
        } = self.surfaces;
        let heights =
            |over: f32| (over / every.max(MIN_POOL_SPACING) as f32).floor().max(0.0) + 1.0;
        let all = heights(highest as f32 - lowest as f32);
        let near = heights(height + self.depth as f32 + self.bed as f32);
        all.min(near) * self.noise.octaves as f32
    }
}

/// Every salt the pools hash into the seed, with its path.
pub(super) fn salts(pools: &[CavePools]) -> impl Iterator<Item = (String, &String)> {
    pools
        .iter()
        .enumerate()
        .map(|(i, pool)| (format!("caves.pools[{i}].noise.salt"), &pool.noise.salt))
}

/// Pushes every violation of the pools' rules onto `errors`.
pub(super) fn validate(
    pools: &[CavePools],
    graph: Option<&FieldGraph>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    if pools.len() > MAX_CAVE_POOLS {
        super::push(errors, "caves.pools".into(), "at most 8 families");
    }
    for (i, pool) in pools.iter().enumerate() {
        let at = |what: &str| format!("caves.pools[{i}].{what}");
        check_source(errors, at("fluid"), &pool.fluid, registry);
        check_noise(errors, |what| at(&format!("noise.{what}")), &pool.noise);
        check_mask(errors, at("where"), pool.mask.as_ref(), graph);
        let mut push = |what: &str, expected| super::push(errors, at(what), expected);
        let PoolSurfaces {
            lowest,
            highest,
            every,
        } = pool.surfaces;
        if !(WORLD_MIN_Y <= lowest && lowest <= highest && highest < WORLD_MAX_Y) {
            push("surfaces", "lowest <= highest, heights inside the world");
        }
        let depth = (1..=MAX_POOL_DEPTH).contains(&pool.depth);
        if !depth {
            push("depth", "1 to 32 blocks");
        }
        let bed = (1..=MAX_POOL_BED).contains(&pool.bed);
        if !bed {
            push("bed", "1 to 4 blocks");
        }
        if every < MIN_POOL_SPACING || (depth && bed && every <= pool.depth + pool.bed) {
            push("surfaces.every", "at least 16, and more than depth + bed");
        }
        if !(pool.threshold.is_finite() && (-1.0..=1.0).contains(&pool.threshold)) {
            push("threshold", "a number from -1 to 1");
        }
        if !(pool.rim.is_finite() && pool.rim > 0.0 && pool.rim <= 2.0) {
            push("rim", "a number above 0, at most 2");
        }
    }
}

#[cfg(test)]
mod tests;
