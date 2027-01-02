//! What the crate's unit tests share: a temporary folder per test, a current-thread runtime
//! like the writer's, opening a database or a whole world on a real file, chunk rows to commit,
//! tick commits, raw statements and reply polling. Test builds only.

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use game_protocol::{ChunkPayload, EncodedChunk};
use game_voxel::{
    BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos, registry::BlockNameRow,
};

use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{ConnectOptions, Connection};

use crate::database::{Database, OpenInfo};
use crate::{
    Checkpoint, ChunkBlob, ChunkKey, DbClient, DbError, DbSettings, JournalEdit, Outcome, RealmId,
    RealmRows, Reply, Request, SavedChunk, TickBatch, WorldDb,
};

/// A fresh folder under the system's temporary folder, removed when dropped. One per test
/// (named after it): `cargo test` runs the tests of a binary on threads of one process.
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    pub(crate) fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("voxel-db-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The world database file in it.
    pub(crate) fn db(&self) -> PathBuf {
        self.0.join("world.sqlite")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs `future` on a current-thread runtime, as the writer thread does.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(future)
}

/// The database of `temp`, opened (or created) with the default settings, without a writer
/// thread.
pub(crate) async fn open(temp: &TempDir) -> Database {
    open_with_info(temp).await.0
}

/// [`open`], with what opening found.
pub(crate) async fn open_with_info(temp: &TempDir) -> (Database, OpenInfo) {
    Database::open(&temp.db(), &DbSettings::default())
        .await
        .unwrap()
}

/// The world of `temp` behind its writer thread, as the server opens it.
pub(crate) fn open_world(temp: &TempDir, settings: DbSettings) -> WorldDb {
    WorldDb::open(&temp.db(), settings).unwrap()
}

/// Another connection taking `temp`'s write lock (`BEGIN IMMEDIATE`) and keeping it until
/// [`release_write_lock`]: the writer's next transaction waits for it (up to
/// `busy_timeout`), readers do not.
pub(crate) async fn hold_write_lock(temp: &TempDir) -> SqliteConnection {
    let mut blocker = SqliteConnectOptions::new()
        .filename(temp.db())
        .connect()
        .await
        .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut blocker)
        .await
        .unwrap();
    blocker
}

/// Ends [`hold_write_lock`]'s transaction and closes its connection.
pub(crate) async fn release_write_lock(mut blocker: SqliteConnection) {
    sqlx::query("COMMIT").execute(&mut blocker).await.unwrap();
    blocker.close().await.unwrap();
}

/// A block name row.
pub(crate) fn row(id: u16, name: &str) -> BlockNameRow {
    BlockNameRow {
        id: BlockId(id),
        name: name.to_owned(),
    }
}

/// The key of chunk `(x, 0, -x)`, inside the world for any `x` a test uses.
pub(crate) fn key(x: i32) -> ChunkKey {
    ChunkKey::main(ChunkPos::new(x, 0, -x)).unwrap()
}

/// A journal row: cell `index` of `chunk` set to `block`, bringing it to `revision`.
pub(crate) fn edit(chunk: ChunkKey, revision: u32, index: u16, block: u16) -> JournalEdit {
    JournalEdit {
        chunk,
        revision: ChunkRevision(revision),
        local: LocalPos::from_index(index).unwrap(),
        block: BlockId(block),
        second: BlockId::AIR,
        fluid: BlockId::AIR,
    }
}

/// A checkpoint of `chunk` at `revision` holding `storage`, with the bytes the wire would send.
pub(crate) fn checkpoint(chunk: ChunkKey, revision: u32, storage: &ChunkStorage) -> Checkpoint {
    let payload = match storage {
        ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
        _ => ChunkPayload::Encoded(
            EncodedChunk::try_from(storage.encode_compressed().unwrap()).unwrap(),
        ),
    };
    Checkpoint {
        chunk,
        revision: ChunkRevision(revision),
        blob: ChunkBlob::from_payload(&payload).unwrap(),
        parts: None,
        fluids: None,
    }
}

/// A checkpoint of `chunk` at `revision`, every cell `block`.
pub(crate) fn uniform_checkpoint(chunk: ChunkKey, revision: u32, block: u16) -> Checkpoint {
    checkpoint(chunk, revision, &ChunkStorage::Uniform(BlockId(block)))
}

/// Commits `batch` through the database directly (no writer thread): it must commit.
pub(crate) async fn commit(db: &Database, batch: TickBatch) -> Vec<SavedChunk> {
    match try_commit(db, batch).await {
        Ok(Outcome::TickCommitted(saved)) => saved,
        other => panic!("the tick did not commit: {other:?}"),
    }
}

/// Commits `batch` through the database directly, whatever the answer.
pub(crate) async fn try_commit(db: &Database, batch: TickBatch) -> Result<Outcome, DbError> {
    db.handle(Request::CommitTick(batch)).await
}

/// What `realm` has beside its chunks, read on the writer connection.
pub(crate) async fn realm_rows(db: &Database, realm: RealmId) -> RealmRows {
    let mut connection = db.writer().acquire().await.unwrap();
    crate::writer::load_realm(&mut connection, realm)
        .await
        .unwrap()
}

/// A parameter of [`execute`].
#[derive(Debug)]
pub(crate) enum Value {
    Int(i64),
    Text(&'static str),
    Blob(Vec<u8>),
    /// SQL `NULL`.
    Null,
}

/// Integer parameters of [`execute`].
pub(crate) fn ints(values: &[i64]) -> Vec<Value> {
    values.iter().copied().map(Value::Int).collect()
}

/// Runs `sql` with its parameters on the writer connection: the rows it changed.
pub(crate) async fn execute(
    db: &Database,
    sql: &'static str,
    values: Vec<Value>,
) -> Result<u64, sqlx::Error> {
    let mut query = sqlx::query(sql);
    for value in values {
        query = match value {
            Value::Int(value) => query.bind(value),
            Value::Text(value) => query.bind(value),
            Value::Blob(value) => query.bind(value),
            Value::Null => query.bind(None::<i64>),
        };
    }
    query
        .execute(db.writer())
        .await
        .map(|done| done.rows_affected())
}

/// Generous: the writer runs on its own thread, the test only polls.
const REPLY_DEADLINE: Duration = Duration::from_secs(30);

/// Polls `client` (as the tick does, once per "tick") until a reply arrives.
pub(crate) fn next_reply(client: &mut DbClient) -> Reply {
    let deadline = Instant::now() + REPLY_DEADLINE;
    loop {
        if let Some(reply) = client.try_recv().unwrap() {
            return reply;
        }
        assert!(
            Instant::now() < deadline,
            "no reply after {REPLY_DEADLINE:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
