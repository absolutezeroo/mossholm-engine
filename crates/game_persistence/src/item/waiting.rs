//! The stacks that players left in a realm that ended, which wait for them (ADR 0109), and what the writer answers as it takes one
//! out of the world, a few rows at a time.

use game_protocol::PlayerId;

use crate::{NamedRealm, StoredStack};

/// A stack that waits for a player ([`crate::ItemOwner::Waiting`]), with what it holds.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WaitingStack {
    pub stack: StoredStack,
    /// The realm it was left in, `pack:name`.
    pub realm: String,
    /// Until when, by the world's clock.
    pub until: u64,
    /// It comes back without being asked for.
    pub given: bool,
}

/// What one [`crate::Request::EndRealms`] did.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct EndingStep {
    /// The realm it was about: `None` when none was to end.
    pub realm: Option<NamedRealm>,
    /// Nothing is left of it.
    pub ended: bool,
    /// What was put aside for each player.
    pub waits: Vec<(PlayerId, WaitingStack)>,
}
