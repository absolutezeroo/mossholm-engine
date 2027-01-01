//! What a client is told of the stacks that lie in the world near its player (ADR 0091).

use std::num::NonZeroU16;

use game_voxel::{ItemTypeId, SubBlockPos};
use serde::{Deserialize, Serialize};

/// The most events one `WorldToClient::Lying` carries: 24 of at most 48 bytes keep the message under the
/// protocol's 1,200 bytes.
pub const MAX_LYING_EVENTS: usize = 24;

/// Names a lying stack from when the client is told of it until it is told that it is gone. Counted from the
/// start of the server's run and never given twice in it; it is not the stack's `ItemId`, which says how many
/// the world has made.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct LyingId(pub u32);

/// A stack that lies in the world, as a client sees it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LyingStack {
    pub id: LyingId,
    pub kind: ItemTypeId,
    pub count: NonZeroU16,
    /// The middle of the bottom of its box.
    pub at: SubBlockPos,
    /// In units per tick; none when it rests.
    pub vel: SubBlockPos,
    /// The way it points, stuck in a block: it rests there until it is said to move (protocol v82, ADR 0106).
    pub points: Option<Points>,
    /// Whether something improves it, by what it is drawn: by what is not said (protocol v84, ADR 0107).
    pub improved: bool,
}

/// Which way something points, as `MoveInput::yaw` and `MoveInput::pitch` say it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Points {
    pub yaw: u16,
    pub pitch: i8,
}

/// What happens to one. The client computes the way between two events by the function the server steps it with
/// (`game_sim::step_lying`), and puts it where an event says when the two differ.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum LyingEvent {
    /// It was there before the client was told of its chunk.
    Here(LyingStack),
    /// Someone threw it, or something gave it, now.
    Came(LyingStack),
    /// It is at `at` and goes that way: what held it is gone, or something pushed it.
    Moves {
        id: LyingId,
        at: SubBlockPos,
        vel: SubBlockPos,
    },
    /// It came to rest at `at`.
    Rests { id: LyingId, at: SubBlockPos },
    /// It is `count` items from now on: another joined it.
    Count { id: LyingId, count: NonZeroU16 },
    /// Somebody whose body's middle is at `to` took some of it; `left` stay, 0 when it was all.
    Taken {
        id: LyingId,
        to: SubBlockPos,
        left: u16,
    },
    /// It is no more, or the client is told no more of it.
    Gone { id: LyingId, why: LyingEnd },
}

/// Why a client is told no more of a lying stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum LyingEnd {
    /// It is too far from the player now.
    Away,
    /// It lay for as long as it could.
    Late,
    /// It joined another beside it, whose `Count` comes in the same message or the next.
    Joined,
    /// Something destroyed it.
    Destroyed,
}
