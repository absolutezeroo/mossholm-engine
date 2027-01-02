//! [`SavesOf`]: the saves as one realm has them. A position names a chunk of one realm only, and the saves are those
//! of all (one batch and one transaction a tick, ADR 0109): what names a chunk by its position is asked of a view of
//! them, so that none can be recorded without its realm.

use std::ops::{Deref, DerefMut};

use game_persistence::RealmId;
use game_voxel::ChunkPos;

use super::ChunkSaves;
use crate::realm::RealmChunk;

/// The saves ([`ChunkSaves`], which it gives for all that is of no chunk), seen from a realm.
#[derive(Debug)]
pub struct SavesOf<S> {
    pub(super) realm: RealmId,
    saves: S,
}

/// What a system records of one realm.
pub type RealmSaves<'a> = SavesOf<&'a mut ChunkSaves>;

impl ChunkSaves {
    /// What is known of the chunks of `realm`.
    pub fn of(&self, realm: RealmId) -> SavesOf<&Self> {
        SavesOf { realm, saves: self }
    }

    /// As [`Self::of`], to record what changed there.
    pub fn of_mut(&mut self, realm: RealmId) -> SavesOf<&mut Self> {
        SavesOf { realm, saves: self }
    }
}

impl<S> SavesOf<S> {
    /// Which realm they are of.
    pub(crate) fn realm(&self) -> RealmId {
        self.realm
    }

    pub(super) fn chunk(&self, pos: ChunkPos) -> RealmChunk {
        RealmChunk {
            realm: self.realm,
            pos,
        }
    }
}

impl<S: Deref<Target = ChunkSaves>> Deref for SavesOf<S> {
    type Target = ChunkSaves;

    fn deref(&self) -> &ChunkSaves {
        &self.saves
    }
}

impl<S: DerefMut<Target = ChunkSaves>> DerefMut for SavesOf<S> {
    fn deref_mut(&mut self) -> &mut ChunkSaves {
        &mut self.saves
    }
}
