//! World streaming (server -> client, reliable ordered `World` channel).
//!
//! The server pushes chunks; the client never names a chunk it wants. See
//! ADR 0014 (server-pushed chunks, `World` channel) and ADR 0003 (amended).

use std::fmt;

use game_voxel::{
    BlockId, BlockPos, ChunkPos, ChunkRevision, Face, ItemTypeId, SubBlockPos,
    chunk::{ColumnMask, MAX_COMPRESSED_CHUNK_LEN},
};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::EditResult;
use crate::biomes::ChunkBiomes;
use crate::command::BoundedList;

/// Largest accepted [`EncodedChunk`]: the largest output of `ChunkStorage::encode_compressed`
/// (65 825 bytes, zstd's worst case for a 65 538-byte `Direct` chunk). A longer payload is
/// rejected before allocating.
pub const MAX_CHUNK_PAYLOAD_LEN: usize = MAX_COMPRESSED_CHUNK_LEN;

/// Bytes of a line a mod tells a player ([`WorldToClient::Notice`]).
pub const MAX_NOTICE_BYTES: usize = 256;

/// Emotes a mod's script offers one player at most ([`WorldToClient::EmotesOffered`]).
pub const MAX_OFFERED_EMOTES: usize = 64;

/// Server -> client messages of the `World` channel. One reliable ordered channel carries
/// chunk data, unloads, block changes and edit acks, so the client never sees an edit before
/// its chunk, and sees the `BlockChanged` of its own edit before the edit's `EditAck`.
///
/// Wire format: postcard encodes the variant index and the field order. Append new variants
/// at the end only, and bump `PROTOCOL_VERSION`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum WorldToClient {
    /// Full content of a chunk, at `revision`. Replaces any copy the client holds.
    ///
    /// Decoding does not validate `pos` nor block ids: the receiver checks
    /// `ChunkPos::is_in_world` and resolves ids against its registry before storing.
    ChunkData {
        pos: ChunkPos,
        revision: ChunkRevision,
        payload: ChunkPayload,
        /// The chunk's second layer, when one of its cells holds two parts (ADR 0036
        /// amendment: mixed cells): the second part of each cell, air elsewhere. Checked like
        /// `payload`.
        parts: Option<ChunkPayload>,
        /// The columns the sky reaches above the chunk's top (ADR 0042): no blocker in
        /// any chunk above it. The client lights the top of the stack it holds from it.
        sky: SkyMask,
        /// The chunk's fluid layer, when one of its cells holds a fluid (ADR 0047): each cell's
        /// fluid state, air elsewhere. Checked like `payload`, then against the blocks
        /// (`game_voxel::chunk::check_fluid_layers`).
        fluids: Option<ChunkPayload>,
        /// The biome of each of its columns (ADR 0019, protocol v36): the same in every chunk
        /// above and under it.
        biomes: ChunkBiomes,
    },
    /// The client may forget this chunk. Idempotent: unloading an unknown chunk is not an
    /// error.
    ChunkUnload { pos: ChunkPos },
    /// Block `pos` is now `block`; its chunk is now at `revision`, which must be the client's
    /// revision of that chunk + 1 (a gap is a bug). Sent to every client holding the chunk,
    /// the editor included. Decoding does not validate `pos` nor `block` (see `ChunkData`).
    BlockChanged {
        pos: BlockPos,
        block: BlockId,
        revision: ChunkRevision,
    },
    /// The server's verdict on the client's `EditRequest` number `seq`. Acks come in request
    /// order.
    EditAck { seq: u32, result: EditResult },
    /// The horizontal radius, in chunks, the server now streams around this client's player:
    /// its last `ClientIntent::SetViewDistance` clamped and capped by the server's streaming
    /// radius (ADR 0014, amendment of 2026-12-10). Sent once per applied request, after the
    /// `ChunkUnload`s that shrinking caused. The client fits its fog to it; it never changes
    /// what the client may ask. Decoding does not validate it (any byte is a radius).
    ViewDistance { chunks: u8 },
    /// The answer to the client's `ClientIntent::Command` number `request_id` (protocol v12,
    /// ADR 0031). Replies come in request order.
    CommandReply {
        request_id: u32,
        outcome: crate::CommandOutcome,
    },
    /// The commands this client's player may run, for completion (protocol v13,
    /// ADR 0031 "completion, first phase": names only; the ADR's `CapabilitiesChanged`). Sent
    /// when the player spawns and whenever its rights change what it may run, as one or more
    /// parts in order on this ordered channel: a part with `first` starts a new list (it
    /// replaces the client's), the following ones append. Only for completion: the server
    /// checks every command whatever the client believes.
    CommandNames {
        first: bool,
        names: crate::CommandNamesPart,
    },
    /// Cell `pos` now holds two parts, `first` and `second` (ADR 0036 amendment: the
    /// half of another block in a half-cell block's empty half); its chunk is now at
    /// `revision`, as `BlockChanged`. Sent instead of `BlockChanged` when the cell written is
    /// mixed (a `BlockChanged` writes a single block, clearing a second part). Decoding
    /// validates nothing: the client resolves both ids and normalizes the pair.
    CellChanged {
        pos: BlockPos,
        first: BlockId,
        second: BlockId,
        revision: ChunkRevision,
    },
    /// The columns the sky reaches above chunk `pos`'s top are now `sky` (ADR 0042): a
    /// block that stops the sky was placed or taken away above it. Sent to the clients holding
    /// `pos`, in order with its chunk's messages. Decoding validates nothing (any mask is a
    /// mask); a client not holding `pos` ignores it.
    SkyChanged { pos: ChunkPos, sky: SkyMask },
    /// A structure fell (ADR 0045): breaking the member at `cut` left parts
    /// of it without the ground, and the `BlocksChanged` that follow on this channel remove
    /// them (with the cells they owned). Sent to the clients holding a chunk the collapse
    /// changes, before those messages, after the cut's own `BlockChanged`. `toward` is the
    /// side it falls to (away from whoever broke it) and `seed` a draw for its animation: the
    /// client animates the cells the following changes remove (ADR 0045: the fall is the
    /// client's alone; no geometry travels). Decoding validates nothing.
    StructureCollapsed {
        cut: BlockPos,
        toward: Face,
        seed: u32,
    },
    /// Cells of chunk `chunk` changed, in order: `cells[i]` is the change that brought the
    /// chunk to revision `revision - (len - 1 - i)`, so `revision` must be the client's
    /// revision of that chunk plus the number of cells (as that many `BlockChanged`; a gap is
    /// a bug). Each cell now holds a single block. Sent where one server event changes many
    /// cells of a chunk at once (a collapse, ADR 0045), at most [`MAX_CHANGED_CELLS`] a
    /// message (more cells go in several). Decoding checks the count; the client checks each
    /// index (below 32,768) and each block id.
    BlocksChanged {
        chunk: ChunkPos,
        revision: ChunkRevision,
        cells: BoundedList<ChangedCell, MAX_CHANGED_CELLS>,
    },
    /// The fluids of cells of chunk `chunk` changed, in order (ADR 0047): `cells[i].block` is
    /// the fluid state cell `i` now holds (air for none), its blocks unchanged; revisions, bound
    /// and checks as [`Self::BlocksChanged`]. Sent where the server's flow, or a command,
    /// writes the fluid layer. Never sent for a fluid **displaced** by a block: the client
    /// derives it from the block change itself, by the rule the server applied
    /// (`BlockRegistry::fits_fluid`).
    FluidsChanged {
        chunk: ChunkPos,
        revision: ChunkRevision,
        cells: BoundedList<ChangedCell, MAX_CHANGED_CELLS>,
    },
    /// The world can no longer be saved (a full disk, a damaged database): the server refuses
    /// every edit for the rest of its run, and keeps nothing of what the player does from now
    /// on. Sent once to each client in game (protocol v15); a login is refused meanwhile
    /// (`RefusalReason::NotSaving`). The client tells its player; it changes nothing else.
    SavesStopped,
    /// Blocks came down (ADR 0045): what stood in each column's source cells goes to
    /// where the changes that follow on this channel put it, or broke there. Sent before those
    /// changes to the clients holding a chunk a column crosses, at most [`MAX_FALLEN_COLUMNS`] a
    /// message (more go in several). Those of a tick and its `BlocksPushed` come in the order they
    /// were made, each from where those before it left the blocks, then the changes. The changes
    /// alone are the world's: this says how to draw them, and a client may ignore it. Decoding
    /// checks the count; the client bounds each `height` and `distance` by [`MAX_FALLEN_CELLS`].
    ColumnsFell {
        columns: BoundedList<FallenColumn, MAX_FALLEN_COLUMNS>,
    },
    /// Blocks went one cell to a side together, pushed or pulled (ADR 0057). Sent before the
    /// changes that put them there, on this channel, to the clients holding a chunk one of them
    /// leaves or comes to. The changes alone are the world's: this says how to draw them, and a
    /// client may ignore it. Decoding checks the count; the client bounds the time.
    BlocksPushed { push: BlockPush },
    /// What hour it is (ADR 0080, protocol v35): sent when the client's player enters the world,
    /// when a command moves the hour, and when the world's clock stops or starts again. No timer
    /// sends it: the client computes the present hour from the tick it follows. Decoding
    /// validates nothing: the client bounds the rate and the ticks by its sky's day.
    DayTime(DayTime),
    /// What weather it is (ADR 0081, protocol v37): sent when the client's player enters the world, when
    /// a spell begins (the one after it is then known), and when a person asks for another. Nothing in
    /// a world whose sky has no weather. Decoding validates nothing: the client reads a weather its
    /// sky does not list as none.
    Weather(WeatherNow),
    /// An effect of particles starts (ADR 0083, protocol v40): a block's rule or a command asked for it.
    /// Sent after the changes of its tick to the clients near it that hold its chunk, at most a few a
    /// tick for each; those past that are not sent. It is only seen: a client may ignore it, and does
    /// when none of its packs has the effect. Decoding checks the name's form; the place may be any.
    Particles(ParticlesStarted),
    /// A sound starts (ADR 0084, protocol v41): a block's rule or a command asked for it. Sent as
    /// [`Self::Particles`], and as little needed: a client may ignore it, and does when none of its packs
    /// has the sound. Decoding checks the name's form; the place may be any.
    Sound(SoundStarted),
    /// A line a mod tells this player (ADR 0050, protocol v42), shown over the game for that
    /// many seconds. The client shows it as plain text and may drop it; decoding checks the
    /// length alone.
    Notice {
        text: crate::BoundedText<MAX_NOTICE_BYTES>,
        seconds: u8,
    },
    /// The emotes a mod's script offers this player, in order (ADR 0050, protocol v43): its
    /// client shows those alone until it leaves or is sent another list. The server refuses a
    /// request for another, whatever the client shows. Decoding checks the count and the names'
    /// form.
    EmotesOffered {
        emotes: BoundedList<crate::EmoteName, MAX_OFFERED_EMOTES>,
    },
    /// What the player has of its gauges (ADR 0086, protocol v44): sent to that player alone, as it
    /// enters the world and when a value was set or a rate changed, never as time passes (the client
    /// computes it). It says all of those the player may see. Decoding bounds their count alone: a
    /// number the client's registry has not is ignored, and a value is brought within its bounds, the
    /// registry's lowest and `max`.
    Gauges(GaugesNow),
    /// The player this client plays died (ADR 0086, protocol v44): sent to it alone, once. `words`:
    /// the key of what is said of it, a text of the packs' language files; without it, or when the
    /// client has no such text, its own words. `lines` (protocol v85): what harmed it lately, the last first,
    /// of the gauge that killed it alone; none when that gauge is not its to see. Decoding bounds their count and
    /// checks each name's form: a name that the client's packs say nothing of is shown as it is. That the player is dead is in its replicated
    /// `MoveAbilities`; it stays so until `ClientIntent::ComeBack`.
    Died {
        words: Option<crate::BoundedText<MAX_DEATH_WORDS_BYTES>>,
        lines: BoundedList<DeathLine, MAX_DEATH_LINES>,
    },
    /// What happens, in order, to the stacks that lie in the chunks near the player (ADR 0091, protocol
    /// v50): each one of a chunk when the client is first told of it, then what changes. Nothing for one at
    /// rest. Decoding checks the count of events: the client ignores an event of a stack it was not told of,
    /// and bounds how many it keeps.
    Lying {
        events: BoundedList<crate::LyingEvent, { crate::MAX_LYING_EVENTS }>,
    },
    /// The last use of an item was taken (protocol v60): it broke in the hand of who used it, its player or
    /// another. Sent as [`Self::Particles`], and as little needed: the client starts what its packs say of that
    /// item, which the server does not know. Decoding validates nothing: a client ignores an item its registry
    /// has not, and the place may be any.
    ItemBroke(ItemBroke),
    /// Whether players may harm one another in this world (ADR 0101, protocol v73): sent when a client in game
    /// takes it otherwise. One that was told nothing takes it that they do not. Its break button alone depends on it,
    /// striking a player it aims at or mining what is behind; the server judges each blow by its own rule. Decoding
    /// refuses what is neither.
    PlayersHarmPlayers(bool),
    /// What flies in the chunks the client holds (ADR 0106, protocol v82): each one as it leaves or as it comes into one of
    /// them, then its end, to whoever was told of it. Decoding checks the count of events: the client ignores the end of
    /// one it was not told of, one whose projectile its registry has not, and bounds how many it keeps.
    Flights {
        events: BoundedList<crate::FlightEvent, { crate::MAX_FLIGHT_EVENTS }>,
    },
    /// The player is in another realm (protocol v86, ADR 0109): before the first chunk of it, and before anything else
    /// that is told of it on this channel.
    EnterRealm(crate::EnterRealm),
    /// The player waited to go to another realm, and stays in its own (protocol v86, ADR 0109): that one does not open, or
    /// does not take it. Why is not said. The client shows it in its player's words; it may ignore it.
    StaysInRealm,
}

