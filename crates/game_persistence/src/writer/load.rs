//! Chunk loads (step S4b-3 of `reports/Chunk persistence S4b.md`, corrected by
//! `reports/Chunk loads and server shutdown.md`; per-request replies, step S4b-5b of
//! `reports/Chunk existence index.md`): a second bounded queue, served by reader tasks on the
//! writer thread's runtime, so a load never waits behind the writes queued before it. Each
//! reader owns one read-only connection (sqlx runs each on its own worker thread, so the reads
//! truly run beside the writer; a pooled query would cost three round trips).
//!
//! Each load carries its own reply channel: the server's acquire task (load, else generate)
//! awaits its own answer on its pool, off the tick, and nothing is drained by the tick. A load
//! whose caller gave up before a reader took it (its task was cancelled) is skipped, so a
//! player going back and forth cannot fill the queue with reads nobody wants; one that gives
//! up during its read has its answer dropped. Neither stops the reader.
//!
//! Player loads (`load/player.rs`), the open sky's column reads (ADR 0042)
//! and the far view's surface reads (ADR 0046) share this queue and its readers: one
//! reader lane for every read the tick starts.

use std::path::Path;

use async_channel::{Receiver, Sender};
use game_voxel::{
    BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkRevision, LocalPos, WORLD_HALF_EXTENT,
    chunk::MAX_COMPRESSED_CHUNK_LEN,
};
use sqlx::sqlite::SqliteConnection;
use sqlx::{ConnectOptions, Connection};
use tokio::task::JoinSet;

use crate::chunk::{
    MASK_BYTES, MAX_SURFACE_BYTES, TimedRow, WorkRow, column_from, entries_from_db, fluid_from_db,
    mask_from_db, record_from_db, work_from_db,
};
use crate::database::{block_id_from_db, reader_options};
use crate::{
    ChunkBlob, ChunkKey, ColumnKey, DbError, DbSettings, IdentityKey, JournalEdit,
    MAX_CELL_DATA_LEN, MAX_FLUID_NAME_LEN, MAX_WORK_NAME_LEN, RealmId, SkyRow, StoredCellData,
    StoredFluids, StoredTimed, StoredWork, SurfaceEntry,
};

mod container;
mod creatures;
mod lying;
#[cfg(any(test, feature = "test-support"))]
mod manual;
mod player;
mod realm;
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
pub use manual::{ManualPlayerLoad, ManualPlayerLoads, manual_player_loads};

pub use container::{ContainerLoadAnswer, PendingContainerLoad};
pub use creatures::{CreatureLoadAnswer, PendingCreatureLoad};
pub use lying::{LyingLoadAnswer, PendingLyingLoad};
pub use player::{
    PendingPlayerLoad, PlayerLoadAnswer, PlayerLoads, PlayerLookup, StoredPlayer, TryLoadError,
};

pub(crate) use realm::load_realm;
pub use realm::{RealmLoadAnswer, RealmRows};

/// Most journal rows one chunk may have: a bound on what one load allocates from an untrusted
/// file, far above what the checkpoint scheduler lets a chunk accumulate.
pub const MAX_JOURNAL_ROWS: usize = 1 << 16;

/// [`MAX_COMPRESSED_CHUNK_LEN`] as SQL compares it with `length(data)`.
const MAX_DATA_LEN_SQL: i64 = MAX_COMPRESSED_CHUNK_LEN as i64;

/// The largest `chunk_edits.seq` a load accepts. The writer numbers a chunk's rows from its
/// last one, from 1 after each checkpoint: only a damaged file comes near the end of the type,
/// where the chunk's next edit could not be numbered, which would halt every save of the world.
const LAST_SEQ: i64 = i64::MAX / 2;

