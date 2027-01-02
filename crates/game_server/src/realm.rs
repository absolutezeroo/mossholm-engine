//! The realms of the server (ADR 0109): each is an entity that carries its own state as components. The main
//! one ([`MainRealm`]) is always open, the others while they are of use (`realms`), and what reads the state of one asks for it here.
//!
//! [`Realms`] gives the state of any open realm: by its number, which a player says ([`InRealm`]), or of each in turn.
//!
//! [`Main`] and [`MainMut`] are to a realm's component what `Res` and `ResMut` are to a resource. A system that
//! asks for a state nobody put in does not start, and the failure is told, as for a missing resource; where the
//! state may be missing (an app of a test that does not need it), it asks for an `Option` of them. Never Bevy's
//! `Single` by itself: it skips the system without a word, so a forgotten state would pass for a system with
//! nothing to do.

use std::any::type_name;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};

use bevy::ecs::component::Mutable;
use bevy::ecs::resource::IsResource;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;

mod blocks;
mod follows;
mod open;
mod shown;
mod wanted;

#[cfg(test)]
mod tests;

pub use blocks::RealmBlocks;
pub(crate) use blocks::plugin;
pub(crate) use follows::{EachOwn, begins_as_main, differs, follow};
pub use open::{InRealm, RealmChunk, open_realm};
pub(crate) use open::{
    RealmCloses, RealmFile, Realms, Turns, begins_as, close_realm, entity_of, is_kept_open,
    keeps_open,
};
pub(crate) use shown::{LandLeft, LandMark, LandShown, Marked, forgets_with_land};
pub use wanted::RealmName;
pub(crate) use wanted::{Wanted, WantedRealms};

/// On the entity of the realm every world has. There is one, made by the first state put in it ([`MainState`]).
/// Seen by the crate for the signature of [`follow`] alone: a state of the main realm is asked for with [`Main`].
#[derive(Component, Debug)]
pub(crate) struct MainRealm;

/// The entity that has [`MainRealm`].
#[derive(Resource)]
struct MainRealmEntity(Entity);

/// There since `T` was put in the main realm. A missing resource is a failure, where an entity that is not found
/// is a system to skip: [`Main`] asks for this first.
#[derive(Resource)]
pub(crate) struct InMain<T: Component>(PhantomData<fn() -> T>);

/// A state of the main realm, as `Res` is for a resource.
#[derive(SystemParam)]
pub(crate) struct Main<'w, 's, T: Component> {
    #[system_param(
        validation_message = "No plugin put this state in the main realm: `init_main`, `insert_main`"
    )]
    _there: Res<'w, InMain<T>>,
    state: Single<'w, 's, Ref<'static, T>, With<MainRealm>>,
}

impl<T: Component> Deref for Main<'_, '_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.state
    }
}

/// A state of the main realm, to change, as `ResMut` is for a resource.
#[derive(SystemParam)]
pub(crate) struct MainMut<'w, 's, T: Component<Mutability = Mutable>> {
    #[system_param(
        validation_message = "No plugin put this state in the main realm: `init_main`, `insert_main`"
    )]
    _there: Res<'w, InMain<T>>,
    state: Single<'w, 's, &'static mut T, With<MainRealm>>,
}

impl<T: Component<Mutability = Mutable>> MainMut<'_, '_, T> {
    /// Whether it was put in or changed since the system last ran.
    pub(crate) fn is_changed(&self) -> bool {
        self.state.is_changed()
    }

    /// The state, to lend to who gives it back as it was: it is not marked as changed.
    pub(crate) fn bypass_change_detection(&mut self) -> &mut T {
        self.state.bypass_change_detection()
    }
}

impl<T: Component<Mutability = Mutable>> Deref for MainMut<'_, '_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.state
    }
}

impl<T: Component<Mutability = Mutable>> DerefMut for MainMut<'_, '_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.state
    }
}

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
        self.insert_resource(InMain::<T>(PhantomData));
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
