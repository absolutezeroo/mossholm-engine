//! Another land is shown to the client (ADR 0109): what it is told of it, before its first chunk.

use game_voxel::ChunkPos;
use serde::{Deserialize, Serialize};

use crate::ContentName;

/// Its player is in another realm from here on. What comes before it on the `World` channel is of the land left, what
/// comes after of the new one; on the creatures' and the far channels, a mark of the same `epoch` tells them apart
/// ([`crate::CreaturesToClient::EnterRealm`], [`crate::FarToClient::EnterRealm`]). The client forgets the land it was
/// shown and answers [`crate::ClientIntent::RealmEntered`]; until then the server takes nothing from it that names a
/// place or a creature.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct EnterRealm {
    /// Counted by the server for each link, from 1. It tells the answer to this one from a late one to another.
    pub epoch: u32,
    /// The file that describes it, for the player to read its name; `None` for the main one.
    pub realm: Option<ContentName>,
    /// The sky over it, by its place among those of the registry snapshot: the biomes of its chunks are numbered by it.
    /// `None`: that of the world.
    pub sky: Option<u16>,
    /// Its hour was fixed by its file: `DayTime` counts it in the day of an hour that stands still
    /// (`game_sim::DayAnchor::still`), no longer in that of the world's sky.
    pub own_day: bool,
    /// How far it goes, in chunks each way from its origin: nothing is beyond, and a body stops there as at the edge of
    /// the world. `None`: as far as the world.
    pub edge: Option<u16>,
    /// The chunk its player is put in: the land to wait for.
    pub arrival: ChunkPos,
}
