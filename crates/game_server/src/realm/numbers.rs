//! [`Numbers`]: what each realm has of its own and gives a number to, counted for the server. A number is then of one
//! thing wherever it is, so that whoever has the number alone finds it, and one of a realm that closed is not given again
//! to what comes in the next.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bevy::prelude::*;
use game_persistence::RealmId;

use super::{MainState as _, open};

/// How many numbers were given in this run. Counted by one system at a time: those that give them have every realm's state.
#[derive(Default, Debug)]
pub(crate) struct Numbers(Arc<AtomicU32>);

impl Numbers {
    /// The same count, for the state of another realm.
    pub(crate) fn shared(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    /// The next, from 1; `None` once every number was given.
    pub(crate) fn give(&self) -> Option<u32> {
        let next = self.0.load(Ordering::Relaxed).checked_add(1)?;
        self.0.store(next, Ordering::Relaxed);
        Some(next)
    }

    /// The next, from 0 and once around after the last.
    pub(crate) fn give_around(&self) -> u32 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }

    /// Whether [`Self::give`] has none left.
    pub(crate) fn are_spent(&self) -> bool {
        self.0.load(Ordering::Relaxed) == u32::MAX
    }
}

/// A count of its own from there on: a copy of a state is that of another server.
impl Clone for Numbers {
    fn clone(&self) -> Self {
        Self(Arc::new(AtomicU32::new(self.0.load(Ordering::Relaxed))))
    }
}

impl PartialEq for Numbers {
    fn eq(&self, other: &Self) -> bool {
        self.0.load(Ordering::Relaxed) == other.0.load(Ordering::Relaxed)
    }
}

/// The state `T` of a realm that opens is what `beside` makes of the main one's, whose numbers it goes on with.
pub(crate) fn begins_beside_main<T: Component>(
    world: &mut World,
    beside: impl Fn(RealmId, &T) -> T + Send + Sync + 'static,
) {
    open::begins_by::<T>(world, move |number, realm| {
        let main = realm.world().main_state::<T>();
        if let Some(state) = main.map(|main| beside(number, main)) {
            realm.insert(state);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::realm::open_realm;

    #[derive(Component, Default)]
    struct Counts(Numbers);

    #[test]
    fn two_realms_never_give_the_same_number() {
        let mut world = World::new();
        world.init_main::<Counts>();
        begins_beside_main::<Counts>(&mut world, |_, main| Counts(main.0.shared()));
        let give = |world: &World, realm| world.get::<Counts>(realm).unwrap().0.give();
        let second = open_realm(&mut world, RealmId::new(2).unwrap());
        assert_eq!(give(&world, second), Some(1));
        assert_eq!(world.main_state::<Counts>().unwrap().0.give(), Some(2));
        let third = open_realm(&mut world, RealmId::new(3).unwrap());
        assert_eq!(give(&world, third), Some(3));
        assert_eq!(give(&world, second), Some(4));
    }

    #[test]
    fn a_copy_counts_on_its_own() {
        let first = Numbers::default();
        let _ = first.give();
        let copy = first.clone();
        assert_eq!(copy, first);
        assert_eq!((copy.give(), first.give()), (Some(2), Some(2)));
    }

    #[test]
    fn the_last_number_is_given_once() {
        let numbers = Numbers(Arc::new(AtomicU32::new(u32::MAX - 1)));
        assert!(!numbers.are_spent());
        assert_eq!(numbers.give(), Some(u32::MAX));
        assert!(numbers.are_spent());
        assert_eq!(numbers.give(), None);
        assert_eq!(
            (numbers.give_around(), numbers.give_around()),
            (u32::MAX, 0)
        );
    }
}
