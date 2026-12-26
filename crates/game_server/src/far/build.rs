//! A tile build (ADR 0046 "Production"), run as a task on the server's generation pool, never
//! in a system: the generator's tile of untouched land (exact at level 1, estimated above:
//! `game_worldgen::TilePath`), then the edited block columns applied over it (the stored
//! surface rows of the tile's chunk columns, read with `ChunkLoads::load_surface`, then this
//! run's entries, copied into the task when it starts), then encoded and compressed.
//!
//! Applying an edited block column ([`apply_edits`]): the sample reading that column takes its
//! top; every sample is raised to the highest edited top inside its cell (the `2^L × 2^L`
//! block columns from its own, `Top::highest`), so builds stay visible at every level and digs
//! at a sample point show. What is known under a sample goes with its top: an edited one has
//! nothing under it, since its row stores the top alone.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use bevy::prelude::*;
use game_persistence::{ChunkLoads, ColumnKey, DbError, SurfaceEntry};
use game_profiler::Measure;
use game_protocol::TilePayload;
use game_voxel::{
    CHUNK_SIZE, SurfaceTile, TILE_SAMPLES, Top,
    far::{MIN_TILE_LEVEL, TileKey, Under},
};
use game_worldgen::{TilePath, WorldGenerator};

use super::rings::tile_columns;

/// A tile of untouched land made, exact (the near ring) or estimated, the edits put over it, and the
/// whole encoded and compressed.
static EXACT: Measure = Measure::new("far.make_exact");
static ESTIMATED: Measure = Measure::new("far.make_estimated");
static EDITS: Measure = Measure::new("far.edits");
static ENCODE: Measure = Measure::new("far.encode");

/// The function that builds a tile of untouched land: the world's own generator in the
/// server, a stand-in in tests. Cheap to clone (an `Arc`). The server builds tiles with a
/// generator of its own, never the chunk generation's (`ChunkGenerator`): the exact path fills
/// its generator's column caches, which must not evict the columns chunk generation needs.
#[derive(Resource, Clone)]
pub struct TileGenerator {
    tile: Arc<dyn Fn(TileKey) -> SurfaceTile + Send + Sync>,
}

impl TileGenerator {
    /// `generator`'s tiles: exact at level 1 (the near ring: every feature), the
    /// estimated surface above (no chunk column sampled, no cache touched).
    #[must_use]
    pub fn new(generator: Arc<WorldGenerator>) -> Self {
        Self::from_fn(move |key| {
            let path = if key.level() == MIN_TILE_LEVEL {
                TilePath::Exact
            } else {
                TilePath::Estimated
            };
            generator.surface_tile(key, path)
        })
    }

    /// Any tile function (tests: a stand-in, or one that blocks).
    pub fn from_fn(tile: impl Fn(TileKey) -> SurfaceTile + Send + Sync + 'static) -> Self {
        Self {
            tile: Arc::new(tile),
        }
    }

    /// Tile `key` of untouched land, on the calling thread.
    pub(crate) fn tile(&self, key: TileKey) -> SurfaceTile {
        (self.tile)(key)
    }
}

/// Edited block columns by chunk column: each entry's index in its chunk column (`x + 32 z`)
/// and top.
pub(crate) type ColumnEntries = Vec<((i32, i32), Vec<(u16, Top)>)>;

/// What a build ended with.
pub(crate) enum Built {
    /// The tile's compressed bytes; `unreadable` when a stored row of its chunk columns could
    /// not be read (built without the stored rows: the database is damaged there).
    Tile {
        payload: Arc<TilePayload>,
        unreadable: Option<String>,
    },
    /// The stored rows could not be read for a passing reason: built again later, never cached
    /// without them.
    Retry(String),
    /// A bug (the generator panicked, or the tile did not fit a payload): never sent this run.
    Failed(String),
}

/// A finished build: its tile, the revision it was started at, and the result.
pub(crate) struct BuildOutcome {
    pub key: TileKey,
    pub revision: u32,
    pub built: Built,
}

