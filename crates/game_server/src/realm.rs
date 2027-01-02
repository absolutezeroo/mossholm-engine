//! The realms of the server (ADR 0109): each is an entity that carries its own state as components. The main
//! one ([`MainRealm`]) is always open, the others while they are of use (`realms`), and what reads the state of one asks for it here.
//!
//! [`Realms`] gives the state of any open realm: by its number, which a player says ([`InRealm`]), or of each in turn.
//!
//! Nothing of the game asks for the main one alone by its marker: a state somebody forgot to put in a realm leaves that realm out
//! of whatever asks for it, which a test of the whole server looks for (`lacks_of_main`).

use std::any::type_name;

use bevy::ecs::component::Mutable;
use bevy::ecs::resource::IsResource;
use bevy::prelude::*;
use game_persistence::RealmId;

mod blocks;
mod follows;
mod numbers;
mod open;
mod shown;
mod wanted;

#[cfg(test)]
mod tests;

pub use blocks::RealmBlocks;
pub(crate) use blocks::plugin;
#[cfg(test)]
pub(crate) use follows::AsInMain;
pub(crate) use follows::{EachOwn, begins_as_main, differs, follow, follows};
pub(crate) use numbers::{Numbers, begins_beside_main};
pub use open::{InRealm, RealmChunk, open_realm};
pub(crate) use open::{
    RealmCloses, RealmFile, RealmKey, Realms, Turns, begins_as, begins_from, close_realm,
    entity_of, is_kept_open, keeps_open,
};
pub(crate) use shown::{LandLeft, LandMark, LandShown, Marked, forgets_with_land};
pub use wanted::RealmName;
pub(crate) use wanted::{Wanted, WantedRealms};

/// On the entity of the realm every world has. There is one, made by the first state put in it ([`MainState`]).
/// Seen by the crate for the signature of [`follow`] alone: a state is asked for with [`Realms`], by the number of its realm.
#[derive(Component, Debug)]
pub(crate) struct MainRealm;

/// The entity that has [`MainRealm`].
#[derive(Resource)]
struct MainRealmEntity(Entity);

/// A state of the main realm, for the system of a test.
#[cfg(test)]
pub(crate) type Main<'w, 's, T> = Single<'w, 's, &'static T, With<MainRealm>>;
/// As [`Main`], to change.
#[cfg(test)]
pub(crate) type MainMut<'w, 's, T> = Single<'w, 's, &'static mut T, With<MainRealm>>;

/// The state of the main realm outside a system: what an app is built with, and what a test looks at. What
/// `insert_resource`, `init_resource`, `get_resource` and `get_resource_mut` are to a resource.
pub trait MainState {
    /// Puts `state` in the main realm, in place of the one it had.
    fn insert_main<T: Component>(&mut self, state: T) -> &mut Self;

    /// Puts the default state in the main realm, unless it has one; and in each realm that opens ([`open_realm`]).
    fn init_main<T: Component + Default>(&mut self) -> &mut Self;

    /// Takes the state out of the main realm, a new one if it has none, for whoever changes it with much else of the
    /// world and puts it back with [`Self::insert_main`].
    fn take_main<T: Component<Mutability = Mutable> + Default>(&mut self) -> T;

    /// The state of the main realm, if it was put in.
    fn main_state<T: Component>(&self) -> Option<&T>;

    /// As [`Self::main_state`], to change.
    fn main_state_mut<T: Component<Mutability = Mutable>>(&mut self) -> Option<Mut<'_, T>>;
}

impl MainState for World {
    fn insert_main<T: Component>(&mut self, state: T) -> &mut Self {
        let realm = main_realm(self);
        let mut realm = self.entity_mut(realm);
        realm.insert(state);
        // It would compile: a resource of Bevy is a component too. It brings `IsResource` with it, or is taken away
        // at once when the world has one already.
        debug_assert!(
            realm.contains::<T>() && !realm.contains::<IsResource>(),
            "`{}` is a resource, which is no state of a realm",
            type_name::<T>()
        );
        self
    }

    fn init_main<T: Component + Default>(&mut self) -> &mut Self {
        open::begins_with_default::<T>(self);
        if self.main_state::<T>().is_none() {
            self.insert_main(T::default());
        }
        self
    }

    fn take_main<T: Component<Mutability = Mutable> + Default>(&mut self) -> T {
        (self.main_state_mut::<T>())
            .map(|mut state| std::mem::take(&mut *state))
            .unwrap_or_default()
    }

    fn main_state<T: Component>(&self) -> Option<&T> {
        self.get::<T>(self.get_resource::<MainRealmEntity>()?.0)
    }

    fn main_state_mut<T: Component<Mutability = Mutable>>(&mut self) -> Option<Mut<'_, T>> {
        let realm = self.get_resource::<MainRealmEntity>()?.0;
        self.get_mut::<T>(realm)
    }
}

impl MainState for App {
    fn insert_main<T: Component>(&mut self, state: T) -> &mut Self {
        self.world_mut().insert_main(state);
        self
    }

    fn init_main<T: Component + Default>(&mut self) -> &mut Self {
        self.world_mut().init_main::<T>();
        self
    }

    fn take_main<T: Component<Mutability = Mutable> + Default>(&mut self) -> T {
        self.world_mut().take_main()
    }

    fn main_state<T: Component>(&self) -> Option<&T> {
        self.world().main_state()
    }

    fn main_state_mut<T: Component<Mutability = Mutable>>(&mut self) -> Option<Mut<'_, T>> {
        self.world_mut().main_state_mut()
    }
}

/// The states that the main realm has and `realm` lacks, each with its name: `Realms` would leave that one out of
/// whatever asks for them.
#[cfg(test)]
pub(crate) fn lacks_of_main(world: &World, realm: Entity) -> Vec<(std::any::TypeId, String)> {
    let has = world.entity(realm);
    let main = world.entity(world.resource::<MainRealmEntity>().0);
    (main.archetype().components().iter())
        .filter(|&&state| !has.contains_id(state))
        .filter_map(|&state| world.components().get_info(state))
        .filter_map(|state| Some((state.type_id()?, state.name().to_string())))
        .filter(|(state, _)| *state != std::any::TypeId::of::<MainRealm>())
        .collect()
}

/// The main realm of `world`, made at the first call.
fn main_realm(world: &mut World) -> Entity {
    if let Some(realm) = world.get_resource::<MainRealmEntity>() {
        return realm.0;
    }
    let realm = open_realm(world, RealmId::MAIN);
    world.entity_mut(realm).insert(MainRealm);
    world.insert_resource(MainRealmEntity(realm));
    realm
}
