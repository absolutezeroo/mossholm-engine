//! Persistence of a world: one SQLite file per world (`<world folder>/world.sqlite`, ADR 0006
//! and its amendments), served by a writer thread the tick talks to only through bounded
//! queues (ADR 0024, INV-09). No Bevy: the server wraps [`DbClient`] in a resource.
//!
//! - [`WorldDb::open`]: starts the writer thread, opens the file (PRAGMAs, integrity check,
//!   migrations from `migrations/`, never edited once committed).
//! - [`DbClient`]: [`Request`]s queued with `try_send`, [`Reply`]s drained with `try_recv`;
//!   blocking calls for start-up only.
//! - [`WriterThread`]: flushed and joined after the app has returned.
//!
//! Today the database holds the world's block name table (ADR 0009), `world_meta` (the
//! content hash) and the chunk tables with their key and blob types ([`ChunkKey`],
//! [`ChunkBlob`], step S4b-1); chunk requests (S4b), players (S4c) and items (ADR 0023 to
//! 0025) follow on the same writer and the same ordered stream.

mod batch;
mod chunk;
mod database;
mod error;
pub mod failpoints;
mod player;
mod request;
mod settings;
mod writer;

pub use batch::{NewPlayer, PlayerJoin, PlayerSave, TickBatch};
pub use chunk::{Checkpoint, ChunkBlob, ChunkCodec, ChunkKey, JournalEdit, SavedChunk};
pub use database::{MIN_SQLITE_VERSION, OpenInfo, PAGE_SIZE};
pub use error::{DbError, OpenError, SendError};
pub use player::{
    IdentityKey, IdentityProvider, MAX_SUBJECT_LEN, PlayerSession, PlayerSnapshot,
    player_id_from_db,
};
pub use request::{MetaKey, Outcome, Reply, Request, RequestId};
pub use settings::{
    DEFAULT_BUSY_TIMEOUT_MS, DEFAULT_CHECKPOINT_INTERVAL_SECS, DEFAULT_JOURNAL_SIZE_LIMIT_MIB,
    DEFAULT_QUEUE_CAPACITY, DEFAULT_READ_CONNECTIONS, DbSettings, Durability,
};
pub use writer::{
    ChunkLoads, DbClient, LoadAnswer, MAX_JOURNAL_ROWS, StoredChunk, WRITER_THREAD_NAME, WorldDb,
    WriterThread,
};