/// Builds tile `key` at `revision`: `generator`'s tile, the stored surface rows of its chunk
/// columns (`loads`; none without a world database), then `run`, this run's edited entries
/// (applied after the stored ones: they are newer). For the generation pool, never a system.
pub(crate) async fn build_tile(
    key: TileKey,
    revision: u32,
    generator: TileGenerator,
    loads: Option<ChunkLoads>,
    run: ColumnEntries,
) -> BuildOutcome {
    let outcome = |built| BuildOutcome {
        key,
        revision,
        built,
    };
    let (min, max) = tile_columns(key);
    let (stored, unreadable) = match loads {
        None => (Vec::new(), None),
        Some(loads) => match loads.load_surface(min, max).await {
            Ok(rows) => (stored_entries(rows), None),
            Err(error @ DbError::Corrupt { .. }) => (Vec::new(), Some(error.to_string())),
            Err(error @ DbError::InvalidRead(_)) => {
                return outcome(Built::Failed(error.to_string()));
            }
            Err(error) => return outcome(Built::Retry(error.to_string())),
        },
    };
    // A panic fails this tile, not the server; the generator's caches are memos of a pure
    // function whose lock recovers from poisoning (`game_worldgen`).
    let built = catch_unwind(AssertUnwindSafe(|| {
        let make = if key.level() == MIN_TILE_LEVEL {
            &EXACT
        } else {
            &ESTIMATED
        };
        let land = {
            let _scope = make.scope();
            generator.tile(key)
        };
        let tile = {
            let _scope = EDITS.scope();
            apply_edits(&land, key, &stored, &run)
        };
        let _scope = ENCODE.scope();
        let bytes = tile
            .encode_compressed()
            .map_err(|error| error.to_string())?;
        TilePayload::try_from(bytes).map_err(|error| error.to_string())
    }));
    outcome(match built {
        Ok(Ok(payload)) => Built::Tile {
            payload: Arc::new(payload),
            unreadable,
        },
        Ok(Err(error)) => Built::Failed(error),
        Err(_) => Built::Failed("the tile generator panicked".to_owned()),
    })
}

/// The stored rows as [`ColumnEntries`].
fn stored_entries(rows: Vec<(ColumnKey, Vec<SurfaceEntry>)>) -> ColumnEntries {
    rows.into_iter()
        .map(|(column, entries)| {
            (
                (column.x(), column.z()),
                entries
                    .into_iter()
                    .map(|entry| (entry.index, entry.top))
                    .collect(),
            )
        })
        .collect()
}

/// `tile` (tile `key` of untouched land) with the edited block columns of `stored` then `run`
/// applied (a column in both takes `run`'s): a sample whose block column has an entry takes
/// it, then every sample is raised to the highest entry inside its cell. Entries outside the
/// tile change nothing.
#[must_use]
pub(crate) fn apply_edits(
    tile: &SurfaceTile,
    key: TileKey,
    stored: &ColumnEntries,
    run: &ColumnEntries,
) -> SurfaceTile {
    let mut edited: BTreeMap<(i32, i32), Top> = BTreeMap::new();
    for ((cx, cz), entries) in stored.iter().chain(run) {
        for &(index, top) in entries {
            let (lx, lz) = (i32::from(index) % CHUNK_SIZE, i32::from(index) / CHUNK_SIZE);
            let column = (
                cx.saturating_mul(CHUNK_SIZE).saturating_add(lx),
                cz.saturating_mul(CHUNK_SIZE).saturating_add(lz),
            );
            edited.insert(column, top);
        }
    }
    if edited.is_empty() {
        return tile.clone();
    }
    let (ox, oz) = key.origin();
    let cell = key.cell();
    let samples = i32::try_from(TILE_SAMPLES).unwrap_or(i32::MAX);
    // Each entry's sample, and whether the entry is the sample's own column.
    let placed: Vec<(usize, bool, Top)> = edited
        .iter()
        .filter_map(|(&(x, z), &top)| {
            let (dx, dz) = (x - ox, z - oz);
            let (sx, sz) = (dx.div_euclid(cell), dz.div_euclid(cell));
            if !(0..samples).contains(&sx) || !(0..samples).contains(&sz) {
                return None;
            }
            let own = dx.rem_euclid(cell) == 0 && dz.rem_euclid(cell) == 0;
            // Both in 0..32: the casts are exact.
            Some((sx as usize + TILE_SAMPLES * sz as usize, own, top))
        })
        .collect();
    let mut tops: Vec<Top> = tile.tops().to_vec();
    // The sample's own column first, then the raise over the whole cell (itself included).
    for &(i, own, top) in &placed {
        if own && let Some(sample) = tops.get_mut(i) {
            *sample = top;
        }
    }
    for &(i, _, top) in &placed {
        if let Some(sample) = tops.get_mut(i) {
            *sample = sample.highest(top);
        }
    }
    SurfaceTile::from_samples(|sx, sz| {
        let top = tops
            .get(sx + TILE_SAMPLES * sz)
            .copied()
            .unwrap_or(Top::EMPTY);
        let under = if top == tile.get(sx, sz) {
            tile.under(sx, sz)
        } else {
            Under::NOTHING
        };
        (top, under)
    })
}
