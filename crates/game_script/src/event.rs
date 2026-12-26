//! What happens in a server, as the scripts hear it.

use crate::bindings::{
    BlocksBrokenEvent, BlocksPlacedEvent, BlocksUsedEvent, EmotesAskedEvent, Hook,
    PlayersJoinedEvent, PlayersLeftEvent,
};

/// Something that happened, which the scripts that hear it run for.
#[derive(Clone, Debug)]
pub enum Event {
    BlocksBroken(BlocksBrokenEvent),
    BlocksPlaced(BlocksPlacedEvent),
    BlocksUsed(BlocksUsedEvent),
    PlayersJoined(PlayersJoinedEvent),
    PlayersLeft(PlayersLeftEvent),
    EmotesAsked(EmotesAskedEvent),
}

impl Event {
    #[must_use]
    pub fn hook(&self) -> Hook {
        match self {
            Self::BlocksBroken(_) => Hook::BlocksBroken,
            Self::BlocksPlaced(_) => Hook::BlocksPlaced,
            Self::BlocksUsed(_) => Hook::BlocksUsed,
            Self::PlayersJoined(_) => Hook::PlayersJoined,
            Self::PlayersLeft(_) => Hook::PlayersLeft,
            Self::EmotesAsked(_) => Hook::EmotesAsked,
        }
    }
}
