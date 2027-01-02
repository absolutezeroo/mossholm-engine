//! Block edits: the client's intent (client -> server, reliable ordered intent channel) and
//! the server's answer (`WorldToClient::EditAck`, `WorldToClient::BlockChanged`).
//!
//! The client predicts an edit, tags it with its own increasing `seq`, and keeps the
//! prediction until the server acknowledges that `seq` (Minecraft's model, ADR 0014). Every
//! value here has a fixed size: no length to bound, no float.

use game_voxel::{BlockId, BlockPos, Face, ItemTypeId};
use serde::{Deserialize, Serialize};

/// A player's edit intent: always a targeted block (and face), never a claimed world state.
/// The server re-checks everything (range, reach, rules) against its own world.
///
/// Also the edit type of the shared rules (`game_sim::try_edit`), so the client predicts
/// exactly what it sends.
///
/// Wire format: variant index then fields in order. Append variants at the end only.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Edit {
    /// Break `block`.
    Break { block: BlockPos },
    /// Place `block` by clicking `face` of the **aimed cell** `against` (the cell whose
    /// selection shape the ray hit, never rewritten by the client; ADR 0035, protocol v14).
    /// `game_sim::resolve_place` decides where it goes (the aimed cell when the block replaces
    /// or completes it, else the neighbour across `face`) and the state written, on the client
    /// to predict and on the server to decide. `block` names the block's **default** state (the
    /// only `PLACEABLE` one, ADR 0033); `aim` says how the player aimed (its hit point must lie
    /// on `face` of the aimed block's selection), from which `game_sim::placement_state`
    /// chooses the state placed.
    Place {
        against: BlockPos,
        face: Face,
        block: BlockId,
        aim: PlaceAim,
    },
    /// Break the part of the cell `block` a hit on `face` at `hit` (1/256 of the cell per
    /// axis, as `PlaceAim::hit`) lands on (ADR 0036 amendment: a cell holding two
    /// halves of two different blocks, each broken on its own; `game_sim::part_at`). Sent for
    /// a mixed cell; a plain `Break` of a mixed cell is refused.
    BreakPart {
        block: BlockPos,
        face: Face,
        hit: [u8; 3],
    },
    /// Interact with the block in cell `block` (ADR 0041, protocol v14): a hit on `face` at
    /// `hit` (as `BreakPart`'s) of the aimed cell, whose state the client sees as `expected`.
    /// `game_sim::resolve_interact` decides the state written (a `swing` opens away from the
    /// player or closes) from the world, the expected state compared first: a stale one, a
    /// second interact on the same cell in a frame, or a duplicate request is refused.
    Interact {
        block: BlockPos,
        face: Face,
        hit: [u8; 3],
        expected: BlockId,
    },
    /// Take the source of a fluid that lies in `cell`, whose state the client sees as `expected`, with what is in
    /// hand (ADR 0047, protocol v60). What is in hand is never said: the server knows it, and so what it becomes.
    Scoop { cell: BlockPos, expected: BlockId },
    /// Pour the `fluid` in hand, its source, by clicking `face` of the aimed cell `against` (protocol v60):
    /// `game_sim::resolve_poured` decides whether it goes there or beside. Refused when what the server knows in
    /// that hand holds another, or none.
    Pour {
        against: BlockPos,
        face: Face,
        fluid: BlockId,
    },
}

/// How a placement was aimed (protocol v14, ADR 0033): the player's choice; the
/// server computes the state from it, never takes one from the client. Every value decodes;
/// the rules check only that `hit` lies on the clicked face of the aimed block's selection
/// (ADR 0035: else the target changed since the click). 10 bytes at most on the
/// wire (`sneak` included).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct PlaceAim {
    /// Where the ray entered the clicked block, in 1/256 of a block per axis (x, y, z) from
    /// the cell's low corner, 255 the high side (three raw bytes).
    pub hit: [u8; 3],
    /// The look's heading, in `MoveInput::yaw`'s units: `0` faces −Z (north), a quarter turn
    /// (16,384) faces −X (west), counter-clockwise seen from above.
    pub yaw: u16,
    /// The look's pitch: `0` level, positive up, 16,384 straight up (a quarter turn per
    /// 16,384, like the yaw); values past ±16,384 read as straight up or down.
    pub pitch: i16,
    /// Whether the player sneaked while clicking (ADR 0036 amendment of
    /// 2026-12-18): a half-cell block clicked on a side is then placed vertical, against that
    /// side.
    pub sneak: bool,
}

