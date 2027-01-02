//! A tile build (ADR 0046 "Production"), run as a task on the far view's own pool, never
//! in a system: the generator's tile of untouched land (exact at level 1, estimated above:
//! `game_worldgen::TilePath`), then the edited block columns applied over it (the stored
//! surface rows of the tile's chunk columns, read with `ChunkLoads::load_surface`, then this
//! run's entries, copied into the task when it starts), then encoded and compressed.
//!
//! An exact tile of land nobody was near takes tens of milliseconds. It is made in parts of one or
//! two ([`WorldGenerator::prepare_exact_tile`]), the task giving its thread and its place among the
//! work behind the frame (`game_work`) back between two, so that what is more urgent never waits for
//! a whole tile. As many tiles are begun as the pool has threads (`turns`): else all those asked for
//! would go forward together, and the nearest come no sooner than the last.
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
use bevy::tasks::futures_lite::future::yield_now;
use game_persistence::{ChunkLoads, ColumnKey, DbError, RealmId, SurfaceEntry};
use game_profiler::Measure;
use game_protocol::TilePayload;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, LandEdge, SurfaceTile, TILE_SAMPLES,
    Top,
    far::{MIN_TILE_LEVEL, TileKey, Under, is_seen_from_afar},
};
use game_worldgen::{FlatLand, LaidLand, TilePath, WorldGenerator};
use tokio::sync::Semaphore;

use super::rings::tile_columns;

/// A tile of untouched land made, exact (the near ring: each of its parts, then its end) or
/// estimated, the edits put over it, and the whole encoded and compressed.
static EXACT_PART: Measure = Measure::new("far.make_exact_part");
static EXACT: Measure = Measure::new("far.make_exact");
static ESTIMATED: Measure = Measure::new("far.make_estimated");
static EDITS: Measure = Measure::new("far.edits");
static ENCODE: Measure = Measure::new("far.encode");

/// The function that builds a tile of untouched land: the world's own generator in the
/// server, a stand-in in tests. Cheap to clone (an `Arc`). The server builds tiles with a
/// generator of its own, never the chunk generation's (`ChunkGenerator`): the exact path fills
/// its generator's column caches, which must not evict the columns chunk generation needs.
#[derive(Component, Clone)]
pub struct TileGenerator {
    tile: Arc<dyn Fn(TileKey) -> SurfaceTile + Send + Sync>,
    /// Makes one part of a tile beforehand, `false` once there is none left.
    prepare: Arc<dyn Fn(TileKey, usize) -> bool + Send + Sync>,
}

impl TileGenerator {
    /// `generator`'s tiles: exact at level 1 (the near ring: every feature), the
    /// estimated surface above (no chunk column sampled, no cache touched).
    #[must_use]
    pub fn new(generator: Arc<WorldGenerator>) -> Self {
        let parts = Arc::clone(&generator);
        Self {
            prepare: Arc::new(move |key, part| {
                key.level() == MIN_TILE_LEVEL && parts.prepare_exact_tile(key, part)
            }),
            ..Self::from_fn(move |key| {
                let path = if key.level() == MIN_TILE_LEVEL {
                    TilePath::Exact
                } else {
                    TilePath::Estimated
                };
                generator.surface_tile(key, path)
            })
        }
    }

    /// The tiles of a flat land, all the same.
    #[must_use]
    pub fn flat(land: &FlatLand, registry: &BlockRegistry) -> Self {
        let top = top_of(land.highest(|block| is_seen_from_afar(registry, block)));
        let tile = SurfaceTile::from_fn(|_, _| top);
        Self::from_fn(move |_| tile.clone())
    }

    /// The tiles of rooms laid one by one: what is the highest of them in each column.
    #[must_use]
    pub fn laid(land: LaidLand, registry: Arc<BlockRegistry>) -> Self {
        Self::from_fn(move |key| {
            SurfaceTile::from_samples(|sx, sz| {
                let (x, z) = key.sample_column(sx, sz);
                let highest = land.highest(x, z, |block| is_seen_from_afar(&registry, block));
                (top_of(highest), Under::NOTHING)
            })
        })
    }

