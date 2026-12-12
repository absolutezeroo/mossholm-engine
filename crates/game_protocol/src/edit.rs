//! Block edits: the client's intent (client -> server, reliable ordered intent channel) and
//! the server's answer (`WorldToClient::EditAck`, `WorldToClient::BlockChanged`).
//!
//! The client predicts an edit, tags it with its own increasing `seq`, and keeps the
//! prediction until the server acknowledges that `seq` (Minecraft's model, ADR 0014). Every
//! value here has a fixed size: no length to bound, no float.

use game_voxel::{BlockId, BlockPos, Face};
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
    /// Place `block` against `face` of `against`, i.e. at `face.neighbor(against)`.
    Place {
        against: BlockPos,
        face: Face,
        block: BlockId,
    },
}

impl Edit {
    /// The block the player aims at: reach is measured to it.
    #[must_use]
    pub const fn targeted(self) -> BlockPos {
        match self {
            Self::Break { block } => block,
            Self::Place { against, .. } => against,
        }
    }

    /// The cell the edit changes.
    #[must_use]
    pub const fn cell(self) -> BlockPos {
        match self {
            Self::Break { block } => block,
            Self::Place { against, face, .. } => face.neighbor(against),
        }
    }
}

/// Client -> server messages of the intent channel (reliable ordered). Rare, player-driven
/// actions, stream acks and commands; the server bounds and rate limits each connection.
/// Encoded size: at most 26 bytes, except `Command`, at most about 520 (its line, 512 bytes
/// at most).
///
/// Wire format: append variants at the end only, and bump `PROTOCOL_VERSION`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ClientIntent {
    /// Apply `edit`. `seq` is chosen by the client (increasing, wrapping) and only echoed in
    /// the `EditAck`: the server never trusts it for anything else.
    EditRequest { seq: u32, edit: Edit },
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
    /// Refused: `pos` is the cell the edit would have changed and `actual` the server's block
    /// there, which the client restores. `actual` is air when the server holds no block at
    /// `pos` (outside the world or not loaded) or the client was not sent that chunk: the
    /// client holds none either, so it writes nothing.
    Rejected { pos: BlockPos, actual: BlockId },
}
