//! What a client is told of the creatures near its player (ADR 0096).

use game_voxel::{ItemTypeId, SubBlockPos};
use serde::{Deserialize, Serialize};

use crate::command::BoundedList;
use crate::input::MoveInput;
use crate::names::{ActName, ContentName, CreatureName};

/// The most events one [`CreaturesToClient::Events`] carries: 10 of at most 119 bytes keep the message under
/// the protocol's 1,200 bytes.
pub const MAX_CREATURE_EVENTS: usize = 10;

/// The most items one [`CreaturesToClient::Takes`] names: 3 bytes each at most.
pub const MAX_TAKEN_ITEMS: usize = 256;

/// Server -> client, on a channel of its own: what happens to the creatures near the client's player.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CreaturesToClient {
    /// In the order they happened. Sent when one comes near, changes what it does or goes, and from time to
    /// time for one that moves; nothing for one at rest.
    Events {
        events: BoundedList<CreatureEvent, MAX_CREATURE_EVENTS>,
    },
    /// What may be used on the creatures of a kind (protocol v69, ADR 0102): sent before the first of them that the
    /// client is told of, and not at all for a kind on which nothing is. A press with one of these on such a
    /// creature is for it ([`crate::ClientIntent::UseOn`]); with anything else, it is what it would be without it.
    Takes {
        kind: CreatureName,
        items: BoundedList<ItemTypeId, MAX_TAKEN_ITEMS>,
        /// So is an empty hand.
        bare: bool,
    },
    /// What comes from here on is of the realm of that [`crate::EnterRealm`] (protocol v86, ADR 0109), as
    /// [`crate::FarToClient::EnterRealm`]. The client knows no creature of it yet.
    EnterRealm { epoch: u32 },
}

impl CreaturesToClient {
    /// The most bytes a [`Self::Takes`] of `items` items takes: what it counts against a link's budget.
    #[must_use]
    pub const fn takes_bytes(items: usize) -> usize {
        69 + 3 * items
    }
}

/// Names a creature from when the client is told of it until it is told that it is gone. Counted from the
/// start of the server's run and never given twice in it: no row of the world's database.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub struct CreatureId(pub u32);

/// What happens to one. The client computes the way between two events by the function the server steps it
/// with (`game_sim::step_player`), its input held, and puts it where an event says when the two differ.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CreatureEvent {
    /// It is near: the first the client hears of it, or the whole of it again.
    Here {
        id: CreatureId,
        /// What it is (`creatures/<name>.ron` of a pack): the client finds its look by it.
        kind: CreatureName,
        /// Its body, by its number among those of the content the client was sent.
        body: u16,
        state: CreatureState,
        input: MoveInput,
        /// What tells it from the others of its kind, the same as long as it lives: the client draws its coat and
        /// its size by it.
        own: u8,
    },
    /// It is in this state now, and holds this input from here on.
    Does {
        id: CreatureId,
        state: CreatureState,
        input: MoveInput,
    },
    /// It is no more, or the client is told no more of it.
    Gone { id: CreatureId },
    /// It does this from here on, in place of what it did: sent when one of the two changes, and after
    /// `Here` for one that does something. For the client to draw, nothing else.
    Acts {
        id: CreatureId,
        /// What it plays while its body rests, a name of its look's `acts`.
        act: Option<ActName>,
        looks_at: Option<Looked>,
    },
    /// It makes this call now, once: a name of its look's `calls`. For the client to play, nothing else.
    Calls { id: CreatureId, call: ActName },
    /// A harm of this kind, `pack:name`, took something from it now. How much is not said. For the client to
    /// show, nothing else.
    Hurt { id: CreatureId, by: ContentName },
    /// It died where it is: it is no more, as after `Gone`.
    Dies { id: CreatureId },
    /// This is seen of it from here on besides what it does, a name of its look's `shown`, in place of what was
    /// (protocol v79, ADR 0102); `None`: nothing is, as after `Here`. Sent when it changes, and after `Here` for one of
    /// which something is seen. For the client to draw, nothing else.
    Shows {
        id: CreatureId,
        what: Option<ActName>,
    },
}

/// Whom a creature looks at.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Looked {
    /// The player whose feet are there now. No message names a player to a client: it follows the one it
    /// draws nearest to that place.
    Player(SubBlockPos),
    Creature(CreatureId),
}

impl CreatureEvent {
    /// The most bytes one like it ever takes: what it counts against a link's budget.
    #[must_use]
    pub const fn most_bytes(&self) -> usize {
        match self {
            Self::Here { .. } => 119,
            Self::Does { .. } => 50,
            Self::Gone { .. } | Self::Dies { .. } => 6,
            Self::Acts { .. } => 57,
            Self::Calls { .. } => 39,
            Self::Shows { .. } => 40,
            Self::Hurt { .. } => 71,
        }
    }
}

/// Everything the simulation moves a body from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct CreatureState {
    /// The middle of the bottom of its box.
    pub pos: SubBlockPos,
    /// In units per tick.
    pub vel: SubBlockPos,
    pub posture: WirePosture,
    pub on_ground: bool,
    pub jumping: bool,
    pub coyote_ticks: u8,
    pub jump_buffer_ticks: u8,
    pub prev_buttons: u8,
    pub prev_modes: u8,
}

/// The box a body is held in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum WirePosture {
    #[default]
    Standing,
    Sneaking,
    Swimming,
    Flying,
}