    /// These tiles up to `edge`: nothing beyond, and no work for a tile that is all beyond.
    #[must_use]
    pub fn within(self, edge: LandEdge) -> Self {
        if edge == LandEdge::WORLD {
            return self;
        }
        let beyond = move |key: TileKey| {
            let ((x, z), (last_x, last_z)) = tile_columns(key);
            // The origin is in the middle of the land and inside no tile: the corner of a tile nearest to it is in the land if any
            // of it is.
            let corners = [(x, z), (last_x, z), (x, last_z), (last_x, last_z)];
            !corners.iter().any(|&(x, z)| edge.holds_chunks(x, z))
        };
        let Self { tile, prepare } = self;
        Self {
            tile: Arc::new(move |key| {
                if beyond(key) {
                    return SurfaceTile::from_fn(|_, _| Top::EMPTY);
                }
                let whole = tile(key);
                SurfaceTile::from_samples(|sx, sz| {
                    let (x, z) = key.sample_column(sx, sz);
                    let ChunkPos { x, z, .. } = BlockPos::new(x, 0, z).chunk();
                    if edge.holds_chunks(x, z) {
                        (whole.get(sx, sz), whole.under(sx, sz))
                    } else {
                        (Top::EMPTY, Under::NOTHING)
                    }
                })
            }),
            prepare: Arc::new(move |key, part| !beyond(key) && prepare(key, part)),
        }
    }

    /// Any tile function (tests: a stand-in, or one that blocks).
    pub fn from_fn(tile: impl Fn(TileKey) -> SurfaceTile + Send + Sync + 'static) -> Self {
        Self {
            tile: Arc::new(tile),
            prepare: Arc::new(|_, _| false),
        }
    }

    /// The same tiles, `prepare` called first for each part.
    #[cfg(test)]
    pub(crate) fn in_parts(
        self,
        prepare: impl Fn(TileKey, usize) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            prepare: Arc::new(prepare),
            ..self
        }
    }

    /// Tile `key` of untouched land, on the calling thread.
    pub(crate) fn tile(&self, key: TileKey) -> SurfaceTile {
        (self.tile)(key)
    }
}

/// The top of a column whose highest cell that is seen from afar is this one.
fn top_of(highest: Option<(i32, BlockId)>) -> Top {
    let top = highest.and_then(|(y, block)| {
        let height = i16::try_from(y).ok()?;
        Some(Top { height, block })
    });
    top.unwrap_or(Top::EMPTY)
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
/// columns in its realm (`loads`; none without a world database), then `run`, this run's edited entries
/// (applied after the stored ones: they are newer). For the far view's pool, never a system.
/// `turns` has one permit a thread of it.
pub(crate) async fn build_tile(
    key: TileKey,
    revision: u32,
    generator: TileGenerator,
    loads: Option<(ChunkLoads, RealmId)>,
    run: ColumnEntries,
    turns: Arc<Semaphore>,
) -> BuildOutcome {
    let outcome = |built| BuildOutcome {
        key,
        revision,
        built,
    };
    let (min, max) = tile_columns(key);
    let (stored, unreadable) = match loads {
        None => (Vec::new(), None),
        Some((loads, realm)) => match loads.load_surface(realm, min, max).await {
            Ok(rows) => (stored_entries(rows), None),
            Err(error @ DbError::Corrupt { .. }) => (Vec::new(), Some(error.to_string())),
            Err(error @ DbError::InvalidRead(_)) => {
                return outcome(Built::Failed(error.to_string()));
            }
            Err(error) => return outcome(Built::Retry(error.to_string())),
        },
    };
    // Held to the end, so that a tile begun is ended before another is. Never an error: nobody
    // closes it.
    let _turn = turns.acquire().await;
    // A panic fails this tile, not the server; the generator's caches are memos of a pure
    // function whose lock recovers from poisoning (`game_worldgen`).
    let panicked = || Built::Failed("the tile generator panicked".to_owned());
    for part in 0.. {
        let more = catch_unwind(AssertUnwindSafe(|| {
            let _scope = EXACT_PART.scope();
            (generator.prepare)(key, part)
        }));
        match more {
            Ok(true) => yield_now().await,
            Ok(false) => break,
            Err(_) => return outcome(panicked()),
        }
    }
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
        Err(_) => panicked(),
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