impl PlaceAim {
    /// The aim at the centre of `face` of a full cube, level, facing north: what a click on a
    /// whole block's face sends from straight ahead (tools, bots and tests; the game sends
    /// the real ray's point).
    #[must_use]
    pub const fn at_face_centre(face: game_voxel::Face) -> Self {
        let hit = match face {
            game_voxel::Face::NegX => [0, 128, 128],
            game_voxel::Face::PosX => [255, 128, 128],
            game_voxel::Face::NegY => [128, 0, 128],
            game_voxel::Face::PosY => [128, 255, 128],
            game_voxel::Face::NegZ => [128, 128, 0],
            game_voxel::Face::PosZ => [128, 128, 255],
        };
        Self {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        }
    }
}

impl Edit {
    /// The block the player aims at: reach is measured to it. The cell a placement changes is
    /// not a function of the message (ADR 0035): `game_sim::edit_cells` decides it from the
    /// world (the aimed cell when it is replaced or completed, else its neighbour).
    #[must_use]
    pub const fn targeted(self) -> BlockPos {
        match self {
            Self::Break { block }
            | Self::BreakPart { block, .. }
            | Self::Interact { block, .. } => block,
            Self::Place { against, .. } | Self::Pour { against, .. } => against,
            Self::Scoop { cell, .. } => cell,
        }
    }
}

