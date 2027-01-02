//! The way back of a player (ADR 0109): the places it left for another realm, the last one being where it goes back to.
//!
//! Entering a realm that is on the way already cuts it there, so that going round and round makes it no longer, and the main
//! realm, where every way begins, ends it. Past `MAX_WAY_PLACES`, the oldest place is forgotten.

use bevy::prelude::*;
use game_persistence::{MAX_WAY_PLACES, NamedRealm, RealmId, WayPlace, WaySave};

use super::SessionPlayer;
use crate::realm::RealmName;
use crate::world::ChunkSaves;

/// A place of a realm where a player was.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Place {
    pub at: WayPlace,
    /// By which its realm is asked for, should it not be open; `None` for the main one.
    pub name: Option<RealmName>,
}

/// On a player: the places it goes back to, from the oldest.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Way(Vec<Place>);

impl Way {
    /// That of the rows `places`, but those of realms that are no more: `realms` names the others.
    pub(crate) fn stored(places: Vec<WayPlace>, realms: &[NamedRealm]) -> Self {
        let named = |at| Place::stored(at, realms);
        Self(places.into_iter().filter_map(named).collect())
    }

    /// The player leaves `from` for the realm `to`.
    pub(crate) fn goes(&mut self, from: Place, to: RealmId) {
        if to.is_main() {
            self.0.clear();
            return;
        }
        if let Some(on_the_way) = self.0.iter().position(|place| place.at.realm == to) {
            self.0.truncate(on_the_way);
            return;
        }
        self.0.push(from);
        let over = self.0.len().saturating_sub(MAX_WAY_PLACES);
        self.0.drain(..over);
    }

    /// Where it goes back to.
    pub(crate) fn last(&self) -> Option<&Place> {
        self.0.last()
    }

    /// As [`Self::last`], which it does not go back to any more.
    pub(crate) fn take_last(&mut self) -> Option<Place> {
        self.0.pop()
    }

    /// Records it in the tick's batch. Refused only while halted: nothing more is saved then.
    pub(crate) fn save(
        &self,
        saves: &mut ChunkSaves,
        SessionPlayer { player, session }: SessionPlayer,
    ) {
        let _ = saves.record_way(WaySave {
            player,
            session,
            places: self.0.iter().map(|place| place.at).collect(),
        });
    }
}

impl Place {
    /// `at`, if it is of the main realm or of one that `realms` names.
    pub(crate) fn stored(at: WayPlace, realms: &[NamedRealm]) -> Option<Self> {
        let name = if at.realm.is_main() {
            None
        } else {
            let named = realms.iter().find(|named| named.id == at.realm)?;
            Some(RealmName {
                name: named.name.clone(),
                key: named.key.clone(),
            })
        };
        Some(Self { at, name })
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::SubBlockPos;

    use super::*;

    fn place(realm: u32, x: i32) -> Place {
        let id = RealmId::new(realm).unwrap();
        let at = WayPlace {
            realm: id,
            pos: SubBlockPos::new(x, 0, 0),
            yaw: 0,
        };
        let name = (!id.is_main()).then(|| RealmName::only(format!("m:r{realm}")));
        Place { at, name }
    }

    fn realms(way: &Way) -> Vec<u32> {
        way.0.iter().map(|place| place.at.realm.get()).collect()
    }

    fn number(realm: u32) -> RealmId {
        RealmId::new(realm).unwrap()
    }

    #[test]
    fn going_round_makes_it_no_longer() {
        let mut way = Way::default();
        way.goes(place(0, 1), number(1));
        way.goes(place(1, 2), number(2));
        way.goes(place(2, 3), number(3));
        assert_eq!(realms(&way), [0, 1, 2]);
        // Back to one of them: what was left since is forgotten, and that one is where it stands.
        way.goes(place(3, 4), number(1));
        assert_eq!(realms(&way), [0]);
        way.goes(place(1, 5), number(2));
        assert_eq!(realms(&way), [0, 1]);
        assert_eq!(way.last().map(|place| place.at.pos.x), Some(5));
        way.goes(place(2, 6), RealmId::MAIN);
        assert!(realms(&way).is_empty());
    }

    #[test]
    fn past_the_most_the_oldest_is_forgotten() {
        let mut way = Way::default();
        for from in 0..12 {
            way.goes(place(from, 0), number(from + 1));
        }
        assert_eq!(realms(&way), [4, 5, 6, 7, 8, 9, 10, 11]);
    }

    /// A realm that is no more is no place to go back to, and the others stay.
    #[test]
    fn what_is_stored_is_found_again_but_for_the_realms_gone() {
        let places = [0, 1, 2].map(|realm| place(realm, 0).at);
        let named = NamedRealm {
            id: number(2),
            name: "m:r2".to_owned(),
            key: "k".to_owned(),
        };
        let way = Way::stored(places.to_vec(), &[named]);
        assert_eq!(realms(&way), [0, 2]);
        let key = way.last().and_then(|place| place.name.as_ref());
        assert_eq!(key.map(|name| name.key.as_str()), Some("k"));
    }
}