/// Longest key of a [`WorldToClient::Died`], in bytes: the longest a language file may have.
pub const MAX_DEATH_WORDS_BYTES: usize = 160;

/// The most lines of a [`WorldToClient::Died`].
pub const MAX_DEATH_LINES: usize = 5;

/// One thing that led to a player's death.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DeathLine {
    pub what: DeathPart,
    /// How many seconds before the death it was last so, whole.
    pub ago_s: u16,
}

/// See [`DeathLine`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DeathPart {
    /// A kind of harm took this much, in thousandths, all its times together.
    Harm {
        harm: crate::ContentName,
        taken: u32,
    },
    /// A status that protected the player from one of them ended.
    Ended { status: crate::ContentName },
}

/// The most gauges one message tells: as many as the packs may have.
pub const MAX_TOLD_GAUGES: usize = 64;

/// See [`WorldToClient::Gauges`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GaugesNow {
    /// The server's tick at which the values are true.
    pub tick: u32,
    pub gauges: crate::BoundedList<GaugeNow, MAX_TOLD_GAUGES>,
}

/// One gauge of a player at one tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GaugeNow {
    /// Its place in the registry's list of gauges, from 0.
    pub gauge: u8,
    /// In thousandths.
    pub value: i32,
    /// How much it goes up in a second, in thousandths, until it is at one of its bounds.
    pub rate: i32,
    /// Its highest value for this player now (protocol v62), in thousandths: a status may move it from the
    /// registry's.
    pub max: i32,
}

