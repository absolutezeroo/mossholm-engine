//! What a realm has as the main one has it: the hour, the weather, the rules its file does not say. What a command changes
//! in the main realm is then so in the others, but in those that say their own.

use std::marker::PhantomData;

use bevy::ecs::component::Mutable;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;

use super::{MainRealm, MainState as _, Realms, open};

/// On a realm whose `T` is the main one's.
#[derive(Component)]
pub(crate) struct AsInMain<T: Component>(PhantomData<fn() -> T>);

/// The main realm has a `T`, its default unless it has one already. A realm that opens has the same, and every change of it
/// since ([`follow`]), until it is given its own ([`differs`]).
pub(crate) fn begins_as_main<T: Component + Clone + Default>(world: &mut World) {
    world.init_main::<T>();
    open::begins_by::<T>(world, |_, realm| follows::<T>(realm));
}

/// `realm` has the `T` of the main one from now on, whatever it had.
pub(crate) fn follows<T: Component + Clone + Default>(realm: &mut EntityWorldMut<'_>) {
    let now = realm.world().main_state::<T>().cloned();
    realm.insert((now.unwrap_or_default(), AsInMain::<T>(PhantomData)));
}

/// `realm` has a `T` of its own from now on.
pub(crate) fn differs<T: Component>(realm: &mut EntityWorldMut<'_>, own: T) {
    realm.insert(own).remove::<AsInMain<T>>();
}

/// The state `T` of any open realm, for whoever changes that of one alone. What is changed in the main realm is so in those that
/// follow it; what is changed in another is that one's own ([`Self::is_its_own`]).
#[derive(SystemParam)]
pub(crate) struct EachOwn<'w, 's, T: Component<Mutability = Mutable>> {
    states: Realms<'w, 's, (Entity, &'static mut T)>,
    following: Query<'w, 's, (), With<AsInMain<T>>>,
    commands: Commands<'w, 's>,
}

impl<T: Component<Mutability = Mutable>> EachOwn<'_, '_, T> {
    pub(crate) fn get(&self, realm: RealmId) -> Option<&T> {
        self.states.get(realm).map(|(_, state)| state)
    }

    pub(crate) fn get_mut(&mut self, realm: RealmId) -> Option<Mut<'_, T>> {
        self.states.get_mut(realm).map(|(_, state)| state)
    }

    /// The state of `realm` was changed: it does not follow the main one's any more.
    pub(crate) fn is_its_own(&mut self, realm: RealmId) {
        if let Some((entity, _)) = self.states.get(realm)
            && self.following.contains(entity)
        {
            self.commands.entity(entity).remove::<AsInMain<T>>();
        }
    }
}

/// Gives the realms whose `T` is the main one's what it became.
pub(crate) fn follow<T: Component<Mutability = Mutable> + Clone + PartialEq>(
    main: Query<'_, '_, Ref<'static, T>, With<MainRealm>>,
    mut others: Query<'_, '_, &'static mut T, (With<AsInMain<T>>, Without<MainRealm>)>,
) {
    let Ok(main) = main.single() else {
        return;
    };
    if main.is_changed() {
        for mut state in &mut others {
            state.set_if_neq(T::clone(&main));
        }
    }
}
