//! What a client is told of what flies near its player (ADR 0106).

use game_voxel::{ItemTypeId, SubBlockPos};
use serde::{Deserialize, Serialize};

/// The most events one `WorldToClient::Flights` carries: 26 of at most 45 bytes keep the message under the
/// protocol's 1,200 bytes.
pub const MAX_FLIGHT_EVENTS: usize = 26;

/// Names a flight from when the client is told of it until it is told that it ended. Counted from the start of the
/// server's run and never given twice in it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct FlightId(pub u32);

/// What flies, as a client sees it: not who threw it, which it cannot know.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Flying {
    pub id: FlightId,
    /// Its place in the registry's list of projectiles, from 0.
    pub projectile: u16,
    /// What it is drawn as; without it, as its projectile says.
    pub item: Option<ItemTypeId>,
    /// The middle of its box.
    pub at: SubBlockPos,
    /// In units per tick.
    pub vel: SubBlockPos,
    /// How often it was thrown back so far.
    pub bounced: u8,
    /// As `LyingStack::improved`, of the stack that it is (protocol v84).
    pub improved: bool,
}

/// What happens to one. The client computes the way between its two events by the function the server flies it with
/// (`game_sim::step_flight`), and ends it where the second one says.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FlightEvent {
    /// It leaves now.
    Left(Flying),
    /// It was flying before the client was told of it.
    Here(Flying),
    /// It goes no further than `at`.
    Ended {
        id: FlightId,
        at: SubBlockPos,
        how: FlightEnd,
    },
}

/// Why a flight goes no further, for the client.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FlightEnd {
    /// Against a block.
    Block,
    /// On a body.
    Body,
    /// It flew for as long as it could, or to the edge of what is loaded.
    Late,
}
