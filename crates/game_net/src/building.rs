//! What a player is told of how it builds (ADR 0024), set by the server only.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

/// On a player of a world where placed blocks are paid for out of the inventory: its client's
/// block bar shows the inventory. Replicated, not predicted; absent where blocks are free. Only
/// for display: the server takes the items whatever a client draws.
///
/// Wire format: postcard, no byte.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct PaysForBlocks;
