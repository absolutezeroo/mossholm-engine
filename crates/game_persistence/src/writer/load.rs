//! Chunk loads (step S4b-3 of `reports/Chunk persistence S4b.md`, corrected by
//! `reports/Chunk loads and server shutdown.md`): a second bounded queue, served by reader
//! tasks on the writer thread's runtime, so a load never waits behind the writes queued before
//! it. Each reader owns one read-only connection (sqlx runs each on its own worker thread, so
//! the reads truly run beside the writer; a pooled query would cost three round trips). The
//! tick decides what to load, nearest first, and how many at once; this side only serves.

#[cfg(test)]
mod tests;

use std::path::Path;

use async_channel::{Receiver, Sender, TryRecvError, TrySendError};
use game_voxel::{BlockId, ChunkRevision, LocalPos, MAX_COMPRESSED_CHUNK_LEN};
use sqlx::sqlite::SqliteConnection;
use sqlx::{ConnectOptions, Connection};
use tokio::task::JoinSet;

use crate::database::reader_options;
use crate::{ChunkBlob, ChunkKey, DbError, DbSettings, JournalEdit};

/// Most journal rows one chunk may have: a bound on what one load allocates from an untrusted
/// file, far above what the checkpoint scheduler lets a chunk accumulate (step S4b-6).
pub const MAX_JOURNAL_ROWS: usize = 1 << 16;

/// A chunk as the database holds it: its last checkpoint, then its journal rows in the order
/// the server applied them, each one revision after the previous (checked: the first is
/// `revision + 1`, wrapping). Decoding (zstd) and replaying are the caller's work, off this
/// thread.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredChunk {
    pub revision: ChunkRevision,
    pub blob: ChunkBlob,
    pub edits: Vec<JournalEdit>,
}

/// The answer to one load.
#[derive(Debug)]
pub struct LoadResult {
    pub chunk: ChunkKey,
    /// `Ok(None)`: the chunk was never saved (generate it). [`DbError::Corrupt`]: a chunk to
    /// quarantine (a row this build cannot read, journal rows without a checkpoint or out of
    /// sequence, a journal past [`MAX_JOURNAL_ROWS`]). Any other error is transient (a lock
    /// held past `busy_timeout`, an I/O error): load it again later. Never regenerate over a
    /// chunk whose load failed.
    pub result: Result<Option<StoredChunk>, DbError>,
}

/// The tick's side of the load queue. Never blocks.
#[derive(Debug)]
pub struct ChunkLoads {
    requests: Sender<ChunkKey>,
    results: Receiver<LoadResult>,
}

/// Why a load was not queued.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadSendError {
    #[error("the chunk load queue is full")]
    Full(ChunkKey),
    #[error("the world database has stopped")]
    Closed(ChunkKey),
}

impl ChunkLoads {
    /// Queues a load without waiting; a full queue gives the chunk back (try again next tick).
    pub fn try_load(&self, chunk: ChunkKey) -> Result<(), LoadSendError> {
        self.requests.try_send(chunk).map_err(|e| match e {
            TrySendError::Full(chunk) => LoadSendError::Full(chunk),
            TrySendError::Closed(chunk) => LoadSendError::Closed(chunk),
        })
    }

    /// The next answered load, if any; never waits. [`DbError::Closed`] once the readers have
    /// stopped and every answer was read.
    pub fn try_recv(&self) -> Result<Option<LoadResult>, DbError> {
        match self.results.try_recv() {
            Ok(result) => Ok(Some(result)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Closed) => Err(DbError::Closed),
        }
    }
}

/// Both ends of the load queues: the tick's [`ChunkLoads`], and what the readers and the
/// shutdown hold.
pub(crate) struct LoadQueues {
    pub client: ChunkLoads,
    pub requests: Receiver<ChunkKey>,
    pub results: Sender<LoadResult>,
    /// Closes the request queue at shutdown.
    pub requests_tx: Sender<ChunkKey>,
}

impl LoadQueues {
    pub(crate) fn new(capacity: usize) -> Self {
        let (requests_tx, requests) = async_channel::bounded(capacity);
        let (results, results_rx) = async_channel::bounded(capacity);
        Self {
            client: ChunkLoads {
                requests: requests_tx.clone(),
                results: results_rx,
            },
            requests,
            results,
            requests_tx,
        }
    }
}