/// See [`WorldToClient::Particles`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ParticlesStarted {
    pub effect: crate::EffectName,
    pub at: StartsAt,
}

/// See [`WorldToClient::Sound`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SoundStarted {
    pub sound: crate::SoundName,
    pub at: StartsAt,
}

/// See [`WorldToClient::ItemBroke`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ItemBroke {
    pub item: ItemTypeId,
    /// About where the hand is.
    pub at: SubBlockPos,
}

/// Where an effect or a sound starts.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum StartsAt {
    /// In the block that is there, which it is about.
    Block(BlockPos),
    Point(SubBlockPos),
}

/// The weather, by the spells around a moment ([`WorldToClient::Weather`]). The client goes from one to
/// the next by itself, as the world's clock ([`DayTime`]) passes; it learns nothing past the next one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WeatherNow {
    /// The one that gives way to [`Self::present`]; `None` when the world began with it.
    pub previous: Option<WeatherSpell>,
    pub present: WeatherSpell,
    /// `None`: no end is known.
    pub next: Option<WeatherSpell>,
}

/// A weather from a date on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WeatherSpell {
    /// Its place among those the rules of the world's sky list, from 0.
    pub weather: u8,
    /// The world's clock when it begins, in ticks.
    pub from: u64,
}

/// The hour at one tick ([`WorldToClient::DayTime`]): what it is computed from ever after, with the
/// parts of the day, which the client has from the world's content.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DayTime {
    /// The server's tick at which the rest is true.
    pub tick: u32,
    /// The world's clock then, in ticks.
    pub clock: u64,
    /// The number of the day, from 0.
    pub day: u32,
    /// The ticks passed since that day began, at the sky's own rate.
    pub ticks: u32,
    /// How fast the hours pass, in 1/65,536 of the sky's own; 0: they stand still.
    pub rate: u32,
    /// The world's clock goes on, by one a tick.
    pub running: bool,
}

