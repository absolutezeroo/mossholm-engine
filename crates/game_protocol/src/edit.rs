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
    pub fn targeted(self) -> BlockPos {
        match self {
            Self::Break { block } => block,
            Self::Place { against, .. } => against,
        }
    }

    /// The cell the edit changes.
    pub fn cell(self) -> BlockPos {
        match self {
            Self::Break { block } => block,
            Self::Place { against, face, .. } => face.neighbor(against),
        }
    }
}

/// Client -> server messages of the intent channel (reliable ordered). Rare, player-driven
/// actions; the server rate limits each connection. Encoded size: at most 26 bytes.
///
/// Wire format: append variants at the end only (`ChunkAck` comes next, step S2), and bump
/// `PROTOCOL_VERSION`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ClientIntent {
    /// Apply `edit`. `seq` is chosen by the client (increasing, wrapping) and only echoed in
    /// the `EditAck`: the server never trusts it for anything else.
    EditRequest { seq: u32, edit: Edit },
}

/// The server's verdict on one `EditRequest`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum EditResult {
    /// Applied. Its `BlockChanged` was sent before this ack, on the same ordered channel.
    Accepted,
    /// Refused: `pos` is the cell the edit would have changed and `actual` the server's block
    /// there, which the client restores. `actual` is air when the server holds no block at
    /// `pos` (outside the world or not loaded): the client holds none either, so it writes
    /// nothing.
    Rejected { pos: BlockPos, actual: BlockId },
}
