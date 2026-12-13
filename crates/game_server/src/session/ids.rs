//! The `PlayerId` allocator (step S4c-5a of `reports/Player persistence S4c.md`, decision 2):
//! the tick gives each new player the next id, written with its rows in the tick's batch.
//! It starts at the world database's floor (`OpenInfo::next_player`: past every id ever
//! written, so an id is never reused, INV-29) and never goes back.

use bevy::prelude::*;
use game_protocol::PlayerId;

/// The next `PlayerId` to give. `None` once every `u32` id was given: new players are refused
/// (existing ones still join). Neither `Clone` nor `Copy`: a copy would give the same ids
/// again (a commit failing on the key, which halts the saves). Never `init_resource` it in a
/// plugin: with a world database it must start at the database's floor
/// (`LoadedWorld::player_ids`).
#[derive(Resource, PartialEq, Eq, Debug)]
pub struct PlayerIds {
    next: Option<PlayerId>,
}

impl Default for PlayerIds {
    /// A world without a database (tests): ids from [`PlayerId::FIRST`].
    fn default() -> Self {
        Self::starting_at(Some(PlayerId::FIRST))
    }
}

impl PlayerIds {
    /// Ids from `next` on (the world database's floor), none if `None`.
    pub const fn starting_at(next: Option<PlayerId>) -> Self {
        Self { next }
    }

    /// The next id to give (every smaller one was given in this world); `None` once they
    /// are all given.
    pub const fn next(&self) -> Option<PlayerId> {
        self.next
    }

    /// The next id, never given before; `None` once they are all given.
    pub fn allocate(&mut self) -> Option<PlayerId> {
        let id = self.next?;
        self.next = id.next();
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_given_once_each_from_the_floor_up_to_the_last() {
        let mut ids = PlayerIds::starting_at(PlayerId::new(7));
        assert_eq!(ids.allocate(), PlayerId::new(7));
        assert_eq!(ids.allocate(), PlayerId::new(8));

        let mut last = PlayerIds::starting_at(PlayerId::new(u32::MAX));
        assert_eq!(last.allocate(), PlayerId::new(u32::MAX));
        assert_eq!(last.allocate(), None, "every id given");
        assert_eq!(last.allocate(), None);

        assert_eq!(PlayerIds::starting_at(None).allocate(), None);
        assert_eq!(PlayerIds::default().allocate(), Some(PlayerId::FIRST));
    }
}