/// The most columns one [`WorldToClient::ColumnsFell`] carries: 48 of at most 21 bytes keep the
/// message under the protocol's 1,200 bytes.
pub const MAX_FALLEN_COLUMNS: usize = 48;

/// The most cells a [`FallenColumn`] is high, and comes down.
pub const MAX_FALLEN_CELLS: u16 = 256;

/// Blocks that came down together, in one column of a [`WorldToClient::ColumnsFell`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct FallenColumn {
    /// The cell its lowest block left.
    pub bottom: BlockPos,
    /// Blocks, from that one up.
    pub height: u16,
    /// Cells they came down.
    pub distance: u16,
}

/// The most cells a [`BlockPush`] names: the most blocks one push moves, and what its mover holds
/// out.
pub const MAX_PUSHED_CELLS: usize = 65;

/// Blocks that went one cell together ([`WorldToClient::BlocksPushed`]).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BlockPush {
    /// The cell of the block that moves them, which stays there.
    pub mover: BlockPos,
    /// The side they went to: back to the mover, when it pulls.
    pub toward: Face,
    /// Server ticks the way takes.
    pub ticks: u16,
    /// What comes out of the mover, when `cells` names the mover's own; air otherwise.
    pub out: BlockId,
    /// The cells they left, each so many cells from the mover's.
    pub cells: BoundedList<[i8; 3], MAX_PUSHED_CELLS>,
}

