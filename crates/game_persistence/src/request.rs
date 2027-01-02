//! What the server asks of its world database ([`Request`]) and what comes back ([`Reply`]).
//! The writer thread serves requests one at a time, in the order they were sent: a request
//! sees everything committed by the requests before it.

use std::num::NonZeroU32;

use game_protocol::{ItemId, PlayerId};
use game_voxel::registry::BlockNameRow;

use crate::chunk::{Checkpoint, ChunkKey, SavedChunk, SkyWrite};
use crate::meta::{MetaChange, MetaKey};
use crate::mod_data::ModEntry;
use crate::{
    DbError, EndingStep, LeftRealms, NewRealm, RealmId, StoredRealm, TickBatch, WaitingStack,
};

/// Number of a request, unique for the life of a [`crate::DbClient`]: its [`Reply`] carries it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct RequestId(pub u64);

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

/// What a world keeps by the name a pack gives it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum KeptName {
    /// A block, as the fluid that another keeps.
    Fluid,
    /// An item type: of stacks, of what blocks are to leave still, of what a player waits for.
    Item,
    /// A kind of creature.
    Creature,
    /// What gave some land its creatures.
    Spawn,
    /// What a player has of something.
    Gauge,
    /// What a creature has of something: its gauges are its file's, and no player has them.
    CreatureGauge,
    Status,
    Mode,
    /// A set of slots of a player.
    Inventory,
    /// How dangerous the world is.
    Danger,
    /// A realm beside the main one.
    Realm,
}

/// What was named `from` is named `to`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rename {
    pub kind: KeptName,
    pub from: String,
    pub to: String,
}

/// Which stack carries some data, by what the database knows it by.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum CarriedBy {
    Stack(i64),
    /// One that a block is to leave still.
    Owed {
        chunk: i64,
        place: i64,
    },
}

/// What a stack carries.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Carried {
    pub by: CarriedBy,
    pub data: Vec<u8>,
}

/// Names written otherwise in the whole world, outside the game's history (ADR 0023, at start-up, before anything is
/// read): each name, then what some stacks carry, in one transaction. No name is both a former one and one of today.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Renaming {
    pub names: Vec<Rename>,
    /// Of stacks that [`Request::Carrying`] found.
    pub carried: Vec<Carried>,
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
#[expect(
    clippy::large_enum_variant,
    reason = "about one a tick, almost always the largest variant: a box would only add an allocation"
)]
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
    /// Reads what each stack carries that has one of these bytes in it (start-up): [`Outcome::Carrying`].
    Carrying(Vec<Vec<u8>>),
    /// Writes a [`Renaming`] in one transaction: [`Outcome::Renamed`] with how many rows changed. Refused while the
    /// journal is halted; a failure writes nothing.
    Rename(Renaming),
    /// The world is opened at `at` of its clock: every chunk with cells time changes
    /// ([`crate::TimedRecord`]) that the last run left loaded, stopped or killed, is out of the loaded
    /// world since then. At start-up, before anything is loaded. [`Outcome::ReleasedTimed`].
    ReleaseTimed { at: u64 },
    /// Reads all that mods keep (start-up): [`Outcome::ModData`].
    ModData,
    /// Reserves the next `count` item ids, committed before the answer: [`Outcome::ItemIds`].
    /// A tick commit may then use them, in the order the requests were sent.
    ReserveItemIds { count: NonZeroU32 },
    /// The living realm of that name and key, made if there is none, committed before the answer:
    /// [`Outcome::RealmOpened`]. It has no end as long as it is not left. Refused while the journal is halted; a failure writes
    /// nothing and halts nothing.
    OpenRealm(NewRealm),
    /// Nobody is in these realms any more, which are closed, since the time `now` of the world's clock: one that ends does so once it has
    /// lasted as long as its file said, or `at_once`. [`Outcome::RealmsLeft`].
    LeaveRealms {
        which: LeftRealms,
        now: u64,
        at_once: bool,
    },
    /// Who may enter `realm` from now on, [`crate::MAX_REALM_MEMBERS`] at most; anyone if there is none: [`Outcome::RealmsLeft`].
    LetIn {
        realm: RealmId,
        players: Vec<PlayerId>,
    },
    /// One step of the end of a realm, of those whose time has come at `now`: a few rows, in one transaction. To be asked again as long
    /// as the answer names one: [`Outcome::RealmEnding`].
    EndRealms { now: u64 },
    /// Reads what waits for a player, once every request sent before is done: [`Outcome::Waiting`].
    Waiting(PlayerId),
}

/// What a request did, when it succeeded.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    ModData(Vec<ModEntry>),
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
    /// Each stack once.
    Carrying(Vec<Carried>),
    /// How many rows were written or taken out.
    Renamed(u64),
    ReleasedTimed,
    /// The first id of the block [`Request::ReserveItemIds`] reserved.
    ItemIds(ItemId),
    RealmOpened {
        realm: StoredRealm,
        /// It was made by this request.
        made: bool,
    },
    /// What was asked of some realms is written.
    RealmsLeft,
    RealmEnding(EndingStep),
    /// In the order it was put aside.
    Waiting {
        player: PlayerId,
        stacks: Vec<WaitingStack>,
    },
}

impl Outcome {
    /// The variant's name, for errors.
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::BlockNames(_) => "BlockNames",
            Self::ModData(_) => "ModData",
            Self::Recorded => "Recorded",
            Self::Meta(_) => "Meta",
            Self::MetaSet => "MetaSet",
            Self::Flushed => "Flushed",
            Self::TickCommitted(_) => "TickCommitted",
            Self::ChunkKeys(_) => "ChunkKeys",
            Self::Rewritten(_) => "Rewritten",
            Self::Carrying(_) => "Carrying",
            Self::Renamed(_) => "Renamed",
            Self::ReleasedTimed => "ReleasedTimed",
            Self::ItemIds(_) => "ItemIds",
            Self::RealmOpened { .. } => "RealmOpened",
            Self::RealmsLeft => "RealmsLeft",
            Self::RealmEnding(_) => "RealmEnding",
            Self::Waiting { .. } => "Waiting",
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