/// Client -> server messages of the intent channel (reliable ordered). Rare, player-driven
/// actions, stream acks and commands; the server bounds and rate limits each connection.
/// Encoded size: at most 41 bytes, except `Command`, at most about 520 (its line, 512 bytes
/// at most), `SetAppearance`, at most 1,108 (`MAX_SET_APPEARANCE_SIZE` in the tests), a
/// `Slot` that splits a stack, at most about 480 (`MAX_SPLIT_SLOTS`), and `Emote`, at most 72 (its
/// name, 64 bytes at most).
///
/// Wire format: append variants at the end only, and bump `PROTOCOL_VERSION`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ClientIntent {
    /// Apply `edit`. `seq` is chosen by the client (increasing, wrapping) and only echoed in
    /// the `EditAck`: the server never trusts it for anything else. `tick` is the last tick the
    /// client had simulated when it applied the edit itself (ADR 0070): the server applies it
    /// once it has simulated that tick, at once if it already has or if no client can be that
    /// far ahead.
    EditRequest { seq: u32, tick: u32, edit: Edit },
    /// "I received `count` more `ChunkData` messages" (ADR 0014): flow control of the
    /// server's in-flight window only. Cumulative over the ordered `World` channel, so it
    /// names no chunk (INV-18); the server never frees more than it has in flight, and
    /// counts the excess.
    ChunkAck { count: u16 },
    /// "Stream me the chunks within `chunks` chunks of my player, horizontally": the client's
    /// view distance (ADR 0014, amendment of 2026-12-10). A **request**, never trusted: the
    /// server clamps it to [`VIEW_DISTANCE_MIN`]`..=`[`VIEW_DISTANCE_MAX`], caps it at its own
    /// streaming radius, applies at most one change per cooldown (later requests replace the
    /// pending one) and answers with `WorldToClient::ViewDistance`. It names a radius around
    /// the player's server-validated position, never a chunk (INV-18). One raw byte.
    SetViewDistance { chunks: u8 },
    /// A command line the player typed, without its leading `/` (protocol v12, ADR 0031). The
    /// server parses it, checks the player's rights (from the link, never from the line) and
    /// answers `WorldToClient::CommandReply` with the same `request_id` (chosen by the client,
    /// only echoed). Rate limited per connection. At most `MAX_COMMAND_LINE_BYTES`, checked at
    /// decode.
    Command {
        request_id: u32,
        line: crate::CommandLine,
    },
    /// "This is my look" (ADR 0043 amendment of 2026-12-21): the player's profile look by
    /// names, sent when it joins and when it changes, until accounts provide it. A preference,
    /// never a state: the server resolves it against its own content (unknown names take its
    /// defaults, never a refusal), rate limits its changes per connection and replicates the
    /// result with the player. Bounded at decode (names, layer and colour counts).
    SetAppearance(crate::Appearance),
    /// "Show me the land within `chunks` chunks of my player beyond the full chunks": the
    /// client's far view (ADR 0046). A **request**, never trusted: the server clamps it to
    /// `0..=`[`crate::FAR_VIEW_MAX`] and its own cap, applies at most one change per cooldown
    /// and answers with `FarToClient::FarView`. It names a radius around the player's
    /// server-validated position, never a tile (INV-18); 0 turns the far view off. One byte.
    SetFarView { chunks: u8 },
    /// "I applied `count` more `FarToClient::Tile` messages": flow control of the server's
    /// tile window only, like `ChunkAck`; names no tile.
    TileAck { count: u16 },
    /// "I started mining `block` with `item` in hand", at `tick` (as `EditRequest`'s; protocol
    /// v19, ADR 0023). The server times the break that follows from when it applies this, on its
    /// own ticks: a break of a block that takes time is refused unless it was started long
    /// enough before. Sent only for such a block, and again when the player turns to another or
    /// changes what it holds. No answer. `item` is what the client says it holds, until there is
    /// an inventory; an id that names no item is a hand.
    Mine {
        tick: u32,
        block: BlockPos,
        item: Option<ItemTypeId>,
    },
    /// An action on slots of the player's inventory or of the open screen's container (protocol
    /// v22, ADR 0025). Ordered with the edits, so that a slot selected before a break is the one
    /// that breaks. The server computes the result and answers on the `Ui` channel.
    Slot(crate::SlotAction),
    /// "Open my inventory" (protocol v22): the server opens the screen its packs name for it
    /// (ADR 0071: only the server opens a screen).
    OpenInventory,
    /// The action of that index in the definition of the screen of `session` (protocol v22).
    ScreenAction { session: u16, action: u8 },
    /// "I closed the screen of `session`" (protocol v22). No answer.
    CloseScreen { session: u16 },
    /// "I mine no more what I started mining", at `tick` (protocol v23, ADR 0074): the break
    /// button let go, or nothing breakable aimed at. Needed neither for a block that broke, nor when
    /// another one is started. Without it (a client that never says so) the others see the player
    /// mine until some time past what the block takes. No answer.
    StopMining { tick: u32 },
    /// "I hold `item`" (`None`: nothing), sent when the player appears and when it changes
    /// (protocol v25, ADR 0074). What the client says it holds, until the server reads it from the
    /// inventory: only drawn by the others, no rule reads it. An id that names no item is an empty
    /// hand. The latest one counts, told to the others a few times a second at most. No answer.
    Hold { item: Option<ItemTypeId> },
    /// "Play `emote`", or "play none any more", at `tick`, the last one the client had simulated
    /// (protocol v27, ADR 0074): judged once the server has simulated it too, or the steps and the
    /// blocks before it would refuse it. The server knows each
    /// emote's rule: it plays none it has no rule for, none asked too soon after the last one, and
    /// none its player's movement or action would end at once. The latest one of a tick counts. No
    /// answer: what is played is replicated.
    Emote {
        tick: u32,
        emote: Option<crate::EmoteName>,
    },
    /// "Let me come back": a dead player's, once (protocol v44, ADR 0086). The server puts it at the
    /// spawn point, alive; of a player that is not dead, it does nothing. No answer: that it is alive
    /// is replicated.
    ComeBack,
    /// Its use is held on what is in its hand, an item that is consumed (protocol v48, ADR 0086), or
    /// no more: sent as it starts and as it stops, on the edits' channel. `tick`: the last one the client
    /// simulated, as [`Self::Emote`]'s. The server times it from its own answer, checks that the
    /// stack in the player's selected slot is of that type where items are paid for, and does what
    /// its content says once the time is over. The latest one of a tick counts. No answer: what is
    /// under way and each one consumed are replicated.
    Consume { tick: u32, item: Option<ItemTypeId> },
    /// It used what is in its hand where nothing else answers: no block to press, none to place,
    /// nothing to consume (protocol v49). Once a press, on the edits' channel. `tick`: the last one
    /// the client simulated, as [`Self::Emote`]'s. `item`: what it holds; `at`: the block it looks
    /// at within its reach, if any. The server checks the right to interact, the stack in the
    /// selected slot where items are paid for, the reach and the areas; the latest one of a tick
    /// counts, and one sent too soon after another waits. No answer: the mods' scripts are told.
    UseItem {
        tick: u32,
        item: ItemTypeId,
        at: Option<BlockPos>,
    },
    /// The player gave `value` to the input of that index in the definition of the screen of `session` (protocol
    /// v66, ADR 0071). Answered by a [`crate::UiToClient::ScreenInput`] while that session is open.
    ScreenInput {
        session: u16,
        input: u8,
        value: crate::InputValue,
    },
    /// The player pressed an action that commits it to what it was shown, which `offer` stands for (protocol v66, ADR
    /// 0071): the number of the last [`crate::UiToClient::ScreenOffer`] of that action. At any other number nothing is
    /// done. Answered by another such message.
    ScreenConfirm {
        session: u16,
        action: u8,
        offer: u32,
    },
    /// It used what is in its hand, `item`, or its empty hand, on the creature `creature`, which it draws under its
    /// crosshair nearer than any block (protocol v69, ADR 0102). Once a press, on the edits' channel, and only with
    /// what [`crate::CreaturesToClient::Takes`] says of its kind. `tick`: the last one the client simulated, as
    /// [`Self::Emote`]'s. The server checks that this client was told of the creature, its reach, that no block hides
    /// it, the right to interact, the areas and the stack in the selected slot; the latest one of a tick counts, and
    /// one sent too soon after another waits. No answer: what the creature does of it is told as all it does.
    UseOn {
        tick: u32,
        item: Option<ItemTypeId>,
        creature: crate::CreatureId,
    },
    /// The player strikes with what is in its hand (protocol v70, ADR 0101). Once a press, and again and again while
    /// the button is held down, on the edits' channel. `tick`: the last one the client simulated, as
    /// [`Self::Emote`]'s. The two others say how many ticks before it the other players and the creatures were
    /// drawn as they then were; the server puts them back by no more than its own bound. It names nobody: the
    /// server looks for who is struck from its own state of the attacker, as the blow lands, and holds the
    /// blows to their own pace; one sent too soon waits, one at most. No answer: the swing is replicated, and
    /// who is struck is told to all who see it.
    Strike {
        tick: u32,
        players_behind: u8,
        creatures_behind: u8,
    },
    /// The player lets go of what [`Self::Consume`] holds, for it to do what it does then (protocol v82, ADR 0106):
    /// an item that is drawn, whose power the server works out from its own times. `Consume` with no item ends it
    /// for nothing. `tick`: the last one the client simulated, as [`Self::Emote`]'s; the latest of the two in a tick
    /// counts. It says neither what is thrown, nor where, nor how hard: the server takes its own state of the player
    /// as it lets go. No answer: what flies is told to all who are near ([`crate::WorldToClient::Flights`]).
    LetGo { tick: u32 },
    /// "I have forgotten the land I was shown": the client's answer to the [`crate::EnterRealm`] of that `epoch` (protocol
    /// v86, ADR 0109), sent as soon as it has, not once the new land is drawn. Ordered with all it asks: what comes
    /// before it is of the land left, and the server does nothing of it; what comes after is of the new one. Another
    /// epoch than the one the server waits for is ignored. No answer: the creatures and the far land follow.
    RealmEntered { epoch: u32 },
}

