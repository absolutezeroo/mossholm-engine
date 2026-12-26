//! What the server asks of its world database ([`Request`]) and what comes back ([`Reply`]).
//! The writer thread serves requests one at a time, in the order they were sent: a request
//! sees everything committed by the requests before it.

use std::num::NonZeroU32;

use game_protocol::ItemId;
use game_voxel::registry::BlockNameRow;

use crate::chunk::{Checkpoint, ChunkKey, SavedChunk, SkyWrite};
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
    /// When a cheat was first used in this world (ADR 0031), UTC
    /// `YYYY-MM-DDTHH:MM:SSZ`; absent while none ever was. Written once, by the server; the
    /// world list shows it ([`peek_meta`](crate::peek_meta)).
    CheatsUsed,
    /// A content removal under way (ADR 0037): what it removes, its backup and how far it got,
    /// in the server's format. Present from the removal's first batch to its last, which
    /// deletes it: a world opened with it resumes the removal without asking again.
    ContentRemoval,
    /// The ids an accepted removal made air (ADR 0037), in the server's format: their
    /// placeholders are no longer missing content.
    RemovedBlocks,
    /// The world's clock (ADR 0052): the game ticks it has run for, in decimal; absent reads 0.
    /// Written by the ticks alone ([`TickBatch::clock`]).
    WorldClock,
    /// The repairs of unreadable spawn chunks (ADR 0037, amendment of 2026-12-23), in the
    /// server's format: how many the world accepted, and the chunks its last start could not
    /// read, which the world list offers to repair.
    ChunkRepairs,
    /// The content hash of the world's blocks, without the items, when the world was made, never changed
    /// after: a chunk no one changed is generated again at each visit, so this tells whether its
    /// blocks still follow the rules they were generated for. Absent in the worlds made before
    /// 2026-12-23.
    CreationContentHash,
    /// What a flow read of the blocks the land is made of when the world was made
    /// (`game_content::worldgen::fluid_rest_hash`, ADR 0047), never changed after. Absent in the worlds made
    /// before 2026-12-25, until one opens with the content it was made with.
    FluidRestHash,
    /// The version of the generator's code, in decimal, that makes the land nobody went to: written
    /// when a person agrees to another than the one that made the world (ADR 0020, amendment of
    /// 2026-12-25). Absent: that one, of its `world.ron`.
    LandVersion,
    /// What the hour is computed from (ADR 0080), in the server's format; absent in a world nobody
    /// opened since it has one. Written when the world opens, then by the ticks
    /// ([`TickBatch::meta`]).
    DayAnchor,
    /// What the weather is computed from (ADR 0081), in the server's format: its secret and what was
    /// asked for. Absent in a world whose sky never had a weather. Written as [`Self::DayAnchor`].
    Weather,
}

impl MetaKey {
    /// Its text in the table. Never change one: worlds already store it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContentHash => "content_hash",
            Self::CheatsUsed => "cheats_used",
            Self::ContentRemoval => "content_removal",
            Self::RemovedBlocks => "removed_blocks",
            Self::WorldClock => "world_clock",
            Self::ChunkRepairs => "chunk_repairs",
            Self::CreationContentHash => "creation_content_hash",
            Self::FluidRestHash => "fluid_rest_hash",
            Self::LandVersion => "land_version",
            Self::DayAnchor => "day_anchor",
            Self::Weather => "weather",
        }
    }
}

/// A `world_meta` change of a [`Rewrite`]: the key set to a value, or deleted (`None`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MetaChange {
    pub key: MetaKey,
    pub value: Option<String>,
}

/// Chunks rewritten outside the game's history (ADR 0037, at start-up, before the world runs):
/// each checkpoint written as a tick's (its row replaced, all its journal rows deleted: its
/// bytes must contain them), each forgotten chunk deleted (the world never saved it), the sky
/// rows those checkpoints changed, then the `world_meta` changes, in one transaction. A chunk
/// is named once, checkpoint or forgotten; at most one sky write per chunk and one change per
/// key.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Rewrite {
    pub checkpoints: Vec<Checkpoint>,
    /// Chunks deleted with their journal: generated again when next acquired. What players
    /// built in them is lost: only with a person's consent, after a backup.
    pub forgotten: Vec<ChunkKey>,
    /// Their stored sky (ADR 0042), as a tick writes it: a row left as it was would keep
    /// the layers below in the shadow of blocks the rewrite removed.
    pub sky: Vec<SkyWrite>,
    pub meta: Vec<MetaChange>,
}

/// One page of [`Request::ChunkKeys`]: the rows read, those that are chunk keys and those that
/// are not (a damaged row: counted by the caller, never a reason to stop the walk), and the
/// stored value of the last row read, where the next page starts (`None`: the page was empty).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ChunkKeyPage {
    pub keys: Vec<ChunkKey>,
    pub invalid: Vec<i64>,
    pub last: Option<i64>,
    /// Rows read (keys and invalid ones together): fewer than asked means the walk is over.
    pub rows: usize,
}

/// The most keys one [`Request::ChunkKeys`] answers.
pub const MAX_CHUNK_KEYS_PAGE: u32 = 4_096;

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
    /// journal rows, checkpoints, what is stored beside them, player saves
    /// and the world's clock.
    /// [`Outcome::TickCommitted`] with the checkpoints now on disk. A failure writes nothing
    /// of the tick.
    CommitTick(TickBatch),
    /// The saved chunks' keys after the stored value `after` (from the first when `None`), in
    /// key order, at most `limit` rows (capped at [`MAX_CHUNK_KEYS_PAGE`]): a walk over every
    /// saved chunk, one page per request, resumed from [`ChunkKeyPage::last`].
    /// [`Outcome::ChunkKeys`].
    ChunkKeys { after: Option<i64>, limit: u32 },
    /// Writes a [`Rewrite`] in one transaction: [`Outcome::Rewritten`] with its checkpoints.
    /// Refused while the journal is halted; a failure writes nothing (and halts nothing: it is
    /// no tick).
    Rewrite(Rewrite),
    /// The world is opened at `at` of its clock: every chunk with cells time changes
    /// ([`crate::TimedRecord`]) that the last run left loaded, stopped or killed, is out of the loaded
    /// world since then. At start-up, before anything is loaded. [`Outcome::ReleasedTimed`].
    ReleaseTimed { at: u64 },
    /// Reserves the next `count` item ids, committed before the answer: [`Outcome::ItemIds`].
    /// A tick commit may then use them, in the order the requests were sent.
    ReserveItemIds { count: NonZeroU32 },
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
    ChunkKeys(ChunkKeyPage),
    /// The checkpoints of a [`Request::Rewrite`], each at the exact revision saved.
    Rewritten(Vec<SavedChunk>),
    ReleasedTimed,
    /// The first id of the block [`Request::ReserveItemIds`] reserved.
    ItemIds(ItemId),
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
            Self::ChunkKeys(_) => "ChunkKeys",
            Self::Rewritten(_) => "Rewritten",
            Self::ReleasedTimed => "ReleasedTimed",
            Self::ItemIds(_) => "ItemIds",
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
