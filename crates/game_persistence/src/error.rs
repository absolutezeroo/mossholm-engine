//! Typed errors of the world database: opening ([`OpenError`]), a request ([`DbError`]),
//! queueing one without waiting ([`SendError`]). Never a panic: a corrupt or foreign file is
//! untrusted input.

use std::path::PathBuf;

use game_protocol::{ItemId, PlayerId};

use crate::{PlayerSession, Request};

/// How a person puts a backup of a world back. SQLite reads the `-wal` file beside a database as
/// that database's own last changes, whichever file it was written for (sqlite.org,
/// `howtocorrupt.html`, "Mispairing database files and hot journals"): beside a backup, the one
/// of the damaged file would corrupt it. Moved, not deleted: it may hold the last changes made.
pub const HOW_TO_RESTORE: &str = "to put a backup back, first move world.sqlite, \
                                  world.sqlite-wal and world.sqlite-shm out of the world's \
                                  folder, those that are there, all of them (kept together, they \
                                  may still be read by somebody who knows how), then copy the \
                                  backup's world.sqlite in";

/// Why a world database could not be opened. Each one names the file.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("cannot start the world database thread: {0}")]
    Thread(std::io::Error),
    #[error("cannot open {}: {source}", .path.display())]
    Connect { path: PathBuf, source: sqlx::Error },
    #[error(
        "{} fails its integrity check (PRAGMA quick_check):{}\nThe file is damaged. If you have \
         a backup of the world: {HOW_TO_RESTORE}",
        .path.display(),
        bullet_list(.problems)
    )]
    Corrupt {
        path: PathBuf,
        problems: Vec<String>,
    },
    #[error(
        "{} was written by a newer build (its schema migration {version} is unknown to this \
         one): open it with that build",
        .path.display()
    )]
    NewerSchema { path: PathBuf, version: i64 },
    #[error("cannot bring {} to this build's schema: {source}", .path.display())]
    Migrate {
        path: PathBuf,
        source: sqlx::migrate::MigrateError,
    },
    #[error("the world database thread stopped while opening {}", .path.display())]
    ThreadGone { path: PathBuf },
}

fn bullet_list(items: &[String]) -> String {
    items.iter().map(|item| format!("\n  - {item}")).collect()
}

/// Why a request failed, or the writer thread ended badly.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// SQLite or sqlx failed (I/O, a lock held past `busy_timeout`, a constraint): a write
    /// rolled back.
    #[error("world database: {0}")]
    Sql(#[from] sqlx::Error),
    /// A block name row not at the next free id: the whole request wrote nothing.
    #[error(
        "block name table: `{name}` cannot take id {id}, which is not the next free one (ids are \
         only appended, never reused)"
    )]
    NotAppended { id: u16, name: String },
    /// A value read from `table` that this build never writes (the database is untrusted
    /// input): for a chunk, quarantine it, never regenerate over it.
    #[error("world database: invalid value in {table}: {detail}")]
    Corrupt { table: &'static str, detail: String },
    /// The writer thread has stopped (shutdown, or it never started): nothing was done.
    #[error("the world database writer has stopped")]
    Closed,
    /// The writer thread panicked: its last requests may be lost, the file is not.
    #[error("the world database writer thread panicked")]
    Panicked,
    /// A blocking call while `pending` requests are queued: refused, nothing sent.
    #[error(
        "{pending} database request(s) are still unanswered: a blocking call is for start-up, \
         before any queued request"
    )]
    Busy { pending: usize },
    /// A typed blocking call got the answer of another kind of request (a bug in the writer).
    #[error("the world database answered {found} to a request expecting {expected}")]
    UnexpectedOutcome {
        expected: &'static str,
        found: &'static str,
    },
    /// At shutdown: requests that failed when nobody could read their reply any more.
    #[error(
        "{0} world database request(s) failed after the server stopped reading the answers \
         (each one is in the log)"
    )]
    Unreported(usize),
    /// A tick batch the server could not mean (a server bug), refused before anything is
    /// written; the journal halts like after any failed tick.
    #[error("world database: invalid tick batch: {0}")]
    InvalidBatch(String),
    /// A tick failed to commit earlier: every later tick commit is refused, because the ticks
    /// queued after it assume it committed.
    #[error(
        "the world database refuses tick commits since a tick failed to commit: the ticks \
         after it assume it did (the server must stop editing the world)"
    )]
    JournalHalted,
    /// A join or a save of `player` at a `session` the database does not hold (an older
    /// session writing after a newer one started, or no such player): the tick fails and the
    /// journal halts, never a silent overwrite (INV-29).
    #[error(
        "world database: player {} is not at session {}",
        .player.get(),
        .session.get()
    )]
    StaleSession {
        player: PlayerId,
        session: PlayerSession,
    },
    /// A permission change expected a row that is not there (clearing a role nobody stored,
    /// revoking a grant nobody holds): the server and the database diverged, the
    /// tick fails and the journal halts, never a silent repair.
    #[error("world database: player {} has no {what} to remove", .player.get())]
    NotGranted { player: PlayerId, what: String },
    /// An item operation found its stack not as the server holds it, or a new one whose id was
    /// not reserved, was used before, or whose owner is not there: the server and the database
    /// diverged, the tick fails and the journal halts, never a silent repair.
    #[error("world database: item {} is not as the server holds it", .item.get())]
    ItemDiverged { item: ItemId },
    /// The world's clock would go back (ADR 0052): a server that runs a world without the clock
    /// it was opened with. The tick fails and the journal halts: every time stored so far would be
    /// ahead of the clock.
    #[error("world database: the world's clock would go back to {clock}")]
    ClockBack { clock: u64 },
    /// A realm that was not to be made ([`crate::NewRealm::may_make`]), and there is none of that name and key.
    #[error("world database: no such realm")]
    NoRealm,
    /// A read the server could not mean (a server bug, such as a surface load over more
    /// chunk columns than its bound), refused before anything is read.
    #[error("world database: invalid read: {0}")]
    InvalidRead(String),
}

impl DbError {
    /// [`DbError::Corrupt`]: `detail` about a value read from `table`.
    pub(crate) fn corrupt(table: &'static str, detail: String) -> Self {
        Self::Corrupt { table, detail }
    }
}

/// A request [`crate::DbClient::try_send`] could not queue; it is given back, boxed (a tick's
/// batch is large, and this path is rare).
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    /// The writer is behind (a slow or stalled disk): the caller decides (refuse the action,
    /// retry next tick), never waits.
    #[error("the world database queue is full")]
    Full(Box<Request>),
    #[error("the world database writer has stopped")]
    Closed(Box<Request>),
}

impl DbError {
    /// Whether the same thing asked again would fail the same way: what is stored, or what was asked, is refused. Any
    /// other is of the disk, of another program or of a server that stops, and may pass.
    #[must_use]
    pub fn lasts(&self) -> bool {
        match self {
            Self::Sql(sqlx::Error::Database(error)) => {
                !matches!(error.kind(), sqlx::error::ErrorKind::Other)
            }
            Self::Corrupt { .. }
            | Self::UnexpectedOutcome { .. }
            | Self::InvalidRead(_)
            | Self::NoRealm => true,
            _ => false,
        }
    }
}