/// The journal rows a load fetches at most: one past [`MAX_JOURNAL_ROWS`], so that a journal
/// past the bound is seen (and refused) without reading all of it.
const JOURNAL_ROWS_LIMIT_SQL: i64 = MAX_JOURNAL_ROWS as i64 + 1;
/// The rows of `timed_cell` a chunk can have: one a cell.
const TIMED_ROWS_LIMIT_SQL: i64 = CHUNK_VOLUME as i64;
// The casts above are exact: non-negative, and back to the same `usize`.
const _: () = assert!(
    MAX_DATA_LEN_SQL >= 0
        && MAX_DATA_LEN_SQL as usize == MAX_COMPRESSED_CHUNK_LEN
        && JOURNAL_ROWS_LIMIT_SQL > 0
        && JOURNAL_ROWS_LIMIT_SQL as usize == MAX_JOURNAL_ROWS + 1
        && TIMED_ROWS_LIMIT_SQL > 0
        && TIMED_ROWS_LIMIT_SQL as usize == CHUNK_VOLUME
);

/// A chunk as the database holds it: its last checkpoint, then its journal rows in the order
/// the server applied them, each one revision after the previous (checked: the first is
/// `revision + 1`, wrapping). Decoding (zstd) and replaying are the caller's work, off this
/// thread.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredChunk {
    pub revision: ChunkRevision,
    pub blob: ChunkBlob,
    /// The checkpoint's second layer (ADR 0036 amendment), when it has one.
    pub parts: Option<ChunkBlob>,
    /// The checkpoint's fluid layer (ADR 0047), when it has one.
    pub fluids: Option<ChunkBlob>,
    pub edits: Vec<JournalEdit>,
    /// What its cells keep of the processes time takes them through (ADR 0053).
    pub timed: StoredTimed,
    /// What mods keep on its blocks.
    pub data: StoredCellData,
    /// What its blocks that work alone are at (ADR 0092).
    pub work: StoredWork,
    /// The fluids its blocks hold (ADR 0098).
    pub held: StoredFluids,
}

/// The answer to one load. `Ok(None)`: the chunk was never saved (generate it).
/// [`DbError::Corrupt`]: a chunk to quarantine (a row this build cannot read, journal rows
/// without a checkpoint or out of sequence, a journal past [`MAX_JOURNAL_ROWS`]).
/// [`DbError::Closed`]: the database stopped (shutdown). Any other error is transient (a lock
/// held past `busy_timeout`, an I/O error): load it again later. Never regenerate over a
/// chunk whose load failed.
pub type LoadAnswer = Result<Option<StoredChunk>, DbError>;

/// One load on its way to a reader, with the channel its answer goes back on.
#[derive(Debug)]
pub(crate) enum LoadRequest {
    Chunk {
        chunk: ChunkKey,
        reply: Sender<LoadAnswer>,
    },
    Player {
        identity: IdentityKey,
        reply: Sender<PlayerLoadAnswer>,
    },
    Sky {
        chunk: ChunkKey,
        reply: Sender<SkyAnswer>,
    },
    Container {
        realm: RealmId,
        cell: BlockPos,
        reply: Sender<ContainerLoadAnswer>,
    },
    Lying {
        chunk: ChunkKey,
        reply: Sender<LyingLoadAnswer>,
    },
    Creatures {
        chunk: ChunkKey,
        reply: Sender<CreatureLoadAnswer>,
    },
    Surface {
        rect: SurfaceRect,
        reply: Sender<SurfaceAnswer>,
    },
    Realm {
        realm: RealmId,
        reply: Sender<RealmLoadAnswer>,
    },
}

/// The answer to a sky load: the stored sky rows of a chunk's column from it up to the
/// world's top, in key order (bottom first). [`DbError::Corrupt`]: a row this build cannot
/// read; any other error is transient.
pub type SkyAnswer = Result<Vec<(ChunkKey, SkyRow)>, DbError>;

/// The answer to a surface load: the stored surface rows of the chunk columns in its
/// rectangle, in key order (`x`, then `z`), only the columns that have one. [`DbError::Corrupt`]:
/// a row this build cannot read; [`DbError::InvalidRead`]: a rectangle past
/// [`MAX_SURFACE_RECT_SIDE`] or empty, refused before anything is read; any other error is
/// transient.
pub type SurfaceAnswer = Result<Vec<(ColumnKey, Vec<SurfaceEntry>)>, DbError>;

/// The most chunk columns along each side of one surface load: 16, a coarsest far tile (512
/// blocks), so one load reads at most 256 rows of at most 6 KiB.
pub const MAX_SURFACE_RECT_SIDE: i32 = 16;

