//! What the server asks of its world database ([`Request`]) and what comes back ([`Reply`]).
//! The writer thread serves requests one at a time, in the order they were sent: a request
//! sees everything committed by the requests before it.

use game_voxel::BlockNameRow;

use crate::chunk::SavedChunk;
use crate::{DbError, TickBatch};

/// Number of a request, unique for the life of a [`crate::DbClient`]: its [`Reply`] carries it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct RequestId(pub u64);

/// A key of the `world_meta` table. Typed, so that no key is a free string.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MetaKey {
    /// The content hash of the world's block registry (ADR 0012) when the world was last
    /// opened, as `game_content::ContentHash` displays it: a change is logged.
    ContentHash,
    /// When a cheat was first used in this world (ADR 0031, step D5-5a2), UTC
    /// `YYYY-MM-DDTHH:MM:SSZ`; absent while none ever was. Written once, by the server; the
    /// world list shows it ([`peek_meta`](crate::peek_meta)).
    CheatsUsed,
}

impl MetaKey {
    /// Its text in the table. Never change one: worlds already store it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContentHash => "content_hash",
            Self::CheatsUsed => "cheats_used",
        }
    }
}

/// One request to the writer thread.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Request {
    /// Reads the whole block name table, by id: [`Outcome::BlockNames`].
    BlockNames,
    /// Appends rows to the block name table in one transaction, each at the next free id
    /// (one past the largest): a row that would reuse or skip an id fails the whole request
    /// ([`DbError::NotAppended`]) and nothing is written. [`Outcome::Recorded`].
    RecordBlockNames(Vec<BlockNameRow>),
    /// Reads one `world_meta` value: [`Outcome::Meta`].
    GetMeta(MetaKey),
    /// Sets one `world_meta` value: [`Outcome::MetaSet`].
    SetMeta { key: MetaKey, value: String },
    /// Answers once every request sent before is committed, after a passive WAL checkpoint:
    /// [`Outcome::Flushed`].
    Flush,
    /// Commits one tick's [`TickBatch`] in one transaction: its new players, joins, chunk
    /// journal rows, checkpoints and player saves (steps S4b-2 and S4c-2).
    /// [`Outcome::TickCommitted`] with the checkpoints now on disk. A failure writes nothing
    /// of the tick.
    CommitTick(TickBatch),
}

/// What a request did, when it succeeded.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    BlockNames(Vec<BlockNameRow>),
    Recorded,
    Meta(Option<String>),
    MetaSet,
    Flushed,
    /// The checkpoints of a [`Request::CommitTick`], each at the exact revision saved.
    TickCommitted(Vec<SavedChunk>),
}

impl Outcome {
    /// The variant's name, for errors.
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::BlockNames(_) => "BlockNames",
            Self::Recorded => "Recorded",
            Self::Meta(_) => "Meta",
            Self::MetaSet => "MetaSet",
            Self::Flushed => "Flushed",
            Self::TickCommitted(_) => "TickCommitted",
        }
    }
}

/// The answer to the request numbered `id`.
#[derive(Debug)]
pub struct Reply {
    pub id: RequestId,
    pub result: Result<Outcome, DbError>,
}

/// A request on its way to the writer thread.
#[derive(Debug)]
pub(crate) struct Envelope {
    pub id: RequestId,
    pub request: Request,
}
