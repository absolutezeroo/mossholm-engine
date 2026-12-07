//! Per-column terrain: climate → splines → surface height, plus the biome. Computed once
//! per 32×32 chunk column (`ColumnData`) and shared by `Arc` between its 32 vertical chunks
//! through a bounded cache.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use game_voxel::{CHUNK_SIZE, ChunkPos, LocalPos};

use crate::biome::{self, Biome};
use crate::climate::{Climate, ClimateNoise};
use crate::hash;
use crate::noise::Noise2d;
use crate::spline::Spline;

/// Block columns in a chunk column.
pub(crate) const COLUMNS: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;

/// Chunk columns kept by the cache: about 24 KiB each, so about 24 MiB in all.
// ponytail: fixed guess; ADR 0015 leaves the size to be measured with the streaming radius.
const CACHE_CAPACITY: usize = 1024;

/// Continentalness → base surface height (sea level is 0): deep ocean, shelf, shore, low
/// land, inland hills.
const BASE_HEIGHT: [(f32, f32); 7] = [
    (-1.0, -48.0),
    (-0.45, -32.0),
    (-0.2, -6.0),
    (-0.05, 4.0),
    (0.15, 10.0),
    (0.45, 28.0),
    (1.0, 48.0),
];

/// Erosion → height of the detail relief (blocks above and below the base): mountains at
/// low erosion, flat plains at high erosion. W3 reuses it as the density's squash factor.
const ROUGHNESS: [(f32, f32); 5] = [
    (-1.0, 72.0),
    (-0.45, 48.0),
    (-0.15, 16.0),
    (0.15, 6.0),
    (1.0, 3.0),
];

/// Generated data of one block column.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Column {
    /// y of the top solid block.
    pub height: i32,
    pub biome: Biome,
    pub climate: Climate,
}

/// The block columns of one chunk column, with their height bounds for the early exits.
pub(crate) struct ColumnData {
    /// `COLUMNS` entries, indexed like `LocalPos::index` in the y = 0 layer (x + 32 z).
    pub(crate) columns: Box<[Column]>,
    pub(crate) lowest: i32,
    pub(crate) highest: i32,
}

/// Pure function of the seed: block column → `Column`.
pub(crate) struct ColumnSampler {
    climate: ClimateNoise,
    detail: Noise2d,
    base_height: Spline<7>,
    roughness: Spline<5>,
}

impl ColumnSampler {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            climate: ClimateNoise::new(seed),
            // Same salt and settings as the W1 heightmap, now scaled by the roughness.
            detail: Noise2d::fbm(
                hash::splitmix64(seed ^ hash::salt("core:height")),
                1.0 / 128.0,
                4,
            ),
            base_height: Spline::new(BASE_HEIGHT),
            roughness: Spline::new(ROUGHNESS),
        }
    }

    pub(crate) fn sample(&self, x: i32, z: i32) -> Column {
        let climate = self.climate.sample(x, z);
        let base = self.base_height.sample(climate.continentalness);
        let relief = self.detail.sample(x, z) * self.roughness.sample(climate.erosion);
        Column {
            // Within `height_bounds`, so the cast is lossless. `floor` is exact.
            height: (base + relief).floor() as i32,
            biome: biome::nearest(&climate),
            climate,
        }
    }

    /// Bounds of every column's height, from the splines' ranges: the base is within the
    /// base spline's control values, the detail noise within `[-1, 1]`. Float rounding is
    /// monotone, so the bounds computed the same way hold for every rounded sample.
    pub(crate) fn height_bounds(&self) -> (i32, i32) {
        let (base_lo, base_hi) = self.base_height.range();
        let (rough_lo, rough_hi) = self.roughness.range();
        let relief = rough_lo.abs().max(rough_hi.abs());
        (
            (base_lo - relief).floor() as i32,
            (base_hi + relief).floor() as i32,
        )
    }

    fn chunk_column(&self, cx: i32, cz: i32) -> ColumnData {
        let chunk = ChunkPos::new(cx, 0, cz);
        let columns: Box<[Column]> = LocalPos::all()
            .take(COLUMNS)
            .map(|local| {
                let block = chunk.block(local);
                self.sample(block.x, block.z)
            })
            .collect();
        let heights = columns.iter().map(|c| c.height);
        ColumnData {
            lowest: heights.clone().min().unwrap_or(i32::MIN),
            highest: heights.max().unwrap_or(i32::MAX),
            columns,
        }
    }
}

/// Bounded map `(cx, cz)` → `Arc<ColumnData>`, shared by every generating thread.
///
/// The lock is held only for a map lookup or insert, never while computing: two threads
/// may compute the same column at once, and both get the same value (pure function).
// ponytail: one global `Mutex` and FIFO eviction (not LRU). Upgrade to a sharded map or an
// LRU crate if a profile shows contention or recomputation.
#[derive(Default)]
pub(crate) struct ColumnCache(Mutex<CacheInner>);

#[derive(Default)]
struct CacheInner {
    map: HashMap<(i32, i32), Arc<ColumnData>>,
    /// Insertion order, for eviction. Never iterated to produce output.
    order: VecDeque<(i32, i32)>,
}

impl ColumnCache {
    pub(crate) fn get(&self, sampler: &ColumnSampler, cx: i32, cz: i32) -> Arc<ColumnData> {
        let key = (cx, cz);
        if let Some(data) = self.lock().map.get(&key) {
            return Arc::clone(data);
        }
        let data = Arc::new(sampler.chunk_column(cx, cz));
        let mut inner = self.lock();
        if let Some(existing) = inner.map.get(&key) {
            return Arc::clone(existing);
        }
        if inner.order.len() >= CACHE_CAPACITY
            && let Some(oldest) = inner.order.pop_front()
        {
            inner.map.remove(&oldest);
        }
        inner.order.push_back(key);
        inner.map.insert(key, Arc::clone(&data));
        data
    }

    /// A panic while holding the lock cannot leave a wrong entry (entries are inserted
    /// whole), so a poisoned cache is still usable.
    fn lock(&self) -> MutexGuard<'_, CacheInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spline_tables_are_valid() {
        assert!(Spline::new(BASE_HEIGHT).is_valid());
        assert!(Spline::new(ROUGHNESS).is_valid());
        assert!(ROUGHNESS.iter().all(|&(_, y)| y >= 0.0));
    }

    #[test]
    fn heights_stay_within_the_bounds() {
        let sampler = ColumnSampler::new(7);
        let (lo, hi) = sampler.height_bounds();
        assert_eq!((lo, hi), (-120, 120));
        for i in -200..200 {
            // Spread over a large area to meet many climates.
            let column = sampler.sample(i * 331, i * -197);
            assert!((lo..=hi).contains(&column.height), "{column:?}");
        }
    }

    #[test]
    fn cache_is_bounded_and_returns_the_computed_data() {
        let sampler = ColumnSampler::new(7);
        let cache = ColumnCache::default();
        let first = cache.get(&sampler, 0, 0);
        assert!(Arc::ptr_eq(&first, &cache.get(&sampler, 0, 0)));
        for cx in 1..=CACHE_CAPACITY as i32 {
            cache.get(&sampler, cx, 0);
        }
        assert_eq!(cache.lock().map.len(), CACHE_CAPACITY);
        let again = cache.get(&sampler, 0, 0);
        assert!(!Arc::ptr_eq(&first, &again), "evicted then recomputed");
        assert_eq!(first.columns, again.columns);
    }
}