/// The world's chunk columns along `x` and along `z`: `-WORLD_COLUMNS..WORLD_COLUMNS`.
const WORLD_COLUMNS: i32 = WORLD_HALF_EXTENT / CHUNK_SIZE;

/// A surface load's rectangle of chunk columns, checked against [`MAX_SURFACE_RECT_SIDE`] and
/// clamped to the world (a column outside it has no row).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SurfaceRect {
    realm: RealmId,
    /// The inclusive `[first, last]` columns along `x` and along `z` inside the world; `None`
    /// when no column of the rectangle is.
    sides: Option<([i32; 2], [i32; 2])>,
}

impl SurfaceRect {
    /// The chunk columns of `realm` from `min` to `max` (`(x, z)`, both inclusive). An empty rectangle or
    /// one more than [`MAX_SURFACE_RECT_SIDE`] columns wide along either axis is
    /// [`DbError::InvalidRead`].
    pub(crate) fn new(realm: RealmId, min: (i32, i32), max: (i32, i32)) -> Result<Self, DbError> {
        let side = |axis: &str, low: i32, high: i32| -> Result<Option<[i32; 2]>, DbError> {
            let width = i64::from(high) - i64::from(low) + 1;
            if !(1..=i64::from(MAX_SURFACE_RECT_SIDE)).contains(&width) {
                return Err(DbError::InvalidRead(format!(
                    "a surface load over chunk columns {low}..={high} along {axis}: 1 to \
                     {MAX_SURFACE_RECT_SIDE} wide"
                )));
            }
            let (low, high) = (low.max(-WORLD_COLUMNS), high.min(WORLD_COLUMNS - 1));
            Ok((low <= high).then_some([low, high]))
        };
        let x = side("x", min.0, max.0)?;
        let z = side("z", min.1, max.1)?;
        Ok(Self {
            realm,
            sides: x.zip(z),
        })
    }
}

/// The server's side of the load queue: cloned into each acquire task.
#[derive(Clone, Debug)]
pub struct ChunkLoads {
    requests: Sender<LoadRequest>,
}

impl ChunkLoads {
    /// Loads `chunk`: waits for room in the bounded queue, then for the answer. For a task on
    /// a pool, never in a system (INV-09). Dropping the future gives up the answer; the reader
    /// still serves the request.
    pub async fn load(&self, chunk: ChunkKey) -> LoadAnswer {
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send(LoadRequest::Chunk { chunk, reply })
            .await
            .map_err(|_| DbError::Closed)?;
        answer.recv().await.map_err(|_| DbError::Closed)?
    }

    /// The stored sky rows of `chunk`'s column from it up (ADR 0042), read like
    /// [`ChunkLoads::load`]: for a task on a pool, never in a system.
    pub async fn load_sky(&self, chunk: ChunkKey) -> SkyAnswer {
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send(LoadRequest::Sky { chunk, reply })
            .await
            .map_err(|_| DbError::Closed)?;
        answer.recv().await.map_err(|_| DbError::Closed)?
    }

    /// [`ChunkLoads::load_sky`], blocking the calling thread: start-up only, and tests.
    pub fn load_sky_blocking(&self, chunk: ChunkKey) -> SkyAnswer {
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send_blocking(LoadRequest::Sky { chunk, reply })
            .map_err(|_| DbError::Closed)?;
        answer.recv_blocking().map_err(|_| DbError::Closed)?
    }

    /// The stored surface rows (ADR 0046) of the chunk columns of `realm` from `min` to `max`
    /// (`(x, z)` in chunks, both inclusive, at most [`MAX_SURFACE_RECT_SIDE`] along each
    /// axis), read like [`ChunkLoads::load`]: for a task on a pool, never in a system. A
    /// rectangle past the bound is [`DbError::InvalidRead`], refused before it is queued.
    pub async fn load_surface(
        &self,
        realm: RealmId,
        min: (i32, i32),
        max: (i32, i32),
    ) -> SurfaceAnswer {
        let rect = SurfaceRect::new(realm, min, max)?;
        if rect.sides.is_none() {
            return Ok(Vec::new());
        }
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send(LoadRequest::Surface { rect, reply })
            .await
            .map_err(|_| DbError::Closed)?;
        answer.recv().await.map_err(|_| DbError::Closed)?
    }