/// Connects `settings.read_connections` readers (at least one) and starts them on the current
/// runtime. They stop when the request queue is closed and empty, or nobody reads results.
pub(crate) async fn start_readers(
    path: &Path,
    settings: &DbSettings,
    requests: &Receiver<ChunkKey>,
    results: &Sender<LoadResult>,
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
        readers.spawn(serve_loads(connection, requests.clone(), results.clone()));
    }
    Ok(readers)
}

async fn serve_loads(
    mut connection: SqliteConnection,
    requests: Receiver<ChunkKey>,
    results: Sender<LoadResult>,
) {
    while let Ok(chunk) = requests.recv().await {
        let result = load_with(&mut connection, chunk, async || {}).await;
        if let Err(e) = &result {
            tracing::warn!(chunk = ?chunk.pos(), error = %e, "world database: chunk load failed");
        }
        if results.send(LoadResult { chunk, result }).await.is_err() {
            break;
        }
    }
    if let Err(e) = connection.close().await {
        tracing::warn!(error = %e, "world database: closing a reader failed");
    }
}

/// The chunk's checkpoint and journal, read in **one** read transaction: two statements
/// outside one would see two snapshots, and a checkpoint committed between them would return
/// the old bytes without the journal rows it deleted (edits silently lost).
///
/// `between` runs after the first statement, inside the transaction (a test commits a
/// checkpoint there to prove the snapshot holds); nothing otherwise.
async fn load_with(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
    between: impl AsyncFnOnce(),
) -> Result<Option<StoredChunk>, DbError> {
    let mut tx = connection.begin().await?;
    // The blob is fetched only within its bound: sqlx would allocate any length first.
    let row: Option<(i64, i64, Option<i64>, i64, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT format, codec, dict_id, revision, \
         CASE WHEN length(data) <= ?2 THEN data END FROM chunk WHERE key = ?1",
    )
    .bind(chunk.get())
    .bind(MAX_COMPRESSED_CHUNK_LEN as i64)
    .fetch_optional(&mut *tx)
    .await?;
    between().await;
    let edits: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT revision, local, block FROM chunk_edits WHERE chunk = ?1 ORDER BY seq \
         LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(MAX_JOURNAL_ROWS as i64 + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    if edits.len() > MAX_JOURNAL_ROWS {
        return Err(corrupt(
            "chunk_edits",
            format!(
                "chunk {:?} has more than {MAX_JOURNAL_ROWS} journal rows",
                chunk.pos()
            ),
        ));
    }

    let Some((format, codec, dict_id, revision, data)) = row else {
        return if edits.is_empty() {
            Ok(None)
        } else {
            Err(corrupt(
                "chunk_edits",
                format!(
                    "{} journal rows of chunk {:?} without a checkpoint",
                    edits.len(),
                    chunk.pos()
                ),
            ))
        };
    };
    let data =
        data.ok_or_else(|| corrupt("chunk", format!("oversized data of {:?}", chunk.pos())))?;
    let revision = revision_from_db("chunk", revision)?;
    let edits = edits
        .into_iter()
        .map(|(revision, local, block)| edit_from_db(chunk, revision, local, block))
        .collect::<Result<Vec<_>, _>>()?;
    // Each journal row is the next revision: a row its checkpoint already contains (a stale
    // row) or a missing one would replay to a chunk that never existed.
    let mut expected = revision;
    for edit in &edits {
        expected = ChunkRevision(expected.0.wrapping_add(1));
        if edit.revision != expected {
            return Err(corrupt(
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
    Ok(Some(StoredChunk {
        revision,
        blob: ChunkBlob::from_db(format, codec, dict_id, data)?,
        edits,
    }))
}

fn edit_from_db(
    chunk: ChunkKey,
    revision: i64,
    local: i64,
    block: i64,
) -> Result<JournalEdit, DbError> {
    let local = u16::try_from(local)
        .ok()
        .and_then(LocalPos::from_index)
        .ok_or_else(|| corrupt("chunk_edits", format!("position {local} is not in a chunk")))?;
    let block = u16::try_from(block)
        .map_err(|_| corrupt("chunk_edits", format!("{block} is not a block id")))?;
    Ok(JournalEdit {
        chunk,
        revision: revision_from_db("chunk_edits", revision)?,
        local,
        block: BlockId(block),
    })
}

fn revision_from_db(table: &'static str, revision: i64) -> Result<ChunkRevision, DbError> {
    u32::try_from(revision)
        .map(ChunkRevision)
        .map_err(|_| corrupt(table, format!("{revision} is not a chunk revision")))
}

fn corrupt(table: &'static str, detail: String) -> DbError {
    DbError::Corrupt { table, detail }
}
