//! The realms of the server (ADR 0109): each is an entity that carries its own state as components. There is one
//! so far, the main one ([`MainRealm`]), and what reads its state asks for it here.
//!
//! [`Main`] and [`MainMut`] are to a realm's component what `Res` and `ResMut` are to a resource: the system
//! asks for a state that is always there, and its absence stops the program. Bevy's `Single` skips the system
//! instead, without a word, so a state that nobody put in would pass for a system with nothing to do. Where
//! the state may be missing (an app of a test that does not need it), the system asks for [`MaybeMain`] or
//! [`MaybeMainMut`], and says what it does without.

use std::any::type_name;
use std::ops::{Deref, DerefMut};

use bevy::ecs::component::Mutable;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

mod blocks;

#[cfg(test)]
mod tests;

pub use blocks::RealmBlocks;
pub(crate) use blocks::plugin;

/// On the entity of the realm every world has. There is one, made by the first state put in it ([`MainState`]).
#[derive(Component, Debug)]
pub struct MainRealm;

/// The entity that has [`MainRealm`].
#[derive(Resource)]
struct MainRealmEntity(Entity);

/// A state of the main realm that is always there, as `Res` is for a resource.
#[derive(SystemParam)]
pub(crate) struct Main<'w, 's, T: Component> {
    state: Option<IfMain<'w, 's, T>>,
}

impl<T: Component> Deref for Main<'_, '_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.state {
            Some(state) => state,
            None => missing::<T>(),
        }
    }
}

/// A state of the main realm that is always there, to change, as `ResMut` is for a resource.
#[derive(SystemParam)]
pub(crate) struct MainMut<'w, 's, T: Component<Mutability = Mutable>> {
    state: Option<IfMainMut<'w, 's, T>>,
}

impl<T: Component<Mutability = Mutable>> MainMut<'_, '_, T> {
    /// The state, to lend to who gives it back as it was: it is not marked as changed.
    pub(crate) fn bypass_change_detection(&mut self) -> &mut T {
        match &mut self.state {
            Some(state) => state.bypass_change_detection(),
            None => missing::<T>(),
        }
    }
}

impl<T: Component<Mutability = Mutable>> Deref for MainMut<'_, '_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.state {
            Some(state) => state,
            None => missing::<T>(),
        }
    }
}

impl<T: Component<Mutability = Mutable>> DerefMut for MainMut<'_, '_, T> {
    fn deref_mut(&mut self) -> &mut T {
        match &mut self.state {
            Some(state) => state,
            None => missing::<T>(),
        }
    }
}

/// A state of the main realm that may be missing, as `Option<Res>` is for a resource.
pub(crate) type MaybeMain<'w, 's, T> = Option<IfMain<'w, 's, T>>;

/// A state of the main realm that may be missing, to change, as `Option<ResMut>` is for a resource.
pub(crate) type MaybeMainMut<'w, 's, T> = Option<IfMainMut<'w, 's, T>>;

/// What [`MaybeMain`] holds. Never a parameter by itself: its system would be skipped without the state.
#[derive(SystemParam)]
pub(crate) struct IfMain<'w, 's, T: Component> {
    state: Single<'w, 's, &'static T, With<MainRealm>>,
}

impl<T: Component> Deref for IfMain<'_, '_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.state
    }
}

/// What [`MaybeMainMut`] holds. Never a parameter by itself, as [`IfMain`].
#[derive(SystemParam)]
pub(crate) struct IfMainMut<'w, 's, T: Component<Mutability = Mutable>> {
    state: Single<'w, 's, &'static mut T, With<MainRealm>>,
}

impl<T: Component<Mutability = Mutable>> IfMainMut<'_, '_, T> {
    /// As [`MainMut::bypass_change_detection`].
    pub(crate) fn bypass_change_detection(&mut self) -> &mut T {
        self.state.bypass_change_detection()
    }
}

impl<T: Component<Mutability = Mutable>> Deref for IfMainMut<'_, '_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.state
    }
}

impl<T: Component<Mutability = Mutable>> DerefMut for IfMainMut<'_, '_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.state
    }
}

/// The state of the main realm outside a system: what an app is built with, and what a test looks at. What
/// `insert_resource`, `init_resource`, `resource` and `resource_mut` are to a resource.
pub trait MainState {
    /// Puts `state` in the main realm, in place of the one it had.
    fn insert_main<T: Component>(&mut self, state: T) -> &mut Self;

    /// Puts the default state in the main realm, unless it has one.
    fn init_main<T: Component + Default>(&mut self) -> &mut Self;

    /// The state of the main realm, which is there: as `World::resource`, it stops the program otherwise.
    fn main_state<T: Component>(&self) -> &T;

    /// As [`Self::main_state`], to change.
    fn main_state_mut<T: Component<Mutability = Mutable>>(&mut self) -> Mut<'_, T>;
}

impl MainState for World {
    fn insert_main<T: Component>(&mut self, state: T) -> &mut Self {
        let realm = main_realm(self);
        self.entity_mut(realm).insert(state);
        self
    }

    fn init_main<T: Component + Default>(&mut self) -> &mut Self {
        let realm = main_realm(self);
        self.entity_mut(realm).insert_if_new(T::default());
        self
    }

    fn main_state<T: Component>(&self) -> &T {
        let realm = self.get_resource::<MainRealmEntity>();
        match realm.and_then(|realm| self.get::<T>(realm.0)) {
            Some(state) => state,
            None => missing::<T>(),
        }
    }

    fn main_state_mut<T: Component<Mutability = Mutable>>(&mut self) -> Mut<'_, T> {
        let realm = main_realm(self);
        match self.get_mut::<T>(realm) {
            Some(state) => state,
            None => missing::<T>(),
        }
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

    fn main_state<T: Component>(&self) -> &T {
        self.world().main_state()
    }

    fn main_state_mut<T: Component<Mutability = Mutable>>(&mut self) -> Mut<'_, T> {
        self.world_mut().main_state_mut()
    }
}

/// The main realm of `world`, made at the first call.
fn main_realm(world: &mut World) -> Entity {
    if let Some(realm) = world.get_resource::<MainRealmEntity>() {
        return realm.0;
    }
    let realm = world.spawn(MainRealm).id();
    world.insert_resource(MainRealmEntity(realm));
    realm
}

/// What a missing `Res` does. Nothing a peer sends leads here: a state is missing because no plugin put it in.
#[expect(
    clippy::panic,
    reason = "as Bevy's `Res`: a server that goes on without the state of its realm would only look well"
)]
#[cold]
fn missing<T>() -> ! {
    panic!(
        "the main realm has no `{}`: a plugin puts it in with `init_main` or `insert_main`",
        type_name::<T>()
    )
}