    /// [`ChunkLoads::load_surface`], blocking the calling thread: start-up only, and tests.
    pub fn load_surface_blocking(
        &self,
        realm: RealmId,
        min: (i32, i32),
        max: (i32, i32),
    ) -> SurfaceAnswer {
        let rect = SurfaceRect::new(realm, min, max)?;
        if rect.sides.is_none() {
            return Ok(Vec::new());
        }
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send_blocking(LoadRequest::Surface { rect, reply })
            .map_err(|_| DbError::Closed)?;
        answer.recv_blocking().map_err(|_| DbError::Closed)?
    }

    /// [`ChunkLoads::load`], blocking the calling thread: start-up only (the spawn area,
    /// before the app runs), and tests.
    pub fn load_blocking(&self, chunk: ChunkKey) -> LoadAnswer {
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send_blocking(LoadRequest::Chunk { chunk, reply })
            .map_err(|_| DbError::Closed)?;
        answer.recv_blocking().map_err(|_| DbError::Closed)?
    }
}

/// Both ends of the load queue: the server's [`ChunkLoads`] and [`PlayerLoads`], what the
/// readers take from, and the sender the shutdown closes.
pub(crate) struct LoadQueues {
    pub client: ChunkLoads,
    pub players: PlayerLoads,
    pub requests: Receiver<LoadRequest>,
    /// Closes the request queue at shutdown.
    pub requests_tx: Sender<LoadRequest>,
}

impl LoadQueues {
    pub(crate) fn new(capacity: usize) -> Self {
        let (requests_tx, requests) = async_channel::bounded(capacity);
        Self {
            client: ChunkLoads {
                requests: requests_tx.clone(),
            },
            players: PlayerLoads::new(requests_tx.clone()),
            requests,
            requests_tx,
        }
    }
}

/// Connects `settings.read_connections` readers (at least one) and starts them on the current
/// runtime. They stop when the request queue is closed and empty.
pub(crate) async fn start_readers(
    path: &Path,
    settings: &DbSettings,
    requests: &Receiver<LoadRequest>,
) -> Result<JoinSet<()>, sqlx::Error> {
    let mut connections = Vec::new();
    for _ in 0..settings.read_connections.max(1) {
        match reader_options(path, settings).connect().await {
            Ok(connection) => connections.push(connection),
            Err(e) => {
                for connection in connections {
                    let _ = connection.close().await;
                }
                return Err(e);
            }
        }
    }
    let mut readers = JoinSet::new();
    for connection in connections {
        readers.spawn(serve_loads(connection, requests.clone()));
    }
    Ok(readers)
}

