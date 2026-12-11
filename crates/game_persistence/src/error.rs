//! Typed errors of the world database: opening ([`OpenError`]), a request ([`DbError`]),
//! queueing one without waiting ([`SendError`]). Never a panic: a corrupt or foreign file is
//! untrusted input.

use std::path::PathBuf;

use crate::Request;

/// Why a world database could not be opened. Each one names the file.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("cannot start the world database thread: {0}")]
    Thread(std::io::Error),
    #[error("cannot open {}: {source}", .path.display())]
    Connect { path: PathBuf, source: sqlx::Error },
    #[error(
        "{} fails its integrity check (PRAGMA quick_check):{}\nThe file is damaged: restore a \
         backup of the world; never delete its -wal file",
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
    #[error("world database: {0}")]
    Sql(#[from] sqlx::Error),
    #[error(
        "block name table: `{name}` cannot take id {id}, which is not the next free one (ids are \
         only appended, never reused)"
    )]
    NotAppended { id: u16, name: String },
    #[error("world database: invalid value in {table}: {detail}")]
    Corrupt { table: &'static str, detail: String },
    #[error("the world database writer has stopped")]
    Closed,
    #[error("the world database writer thread panicked")]
    Panicked,
    #[error(
        "{pending} database request(s) are still unanswered: a blocking call is for start-up, \
         before any queued request"
    )]
    Busy { pending: usize },
    #[error("the world database answered {found} to a request expecting {expected}")]
    UnexpectedOutcome {
        expected: &'static str,
        found: &'static str,
    },
    #[error(
        "{0} world database request(s) failed after the server stopped reading the answers \
         (each one is in the log)"
    )]
    Unreported(usize),
    #[error("world database: invalid tick batch: {0}")]
    InvalidBatch(String),
    #[error(
        "the world database refuses tick commits since a tick failed to commit: the ticks \
         after it assume it did (the server must stop editing the world)"
    )]
    JournalHalted,
    /// A join or a save of player `player` at a session the database does not hold (an older
    /// session writing after a newer one started, or no such player): the tick fails and the
    /// journal halts, never a silent overwrite (INV-29).
    #[error("world database: player {player} is not at session {session}")]
    StaleSession { player: u32, session: u32 },
}

/// A request [`crate::DbClient::try_send`] could not queue; it is given back.
#[derive(Debug, thiserror::Error)]
pub enum SendError {
    /// The writer is behind (a slow or stalled disk): the caller decides (refuse the action,
    /// retry next tick), never waits.
    #[error("the world database queue is full")]
    Full(Request),
    #[error("the world database writer has stopped")]
    Closed(Request),
}
