//! [`DbSettings`]: the tunables of a world database (ADR 0006 amendment of 2026-12-10). Plain
//! values: the server fills them from its validated configuration (`server.ron`, ADR 0020),
//! and [`Default`] is the code default.

use std::time::Duration;

/// Default seconds between two passive WAL checkpoints.
pub const DEFAULT_CHECKPOINT_INTERVAL_SECS: u32 = 10;
/// Default wait for a lock held by another process (a database browser, a backup script).
pub const DEFAULT_BUSY_TIMEOUT_MS: u32 = 5_000;
/// Default time a tick commit that failed for a passing reason is tried again.
pub const DEFAULT_COMMIT_RETRY_MS: u32 = 10_000;
/// Default size the WAL file is truncated back to after a checkpoint, in MiB.
pub const DEFAULT_JOURNAL_SIZE_LIMIT_MIB: u32 = 64;
/// Default number of chunk readers (one read-only connection each).
pub const DEFAULT_READ_CONNECTIONS: u32 = 2;
/// Default capacity of the request queue (and of the reply and chunk load queues).
pub const DEFAULT_QUEUE_CAPACITY: usize = 1_024;

/// When a commit reaches the disk (`PRAGMA synchronous`, in WAL mode).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Durability {
    /// `NORMAL`: a commit survives a crash of the process; a power cut may lose the commits
    /// since the last checkpoint (at most about [`DbSettings::checkpoint_interval`]), never
    /// leaving a partial one: the database stays a consistent prefix of history (ADR 0024).
    #[default]
    Normal,
    /// `FULL`: every commit is flushed to the disk (one more sync per commit).
    Full,
}

/// How a world database is opened and served.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DbSettings {
    pub durability: Durability,
    /// Time between two passive checkpoints of the WAL into the database file, so a quiet
    /// world does not keep minutes of commits only in the WAL (SQLite's own trigger is 1000
    /// pages, whatever the time).
    pub checkpoint_interval: Duration,
    /// Wait for a lock held by another process before a request fails as busy.
    pub busy_timeout: Duration,
    /// How long a tick commit that failed for a reason that may pass (a lock held past
    /// `busy_timeout`, a full disk, a refused read or write) is tried again before the journal
    /// halts for good. The ticks after it wait in the queue meanwhile; if it never commits, they
    /// are lost with it. Zero: halt at the first failure.
    pub commit_retry: Duration,
    /// `PRAGMA journal_size_limit`, in bytes.
    pub journal_size_limit: u64,
    /// Chunk readers, each with its own read-only connection (at least one). 2 suits an SSD;
    /// 1 is better on a hard disk; more than 4 only after a measurement.
    pub read_connections: u32,
    /// Requests queued for the writer at most: a full queue refuses the next one
    /// ([`crate::SendError::Full`]), it never blocks the caller. Also the capacity of the reply
    /// queue and of the chunk load queue (where a full queue makes
    /// [`crate::ChunkLoads::load`] wait for room, on its caller's task pool). At least 1.
    pub queue_capacity: usize,
    /// Run `PRAGMA quick_check` when opening (reads the whole file).
    pub quick_check: bool,
}

impl Default for DbSettings {
    fn default() -> Self {
        Self {
            durability: Durability::Normal,
            checkpoint_interval: Duration::from_secs(u64::from(DEFAULT_CHECKPOINT_INTERVAL_SECS)),
            busy_timeout: Duration::from_millis(u64::from(DEFAULT_BUSY_TIMEOUT_MS)),
            commit_retry: Duration::from_millis(u64::from(DEFAULT_COMMIT_RETRY_MS)),
            journal_size_limit: u64::from(DEFAULT_JOURNAL_SIZE_LIMIT_MIB) * 1024 * 1024,
            read_connections: DEFAULT_READ_CONNECTIONS,
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            quick_check: true,
        }
    }
}