async fn serve_loads(mut connection: SqliteConnection, requests: Receiver<LoadRequest>) {
    // A caller that gave up before the read (dropped its receiver) is skipped: nobody wants
    // it. One that gave up during the read has its answer dropped, and the next request is
    // served all the same. A reply channel holds one answer, so a send never waits.
    while let Ok(request) = requests.recv().await {
        match request {
            LoadRequest::Chunk { chunk, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result = load_with(&mut connection, chunk, async || {}).await;
                if let Err(e) = &result {
                    tracing::warn!(
                        chunk = ?chunk.pos(),
                        error = %e,
                        "world database: chunk load failed"
                    );
                }
                let _ = reply.send(result).await;
            }
            LoadRequest::Player { identity, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result =
                    player::load_player_with(&mut connection, &identity, async || {}).await;
                if let Err(e) = &result {
                    // The provider only: a subject may identify a person.
                    tracing::warn!(
                        provider = identity.provider().as_db(),
                        error = %e,
                        "world database: player load failed"
                    );
                }
                let _ = reply.send(result).await;
            }
            LoadRequest::Container { realm, cell, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result = container::load(&mut connection, (realm, cell)).await;
                if let Err(e) = &result {
                    tracing::warn!(
                        ?realm,
                        ?cell,
                        error = %e,
                        "world database: container load failed"
                    );
                }
                let _ = reply.send(result).await;
            }
            LoadRequest::Lying { chunk, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result = lying::load(&mut connection, chunk).await;
                if let Err(e) = &result {
                    tracing::warn!(
                        chunk = ?chunk.pos(),
                        error = %e,
                        "world database: load of lying stacks failed"
                    );
                }
                let _ = reply.send(result).await;
            }
            LoadRequest::Creatures { chunk, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result = creatures::load(&mut connection, chunk).await;
                if let Err(e) = &result {
                    tracing::warn!(
                        chunk = ?chunk.pos(),
                        error = %e,
                        "world database: load of creatures failed"
                    );
                }
                let _ = reply.send(result).await;
            }
            LoadRequest::Sky { chunk, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result = load_sky_with(&mut connection, chunk).await;
                if let Err(e) = &result {
                    tracing::warn!(
                        chunk = ?chunk.pos(),
                        error = %e,
                        "world database: sky load failed"
                    );
                }
                let _ = reply.send(result).await;
            }
            LoadRequest::Surface { rect, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result = load_surface_with(&mut connection, rect).await;
                if let Err(e) = &result {
                    tracing::warn!(
                        realm = ?rect.realm,
                        rect = ?rect.sides,
                        error = %e,
                        "world database: surface load failed"
                    );
                }
                let _ = reply.send(result).await;
            }
            LoadRequest::Realm { realm, reply } => {
                if reply.is_closed() {
                    continue;
                }
                let result = load_realm(&mut connection, realm).await;
                if let Err(e) = &result {
                    tracing::warn!(
                        ?realm,
                        error = %e,
                        "world database: load of a realm failed"
                    );
                }
                let _ = reply.send(result).await;
            }
        }
    }
    if let Err(e) = connection.close().await {
        tracing::warn!(error = %e, "world database: closing a reader failed");
    }
}

/// The most sky rows a column holds: one per chunk layer of the world (32), with room.
const SKY_ROWS_LIMIT_SQL: i64 = 64;
/// A stored mask's length, as SQL compares it.
const MASK_LEN_SQL: i64 = MASK_BYTES as i64;

/// The stored sky rows of `chunk`'s column from it up to the world's top (one statement: one
/// snapshot). Masks are fetched only at their exact length.
async fn load_sky_with(connection: &mut SqliteConnection, chunk: ChunkKey) -> SkyAnswer {
    let (first, last) = column_from(chunk);
    let rows: Vec<(i64, Option<Vec<u8>>, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT key, CASE WHEN length(columns) = ?3 THEN columns END, \
         CASE WHEN length(generated) = ?3 THEN generated END \
         FROM chunk_sky WHERE key BETWEEN ?1 AND ?2 ORDER BY key LIMIT ?4",
    )
    .bind(first)
    .bind(last)
    .bind(MASK_LEN_SQL)
    .bind(SKY_ROWS_LIMIT_SQL)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(key, columns, generated)| {
            let key = ChunkKey::from_db("chunk_sky", key)?;
            let mask = |bytes: Option<Vec<u8>>| {
                bytes.map_or_else(
                    || {
                        Err(DbError::corrupt(
                            "chunk_sky",
                            format!("a mask of {:?} that is not {MASK_BYTES} bytes", key.pos()),
                        ))
                    },
                    |bytes| mask_from_db(&bytes),
                )
            };
            Ok((
                key,
                SkyRow {
                    columns: mask(columns)?,
                    generated: mask(generated)?,
                },
            ))
        })
        .collect()
}

/// A stored surface row's longest length, as SQL compares it.
const MAX_SURFACE_LEN_SQL: i64 = MAX_SURFACE_BYTES as i64;