impl BlockPush {
    /// The push of `out` and the blocks at `left` by the block at `mover`. A cell too far from it
    /// to be named, or past [`MAX_PUSHED_CELLS`], is left out: it is drawn where it came at once.
    #[must_use]
    pub fn new(
        mover: BlockPos,
        toward: Face,
        ticks: u16,
        out: BlockId,
        left: impl IntoIterator<Item = BlockPos>,
    ) -> Option<Self> {
        let from = |a: i32, b: i32| i8::try_from(a.checked_sub(b)?).ok();
        let cells = left
            .into_iter()
            .filter_map(|at| {
                Some([
                    from(at.x, mover.x)?,
                    from(at.y, mover.y)?,
                    from(at.z, mover.z)?,
                ])
            })
            .take(MAX_PUSHED_CELLS)
            .collect();
        Some(Self {
            mover,
            toward,
            ticks,
            out,
            cells: BoundedList::new(cells)?,
        })
    }

    /// The cells they left, in the world: one that would be out of it is none.
    pub fn left(&self) -> impl Iterator<Item = BlockPos> + '_ {
        self.cells
            .as_slice()
            .iter()
            .map(|&[x, y, z]| {
                BlockPos::new(
                    self.mover.x.saturating_add(x.into()),
                    self.mover.y.saturating_add(y.into()),
                    self.mover.z.saturating_add(z.into()),
                )
            })
            .filter(|at| at.is_in_world())
    }
}

