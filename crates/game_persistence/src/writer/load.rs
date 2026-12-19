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
//! Player loads (step S4c-3, `load/player.rs`) share this queue and its readers: one reader
//! lane for every read the tick starts.

use std::path::Path;

use async_channel::{Receiver, Sender};
use game_voxel::{ChunkRevision, LocalPos, MAX_COMPRESSED_CHUNK_LEN};
use sqlx::sqlite::SqliteConnection;
use sqlx::{ConnectOptions, Connection};
use tokio::task::JoinSet;

use crate::database::{block_id_from_db, reader_options};
use crate::{ChunkBlob, ChunkKey, DbError, DbSettings, IdentityKey, JournalEdit};

#[cfg(any(test, feature = "test-support"))]
mod manual;
mod player;
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
pub use manual::{ManualPlayerLoad, ManualPlayerLoads, manual_player_loads};

pub use player::{
    PendingPlayerLoad, PlayerLoadAnswer, PlayerLoads, PlayerLookup, StoredPlayer, TryLoadError,
};

/// Most journal rows one chunk may have: a bound on what one load allocates from an untrusted
/// file, far above what the checkpoint scheduler lets a chunk accumulate (step S4b-6).
pub const MAX_JOURNAL_ROWS: usize = 1 << 16;

/// [`MAX_COMPRESSED_CHUNK_LEN`] as SQL compares it with `length(data)`.
const MAX_DATA_LEN_SQL: i64 = MAX_COMPRESSED_CHUNK_LEN as i64;
/// The journal rows a load fetches at most: one past [`MAX_JOURNAL_ROWS`], so that a journal
/// past the bound is seen (and refused) without reading all of it.
const JOURNAL_ROWS_LIMIT_SQL: i64 = MAX_JOURNAL_ROWS as i64 + 1;
// Both casts above are exact: non-negative, and back to the same `usize`.
const _: () = assert!(
    MAX_DATA_LEN_SQL >= 0
        && MAX_DATA_LEN_SQL as usize == MAX_COMPRESSED_CHUNK_LEN
        && JOURNAL_ROWS_LIMIT_SQL > 0
        && JOURNAL_ROWS_LIMIT_SQL as usize == MAX_JOURNAL_ROWS + 1
);

/// A chunk as the database holds it: its last checkpoint, then its journal rows in the order
/// the server applied them, each one revision after the previous (checked: the first is
/// `revision + 1`, wrapping). Decoding (zstd) and replaying are the caller's work, off this
/// thread.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredChunk {
    pub revision: ChunkRevision,
    pub blob: ChunkBlob,
    /// The checkpoint's second layer (step M5, ADR 0036 amendment), when it has one.
    pub parts: Option<ChunkBlob>,
    pub edits: Vec<JournalEdit>,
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
        }
    }
    if let Err(e) = connection.close().await {
        tracing::warn!(error = %e, "world database: closing a reader failed");
    }
}

/// [`load_with`] with nothing between its statements: a chunk read on a connection of the
/// caller's (a [`crate::WorldProbe`]'s, for `world-check`).
pub(crate) async fn load_chunk(
    connection: &mut SqliteConnection,
    chunk: ChunkKey,
) -> Result<Option<StoredChunk>, DbError> {
    load_with(connection, chunk, async || {}).await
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
    // The blobs are fetched only within their bound: sqlx would allocate any length first.
    // `parts` is read with its length, so an oversized layer is told from an absent one.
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
    )> = sqlx::query_as(
        "SELECT format, codec, dict_id, revision, \
         CASE WHEN length(data) <= ?2 THEN data END, \
         parts_codec, length(parts), CASE WHEN length(parts) <= ?2 THEN parts END \
         FROM chunk WHERE key = ?1",
    )
    .bind(chunk.get())
    .bind(MAX_DATA_LEN_SQL)
    .fetch_optional(&mut *tx)
    .await?;
    between().await;
    let edits: Vec<(i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT revision, local, block, second FROM chunk_edits WHERE chunk = ?1 \
         ORDER BY seq LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(JOURNAL_ROWS_LIMIT_SQL)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let Some((format, codec, dict_id, revision, data, parts_codec, parts_len, parts)) = row else {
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
    let edits = edits
        .into_iter()
        .map(|(revision, local, block, second)| {
            edit_from_db(chunk, revision, local, [block, second])
        })
        .collect::<Result<Vec<_>, _>>()?;
    let parts = match (parts_codec, parts_len, parts) {
        (None, None, None) => None,
        (Some(codec), Some(_), Some(bytes)) => {
            Some(ChunkBlob::from_db(format, codec, None, bytes)?)
        }
        _ => {
            return Err(DbError::corrupt(
                "chunk",
                format!("oversized or partial second layer of {:?}", chunk.pos()),
            ));
        }
    };
    let stored = StoredChunk {
        revision,
        blob: ChunkBlob::from_db(format, codec, dict_id, data)?,
        parts,
        edits,
    };
    stored.check(chunk)?;
    Ok(Some(stored))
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

/// A journal row, untrusted; `[block, second]` its two parts.
fn edit_from_db(
    chunk: ChunkKey,
    revision: i64,
    local: i64,
    [block, second]: [i64; 2],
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
    })
}

fn revision_from_db(table: &'static str, revision: i64) -> Result<ChunkRevision, DbError> {
    u32::try_from(revision)
        .map(ChunkRevision)
        .map_err(|_| DbError::corrupt(table, format!("{revision} is not a chunk revision")))
}