/// The stored surface rows of the chunk columns of `rect`, in **one** read transaction (one
/// snapshot): one key range per column of `x` (`ColumnKey`'s `z` is its lowest field), so at
/// most [`MAX_SURFACE_RECT_SIDE`] statements of at most as many rows. A row is fetched only
/// within its bound.
async fn load_surface_with(connection: &mut SqliteConnection, rect: SurfaceRect) -> SurfaceAnswer {
    let Some(([x_first, x_last], [z_first, z_last])) = rect.sides else {
        return Ok(Vec::new());
    };
    let mut tx = connection.begin().await?;
    let mut rows: Vec<(i64, Option<Vec<u8>>)> = Vec::new();
    for x in x_first..=x_last {
        // Inside the world: `SurfaceRect` clamped the sides.
        let (Some(first), Some(last)) = (
            ColumnKey::of(rect.realm, x, z_first),
            ColumnKey::of(rect.realm, x, z_last),
        ) else {
            continue;
        };
        let part: Vec<(i64, Option<Vec<u8>>)> = sqlx::query_as(
            "SELECT key, CASE WHEN length(surface) <= ?3 THEN surface END \
             FROM column_surface WHERE key BETWEEN ?1 AND ?2 ORDER BY key",
        )
        .bind(first.get())
        .bind(last.get())
        .bind(MAX_SURFACE_LEN_SQL)
        .fetch_all(&mut *tx)
        .await?;
        rows.extend(part);
    }
    tx.commit().await?;
    rows.into_iter()
        .map(|(key, surface)| {
            let column = ColumnKey::from_db("column_surface", key)?;
            let bytes = surface.ok_or_else(|| {
                DbError::corrupt(
                    "column_surface",
                    format!(
                        "an oversized row of chunk column ({}, {})",
                        column.x(),
                        column.z()
                    ),
                )
            })?;
            Ok((column, entries_from_db(column, &bytes)?))
        })
        .collect()
}

/// [`load_with`] with nothing between its statements: a chunk read on a connection of the
/// caller's (a [`crate::WorldProbe`]'s, for `world-check`).
pub(crate) async fn load_chunk(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
) -> Result<Option<StoredChunk>, DbError> {
    load_with(connection, chunk, async || {}).await
}

/// The chunk's checkpoint, journal and timed cells, read in **one** read transaction: two
/// statements outside one would see two snapshots, and a checkpoint committed between them would
/// return the old bytes without the journal rows it deleted (edits silently lost).
///
/// `between` runs after the first statement, inside the transaction (a test commits a
/// checkpoint there to prove the snapshot holds); nothing otherwise.
async fn load_with(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
    between: impl AsyncFnOnce(),
) -> Result<Option<StoredChunk>, DbError> {
    let mut tx = connection.begin().await?;
    // The blobs are fetched only within their bound: sqlx would allocate any length first.
    // A layer is read with its length, so an oversized one is told from an absent one.
    #[expect(
        clippy::type_complexity,
        reason = "one row of the `chunk` table, decoded right below"
    )]
    let row: Option<(
        i64,
        i64,
        Option<i64>,
        i64,
        Option<Vec<u8>>,
        Option<i64>,
        Option<i64>,
        Option<Vec<u8>>,
        Option<i64>,
        Option<i64>,
        Option<Vec<u8>>,
    )> = sqlx::query_as(
        "SELECT format, codec, dict_id, revision, \
         CASE WHEN length(data) <= ?2 THEN data END, \
         parts_codec, length(parts), CASE WHEN length(parts) <= ?2 THEN parts END, \
         fluids_codec, length(fluids), CASE WHEN length(fluids) <= ?2 THEN fluids END \
         FROM chunk WHERE key = ?1",
    )
    .bind(chunk.get())
    .bind(MAX_DATA_LEN_SQL)
    .fetch_optional(&mut *tx)
    .await?;
    between().await;
    let edits: Vec<(i64, i64, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT seq, revision, local, block, second, fluid FROM chunk_edits WHERE chunk = ?1 \
         ORDER BY seq LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(JOURNAL_ROWS_LIMIT_SQL)
    .fetch_all(&mut *tx)
    .await?;
    let timed = load_timed(&mut tx, chunk).await?;
    let kept = load_data(&mut tx, chunk).await?;
    let work = load_work(&mut tx, chunk).await?;
    let held = load_fluids(&mut tx, chunk).await?;
    tx.commit().await?;

    let Some((
        format,
        codec,
        dict_id,
        revision,
        data,
        parts_codec,
        parts_len,
        parts,
        fluids_codec,
        fluids_len,
        fluids,
    )) = row
    else {
        return if edits.is_empty() {
            Ok(None)
        } else {
            Err(DbError::corrupt(
                "chunk_edits",
                format!(
                    "{} journal rows of chunk {:?} without a checkpoint",
                    edits.len(),
                    chunk.pos()
                ),
            ))
        };
    };
    let data = data
        .ok_or_else(|| DbError::corrupt("chunk", format!("oversized data of {:?}", chunk.pos())))?;
    let revision = revision_from_db("chunk", revision)?;
    if edits.last().is_some_and(|&(seq, ..)| seq > LAST_SEQ) {
        return Err(DbError::corrupt(
            "chunk_edits",
            format!("journal rows of {:?} numbered past any", chunk.pos()),
        ));
    }
    let edits = edits
        .into_iter()
        .map(|(_, revision, local, block, second, fluid)| {
            edit_from_db(chunk, revision, local, [block, second, fluid])
        })
        .collect::<Result<Vec<_>, _>>()?;
    let layer = |name: &str, columns| match columns {
        (None, None, None) => Ok(None),
        (Some(codec), Some(_), Some(bytes)) => {
            ChunkBlob::from_db(format, codec, None, bytes).map(Some)
        }
        _ => Err(DbError::corrupt(
            "chunk",
            format!("oversized or partial {name} layer of {:?}", chunk.pos()),
        )),
    };
    let parts = layer("second", (parts_codec, parts_len, parts))?;
    let fluids = layer("fluid", (fluids_codec, fluids_len, fluids))?;
    let stored = StoredChunk {
        revision,
        blob: ChunkBlob::from_db(format, codec, dict_id, data)?,
        parts,
        fluids,
        edits,
        timed,
        data: kept,
        work,
        held,
    };
    stored.check(chunk)?;
    Ok(Some(stored))
}