/// Smallest view distance, in chunks, `ClientIntent::SetViewDistance` means: below it the
/// client would mesh nothing (it draws two chunks less than it is sent, ADR 0014). A smaller
/// request is clamped up by the server.
pub const VIEW_DISTANCE_MIN: u8 = 2;
/// Largest view distance, in chunks, `ClientIntent::SetViewDistance` means: the server's
/// code ceiling of the streaming radius. A larger request is clamped down by the server.
pub const VIEW_DISTANCE_MAX: u8 = 32;

/// The server's verdict on one `EditRequest`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum EditResult {
    /// Applied. Its `BlockChanged` was sent before this ack, on the same ordered channel.
    Accepted,
    /// Refused: `pos` is the cell the edit changes once the server's checks decided it (a
    /// placement's destination, ADR 0035), else the aimed cell (a refusal before the reach
    /// names nothing the message did not), and `actual` the server's block there. The client
    /// restores the cells it predicted itself. `actual` is air when the server holds no block at
    /// `pos` (outside the world or not loaded) or the client was not sent that chunk: the
    /// client holds none either, so it writes nothing. `actual_second` is the second part of
    /// a mixed cell there (ADR 0036 amendment), air otherwise, and `actual_fluid` the
    /// fluid the cell holds (ADR 0047), air for none.
    Rejected {
        pos: BlockPos,
        actual: BlockId,
        actual_second: BlockId,
        actual_fluid: BlockId,
    },
}
