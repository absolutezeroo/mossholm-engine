//! The realms that are open, each an entity found by its number, and [`Realms`], by which a system reads or changes
//! the state of any of them.
//!
//! What a plugin begins with its default ([`MainState::init_main`](super::MainState::init_main)) is begun so in every
//! realm that opens ([`open_realm`]). What a plugin has there that must not be lost keeps it open ([`keeps_open`]), and
//! what it has of a realm elsewhere goes as it closes ([`RealmCloses`]).

use std::any::{TypeId, type_name};
use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::ecs::query::{QueryData, ROQueryItem};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{ChunkKey, RealmId};
use game_voxel::ChunkPos;

/// On the entity of a realm: which one it is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
#[component(immutable)]
pub(super) struct Realm(RealmId);

/// On a player: the realm it is in, where its position is. The main one unless it is said.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[component(immutable)]
pub struct InRealm(pub RealmId);

/// The file of the packs that describes a realm, `pack:name`; none for the main one.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct RealmFile(pub Option<Arc<str>>);

/// On a realm made on demand: by which key it is asked for, among those of its file.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
#[component(immutable)]
pub(crate) struct RealmKey(pub Arc<str>);

/// A chunk of a realm: what names one wherever all realms are kept together. In the order of the realms, then in
/// that of the positions.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct RealmChunk {
    pub realm: RealmId,
    pub pos: ChunkPos,
}

impl RealmChunk {
    pub const fn new(realm: RealmId, pos: ChunkPos) -> Self {
        Self { realm, pos }
    }

    /// `pos` of the main realm.
    #[cfg(test)]
    pub(crate) const fn main(pos: ChunkPos) -> Self {
        Self::new(RealmId::MAIN, pos)
    }

    /// Its key in the database; `None` outside the world.
    pub(crate) const fn key(self) -> Option<ChunkKey> {
        ChunkKey::of(self.realm, self.pos)
    }
}

impl From<ChunkKey> for RealmChunk {
    fn from(key: ChunkKey) -> Self {
        Self {
            realm: key.realm(),
            pos: key.pos(),
        }
    }
}

/// The entity of each open realm. They are gone through by number, never in the order of their entities: that of
/// the rows of a tick and of the ids of its items follows, and must not change from one run to the next.
#[derive(Resource, Default, Debug)]
pub(super) struct OpenRealms {
    entities: BTreeMap<RealmId, Entity>,
    /// Its keys, for a loop that changes what it goes through.
    numbers: Arc<[RealmId]>,
}

impl OpenRealms {
    fn open(&mut self, number: RealmId, entity: Entity) {
        self.entities.insert(number, entity);
        self.numbers = self.entities.keys().copied().collect();
    }

    fn close(&mut self, number: RealmId) -> Option<Entity> {
        let entity = self.entities.remove(&number)?;
        self.numbers = self.entities.keys().copied().collect();
        Some(entity)
    }
}

/// Puts a state in the realm of that number, which opens.
type Begin = Arc<dyn Fn(RealmId, &mut EntityWorldMut<'_>) + Send + Sync>;

/// Whether a realm has something that must not go with it.
type Keeps = Arc<dyn Fn(EntityRef<'_>) -> bool + Send + Sync>;

/// What keeps a realm open, by the state that says so.
#[derive(Resource, Default)]
struct Keepers(Vec<(TypeId, Keeps)>);

/// A realm closes: all it did is saved, nobody is in it and its entity is still there. For who keeps something of it
/// elsewhere.
#[derive(Event, Clone, Copy, Debug)]
pub(crate) struct RealmCloses {
    pub number: RealmId,
    pub entity: Entity,
}

/// How the state of a realm begins: each of the states the plugins gave a default to, or said how to begin.
#[derive(Resource, Default)]
struct Beginnings(Vec<(TypeId, Begin)>);

/// The state `D` of each open realm, `D` being what a [`Query`] fetches: a tuple of components, or a struct that
/// derives `QueryData`.
#[derive(SystemParam)]
pub(crate) struct Realms<'w, 's, D: QueryData + 'static> {
    /// `None` in an app where nothing was put in any: there is none.
    open: Option<Res<'w, OpenRealms>>,
    states: Query<'w, 's, D, With<Realm>>,
}

impl<'s, D: QueryData> Realms<'_, 's, D> {
    /// The open realms, in the order they are gone through. It borrows nothing: each is then changed in turn
    /// ([`Self::get_mut`]).
    pub(crate) fn numbers(&self) -> Arc<[RealmId]> {
        (self.open.as_ref()).map_or_else(Arc::default, |open| Arc::clone(&open.numbers))
    }

    fn entity(&self, realm: RealmId) -> Option<Entity> {
        self.open.as_ref()?.entities.get(&realm).copied()
    }

    /// The state of `realm`; `None` if it is not open.
    pub(crate) fn get(&self, realm: RealmId) -> Option<ROQueryItem<'_, 's, D>> {
        let state = self.states.get(self.entity(realm)?);
        debug_assert!(state.is_ok(), "{}", lacks::<D>(realm));
        state.ok()
    }

    /// Forgets what is `kept` of realms that are not open any more.
    pub(crate) fn forget_closed<T>(&self, kept: &mut BTreeMap<RealmId, T>) {
        kept.retain(|&realm, _| self.entity(realm).is_some());
    }

    /// How many there are of something in all of them, `of` saying how many are in one.
    pub(crate) fn sum(&self, of: impl Fn(ROQueryItem<'_, 's, D>) -> usize) -> usize {
        let of = |&realm: &RealmId| self.get(realm).map_or(0, &of);
        self.numbers().iter().map(of).sum()
    }

    /// As [`Self::get`], to change.
    pub(crate) fn get_mut(&mut self, realm: RealmId) -> Option<D::Item<'_, 's>> {
        let state = self.states.get_mut(self.entity(realm)?);
        debug_assert!(state.is_ok(), "{}", lacks::<D>(realm));
        state.ok()
    }
}