/// What the cells of `chunk` keep of their processes, in the caller's transaction. A row this build
/// cannot read is left out and counted: the block itself is in the chunk, and only how far it was in
/// its stage is lost.
async fn load_timed(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
) -> Result<StoredTimed, DbError> {
    let rows: Vec<(i64, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT local, anchor, progress, speed, seed FROM timed_cell WHERE chunk = ?1 \
         ORDER BY local LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(TIMED_ROWS_LIMIT_SQL)
    .fetch_all(&mut *connection)
    .await?;
    if rows.is_empty() {
        // Most chunks: nothing else to read.
        return Ok(StoredTimed::default());
    }
    let released: Option<i64> =
        sqlx::query_scalar("SELECT released FROM timed_chunk WHERE chunk = ?1")
            .bind(chunk.get())
            .fetch_optional(&mut *connection)
            .await?;
    let mut timed = StoredTimed {
        released: released.and_then(|at| u64::try_from(at).ok()),
        ..StoredTimed::default()
    };
    if released.is_some() && timed.released.is_none() {
        timed.unreadable = 1;
    }
    for (local, anchor, progress, speed, seed) in rows {
        let row: TimedRow = (anchor, progress, speed, seed);
        match record_from_db(local, row) {
            Some(cell) => timed.cells.push(cell),
            None => timed.unreadable = timed.unreadable.saturating_add(1),
        }
    }
    Ok(timed)
}

/// What mods keep on the blocks of `chunk`, in the caller's transaction. A row this build cannot
/// read is left out and counted: the block itself is in the chunk.
async fn load_data(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
) -> Result<StoredCellData, DbError> {
    let rows: Vec<(i64, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT local, CASE WHEN length(data) <= ?3 THEN data END FROM cell_data \
         WHERE chunk = ?1 ORDER BY local LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(TIMED_ROWS_LIMIT_SQL)
    .bind(i64::try_from(MAX_CELL_DATA_LEN).unwrap_or(i64::MAX))
    .fetch_all(&mut *connection)
    .await?;
    let mut kept = StoredCellData::default();
    for (local, data) in rows {
        let local = (u16::try_from(local).ok()).and_then(LocalPos::from_index);
        match local.zip(data) {
            Some(cell) => kept.cells.push(cell),
            None => kept.unreadable = kept.unreadable.saturating_add(1),
        }
    }
    Ok(kept)
}

/// What the blocks of `chunk` that work alone are at, in the caller's transaction. A row this build
/// cannot read is left out and counted: the block and its stacks are there, only its work begins again.
async fn load_work(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
) -> Result<StoredWork, DbError> {
    let rows: Vec<(i64, Option<String>, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT local, CASE WHEN length(CAST(recipe AS BLOB)) <= ?3 THEN recipe END, done, \
         burning, burns, at FROM block_work WHERE chunk = ?1 ORDER BY local LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(TIMED_ROWS_LIMIT_SQL)
    .bind(i64::try_from(MAX_WORK_NAME_LEN).unwrap_or(i64::MAX))
    .fetch_all(&mut *connection)
    .await?;
    let mut kept = StoredWork::default();
    for (local, recipe, done, burning, burns, at) in rows {
        let row: WorkRow = (recipe, done, burning, burns, at);
        match work_from_db(local, row) {
            Some(cell) => kept.cells.push(cell),
            None => kept.unreadable = kept.unreadable.saturating_add(1),
        }
    }
    Ok(kept)
}

/// The fluids the blocks of `chunk` hold, in the caller's transaction. A row this build cannot read is left
/// out and counted: the block is there, empty.
async fn load_fluids(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
) -> Result<StoredFluids, DbError> {
    let rows: Vec<(i64, Option<String>, i64)> = sqlx::query_as(
        "SELECT local, CASE WHEN length(CAST(fluid AS BLOB)) <= ?3 THEN fluid END, amount \
         FROM block_fluid WHERE chunk = ?1 ORDER BY local LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(TIMED_ROWS_LIMIT_SQL)
    .bind(i64::try_from(MAX_FLUID_NAME_LEN).unwrap_or(i64::MAX))
    .fetch_all(&mut *connection)
    .await?;
    let mut held = StoredFluids::default();
    for (local, fluid, amount) in rows {
        match fluid_from_db(local, fluid, amount) {
            Some(cell) => held.cells.push(cell),
            None => held.unreadable = held.unreadable.saturating_add(1),
        }
    }
    Ok(held)
}

impl StoredChunk {
    /// What a load refuses of a saved chunk `chunk` beyond its bytes, as `Corrupt`
    /// (quarantine): more than [`MAX_JOURNAL_ROWS`] journal rows, or rows that are not each
    /// the next revision (a row its checkpoint already contains, a stale one, or a missing
    /// one would replay to a chunk that never existed). Public so that a model of the writer
    /// (the server's lifecycle proptest) reads chunks back exactly as a load does.
    pub fn check(&self, chunk: ChunkKey) -> Result<(), DbError> {
        if self.edits.len() > MAX_JOURNAL_ROWS {
            return Err(DbError::corrupt(
                "chunk_edits",
                format!(
                    "chunk {:?} has more than {MAX_JOURNAL_ROWS} journal rows",
                    chunk.pos()
                ),
            ));
        }
        let mut expected = self.revision;
        for edit in &self.edits {
            expected = ChunkRevision(expected.0.wrapping_add(1));
            if edit.revision != expected {
                return Err(DbError::corrupt(
                    "chunk_edits",
                    format!(
                        "chunk {:?}: journal revision {} where {} was expected",
                        chunk.pos(),
                        edit.revision.0,
                        expected.0
                    ),
                ));
            }
        }
        Ok(())
    }
}

/// A journal row, untrusted; `[block, second, fluid]` its cell's two parts and fluid.
fn edit_from_db(
    chunk: ChunkKey,
    revision: i64,
    local: i64,
    [block, second, fluid]: [i64; 3],
) -> Result<JournalEdit, DbError> {
    let local = u16::try_from(local)
        .ok()
        .and_then(LocalPos::from_index)
        .ok_or_else(|| {
            DbError::corrupt("chunk_edits", format!("position {local} is not in a chunk"))
        })?;
    Ok(JournalEdit {
        chunk,
        revision: revision_from_db("chunk_edits", revision)?,
        local,
        block: block_id_from_db("chunk_edits", block)?,
        second: block_id_from_db("chunk_edits", second)?,
        fluid: block_id_from_db("chunk_edits", fluid)?,
    })
}

fn revision_from_db(table: &'static str, revision: i64) -> Result<ChunkRevision, DbError> {
    u32::try_from(revision)
        .map(ChunkRevision)
        .map_err(|_| DbError::corrupt(table, format!("{revision} is not a chunk revision")))
}