/// The most cells one [`WorldToClient::BlocksChanged`] or `FluidsChanged` carries: 128 cells of at most 6 bytes
/// keep the message under the protocol's 1,200 bytes.
pub const MAX_CHANGED_CELLS: usize = 128;

/// One cell of a [`WorldToClient::BlocksChanged`] (or `FluidsChanged`): its index in the chunk
/// (`LocalPos`'s `x + 32 z + 1024 y`) and the single block (or the fluid) it now holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ChangedCell {
    pub index: u16,
    pub block: BlockId,
}

/// The columns of a chunk the sky reaches above its top (ADR 0042). Most chunks are
/// open everywhere (above the ground) or nowhere (under it): one byte then.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SkyMask {
    /// Every column.
    Open,
    /// No column.
    Closed,
    /// Bit `x` of row `z`: column `(x, z)` open.
    Columns([u32; 32]),
}

impl SkyMask {
    /// The wire form of `columns`: one byte when every column or none is open.
    #[must_use]
    pub fn of(columns: ColumnMask) -> Self {
        if columns == ColumnMask::FULL {
            Self::Open
        } else if columns == ColumnMask::EMPTY {
            Self::Closed
        } else {
            Self::Columns(columns.rows())
        }
    }

    /// The columns it opens.
    #[must_use]
    pub const fn columns(self) -> ColumnMask {
        match self {
            Self::Open => ColumnMask::FULL,
            Self::Closed => ColumnMask::EMPTY,
            Self::Columns(rows) => ColumnMask::from_rows(rows),
        }
    }
}

/// Content of a chunk on the wire.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ChunkPayload {
    /// Every block is the same (most chunks: air or a single fill block). A few bytes, no codec.
    Uniform(BlockId),
    /// Output of `ChunkStorage::encode_compressed` (zstd over `encode`, protocol v8, ADR 0005
    /// note of 2026-12-10), to pass to `ChunkStorage::decode_compressed`, which bounds the
    /// decompressed size and validates the chunk. Bounded by [`MAX_CHUNK_PAYLOAD_LEN`]. The
    /// bytes are opaque at this layer: postcard neither compresses nor checks them.
    Encoded(EncodedChunk),
}

/// Bytes of an encoded chunk, at most [`MAX_CHUNK_PAYLOAD_LEN`] long: checked on construction
/// and before any allocation when decoding.
///
/// On the wire: varint length, then the raw bytes (postcard `bytes`, same layout as a
/// `Vec<u8>`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EncodedChunk(Vec<u8>);

impl EncodedChunk {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// An encoded chunk longer than [`MAX_CHUNK_PAYLOAD_LEN`].
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("encoded chunk of {len} bytes exceeds the {MAX_CHUNK_PAYLOAD_LEN}-byte limit")]
pub struct PayloadTooLarge {
    pub len: usize,
}

impl TryFrom<Vec<u8>> for EncodedChunk {
    type Error = PayloadTooLarge;

    fn try_from(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        if bytes.len() > MAX_CHUNK_PAYLOAD_LEN {
            return Err(PayloadTooLarge { len: bytes.len() });
        }
        Ok(Self(bytes))
    }
}

impl Serialize for EncodedChunk {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for EncodedChunk {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // postcard reads the length, takes that many input bytes (failing if the input is
        // shorter) and hands them to `visit_bytes` without allocating: the bound is checked
        // before the only copy.
        deserializer.deserialize_byte_buf(EncodedChunkVisitor)
    }
}

struct EncodedChunkVisitor;

impl Visitor<'_> for EncodedChunkVisitor {
    type Value = EncodedChunk;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at most {MAX_CHUNK_PAYLOAD_LEN} bytes of encoded chunk")
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        if v.len() > MAX_CHUNK_PAYLOAD_LEN {
            return Err(E::invalid_length(v.len(), &self));
        }
        Ok(EncodedChunk(v.to_vec()))
    }
}