/// Where the loop of a system over the realms begins, one realm further each time: what a tick does of a bounded work
/// is handed from one to the next, and no realm waits for good behind the others.
#[derive(Default, Debug)]
pub(crate) struct Turns {
    first: Option<RealmId>,
}

impl Turns {
    /// The open realms, by number from the one after that which was first the last time, then from the lowest.
    pub(crate) fn of<D: QueryData>(&mut self, realms: &Realms<'_, '_, D>) -> Vec<RealmId> {
        let mut numbers = realms.numbers().to_vec();
        let next = (self.first).map_or(0, |last| numbers.partition_point(|&number| number <= last));
        // At the length of the list, which is that of a whole turn.
        numbers.rotate_left(next);
        self.first = numbers.first().copied();
        numbers
    }
}

/// A query leaves out a realm that lacks a state, without a word: it is a mistake of whoever opened it.
fn lacks<D>(realm: RealmId) -> String {
    format!("{realm:?} is open without all of `{}`", type_name::<D>())
}

/// The state `T` of a realm that opens begins with its default.
pub(super) fn begins_with_default<T: Component + Default>(world: &mut World) {
    let mut beginnings = world.get_resource_or_init::<Beginnings>();
    let of = TypeId::of::<T>();
    if beginnings.0.iter().all(|(other, _)| *other != of) {
        beginnings.0.push((
            of,
            Arc::new(|_, realm| {
                realm.insert(T::default());
            }),
        ));
    }
}

/// The state `T` of a realm that opens from now on is what `begin` makes for its number, in place of its default: what
/// follows the rules of the content, which are known once the packs are read, or shares something with the other realms. Those open already keep theirs.
pub(crate) fn begins_as<T: Component>(
    world: &mut World,
    begin: impl Fn(RealmId) -> T + Send + Sync + 'static,
) {
    begins_by::<T>(world, move |number, realm| {
        realm.insert(begin(number));
    });
}

/// As [`begins_as`], of what the server keeps of each realm in `R`.
pub(crate) fn begins_from<T: Component, R: Resource>(
    world: &mut World,
    begin: impl Fn(&R, RealmId) -> T + Send + Sync + 'static,
) {
    begins_by::<T>(world, move |number, realm| {
        if let Some(state) = realm
            .world()
            .get_resource::<R>()
            .map(|all| begin(all, number))
        {
            realm.insert(state);
        }
    });
}

/// As [`begins_as`], `begin` putting the state `T` in the realm itself.
pub(super) fn begins_by<T: Component>(
    world: &mut World,
    begin: impl Fn(RealmId, &mut EntityWorldMut<'_>) + Send + Sync + 'static,
) {
    let mut beginnings = world.get_resource_or_init::<Beginnings>();
    let of = TypeId::of::<T>();
    beginnings.0.retain(|(other, _)| *other != of);
    beginnings.0.push((of, Arc::new(begin)));
}

/// The entity of the realm `number`, opened with what its plugins begin with unless it is open already.
pub fn open_realm(world: &mut World, number: RealmId) -> Entity {
    let open = world.get_resource_or_init::<OpenRealms>();
    if let Some(&entity) = open.entities.get(&number) {
        return entity;
    }
    let mut realm = world.spawn(Realm(number));
    let entity = realm.id();
    let beginnings = realm.world_scope(|world| {
        world
            .get_resource::<Beginnings>()
            .map(|beginnings| beginnings.0.clone())
    });
    for (_, begin) in beginnings.into_iter().flatten() {
        begin(number, &mut realm);
    }
    world.resource_mut::<OpenRealms>().open(number, entity);
    entity
}

/// A realm stays open while its state `T` says so (`keeps`): it has what is saved nowhere yet, or goes on by itself.
pub(crate) fn keeps_open<T: Component>(
    world: &mut World,
    keeps: impl Fn(&T) -> bool + Send + Sync + 'static,
) {
    let mut keepers = world.get_resource_or_init::<Keepers>();
    let of = TypeId::of::<T>();
    keepers.0.retain(|(other, _)| *other != of);
    keepers.0.push((
        of,
        Arc::new(move |realm| realm.get::<T>().is_some_and(&keeps)),
    ));
}

/// The entity of the realm `number`; `None` if it is not open.
pub(crate) fn entity_of(world: &World, number: RealmId) -> Option<Entity> {
    (world.get_resource::<OpenRealms>()?.entities)
        .get(&number)
        .copied()
}

/// Whether something keeps the realm `number` open; not for one that is not.
pub(crate) fn is_kept_open(world: &World, number: RealmId) -> bool {
    let realm = entity_of(world, number).and_then(|entity| world.get_entity(entity).ok());
    let keepers = world.get_resource::<Keepers>();
    (realm.zip(keepers))
        .is_some_and(|(realm, keepers)| keepers.0.iter().any(|(_, keeps)| keeps(realm)))
}

/// Closes the realm `number`, whose state goes with its entity: whoever asks made sure that nobody is in it and that all
/// of it is saved. `false` for one that is not open, and for the main one, which never closes.
pub(crate) fn close_realm(world: &mut World, number: RealmId) -> bool {
    let Some(entity) = entity_of(world, number).filter(|_| !number.is_main()) else {
        return false;
    };
    world.trigger(RealmCloses { number, entity });
    world.resource_mut::<OpenRealms>().close(number);
    world.despawn(entity)
}
