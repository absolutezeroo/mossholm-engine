//! The main realm's state as systems and apps reach it: changed as a resource is, and never missing unseen.

use bevy::prelude::*;
use game_persistence::RealmId;

use super::{
    InRealm, Main, MainMut, MainRealm, MainState as _, RealmBlocks, Realms, Turns, begins_as,
    begins_as_main, differs, follow, open_realm, plugin,
};

#[derive(Component, Clone, Default, PartialEq, Debug)]
struct Count(u32);

#[derive(Resource, Default)]
struct Seen(Vec<Option<u32>>);

fn add(mut count: MainMut<'_, '_, Count>) {
    count.0 += 1;
}

fn read(count: Main<'_, '_, Count>, mut seen: ResMut<'_, Seen>) {
    seen.0.push(Some(count.0));
}

#[test]
fn a_system_reads_and_changes_the_state_of_the_main_realm() {
    let mut app = App::new();
    app.init_resource::<Seen>()
        .insert_main(Count(5))
        .add_systems(Update, (add, read).chain());
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Seen>().0, [Some(6), Some(7)]);
    app.main_state_mut::<Count>().unwrap().0 = 1;
    assert_eq!(app.main_state::<Count>(), Some(&Count(1)));
}

/// Whatever puts its state in, and however often, there is one main realm; and a default never takes the place of
/// what is there.
#[test]
fn every_state_is_put_in_the_same_realm() {
    #[derive(Component, Default)]
    struct Other;
    let mut app = App::new();
    app.insert_main(Count(5))
        .init_main::<Count>()
        .init_main::<Other>();
    assert_eq!(app.main_state::<Count>(), Some(&Count(5)));
    app.insert_main(Count(6));
    assert_eq!(app.main_state::<Count>(), Some(&Count(6)));
    let world = app.world_mut();
    let mut realms = world.query_filtered::<(&Count, &Other), With<MainRealm>>();
    assert!(realms.single(world).is_ok());
}

/// It would be found by nobody: those who ask for the resource do not look there.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "is a resource, which is no state of a realm")]
fn a_resource_is_no_state_of_a_realm() {
    App::new().insert_main(Seen::default());
}

/// As [`a_resource_is_no_state_of_a_realm`]: Bevy takes the second away, and only logs it.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "is a resource, which is no state of a realm")]
fn nor_is_one_the_world_has_already() {
    let mut app = App::new();
    app.init_resource::<Seen>().insert_main(Seen::default());
}

/// What Bevy's `Single` would hide: the system would be skipped.
#[test]
#[should_panic(expected = "No plugin put this state in the main realm")]
fn a_system_whose_state_is_missing_fails_before_it_starts() {
    let mut app = App::new();
    // It reads nothing of it: it fails all the same.
    app.add_systems(Update, |_: Main<'_, '_, Count>| {});
    app.update();
}

/// The same state in a realm that is not the main one is not taken for it.
#[test]
fn a_state_that_may_be_missing_is_told_so() {
    let mut app = App::new();
    app.init_resource::<Seen>().add_systems(
        Update,
        |count: Option<Main<'_, '_, Count>>, mut seen: ResMut<'_, Seen>| {
            seen.0.push(count.map(|count| count.0));
        },
    );
    app.world_mut().spawn(Count(9));
    app.update();
    app.insert_main(Count(2));
    app.update();
    assert_eq!(app.world().resource::<Seen>().0, [None, Some(2)]);
}

/// Lent and given back: whoever watches for changes is told of none, as with a resource.
#[test]
fn a_state_lent_is_not_marked_as_changed() {
    let mut app = App::new();
    app.insert_main(Count(1)).init_resource::<Seen>();
    app.add_systems(
        Update,
        (
            |mut count: MainMut<'_, '_, Count>| {
                count.bypass_change_detection().0 += 1;
            },
            |changed: Query<'_, '_, &Count, Changed<Count>>, mut seen: ResMut<'_, Seen>| {
                seen.0.push(changed.iter().next().map(|count| count.0));
            },
        )
            .chain(),
    );
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Seen>().0, [Some(2), None]);
}

const MAIN: RealmId = RealmId::MAIN;

fn realm(number: u32) -> RealmId {
    RealmId::new(number).unwrap()
}

/// Each has its own, whatever the order they open in, and they are gone through by number.
#[test]
fn a_system_goes_through_the_realms_by_number() {
    #[derive(Resource, Default)]
    struct Found(Vec<(RealmId, u32)>);
    let mut app = App::new();
    app.init_main::<Count>().init_resource::<Found>();
    for number in [7, 2] {
        open_realm(app.world_mut(), realm(number));
    }
    app.add_systems(
        Update,
        |mut realms: Realms<'_, '_, &'static mut Count>, mut found: ResMut<'_, Found>| {
            for &number in realms.numbers().iter() {
                let mut count = realms.get_mut(number).unwrap();
                count.0 += number.get() + 1;
                found.0.push((number, count.0));
            }
            assert!(realms.get(realm(3)).is_none(), "it is not open");
        },
    );
    app.update();
    let found = &app.world().resource::<Found>().0;
    assert_eq!(*found, [(MAIN, 1), (realm(2), 3), (realm(7), 8)]);
    assert_eq!(app.main_state::<Count>(), Some(&Count(1)));
}

/// Each has its turn to be the first, and one that opens takes its place among them.
#[test]
fn a_bounded_work_begins_with_another_realm_each_time() {
    #[derive(Resource, Default)]
    struct Orders(Vec<Vec<u32>>);
    let mut app = App::new();
    app.init_main::<Count>().init_resource::<Orders>();
    open_realm(app.world_mut(), realm(4));
    app.add_systems(
        Update,
        |realms: Realms<'_, '_, &'static Count>,
         mut turns: Local<'_, Turns>,
         mut orders: ResMut<'_, Orders>| {
            let order = turns.of(&realms).into_iter().map(RealmId::get);
            orders.0.push(order.collect());
        },
    );
    app.update();
    app.update();
    open_realm(app.world_mut(), realm(2));
    app.update();
    app.update();
    app.update();
    let orders = &app.world().resource::<Orders>().0;
    assert_eq!(
        *orders,
        [
            vec![0, 4],
            vec![4, 0],
            vec![0, 2, 4],
            vec![2, 4, 0],
            vec![4, 0, 2]
        ]
    );
}

/// What the main realm was given since is its own; the default is what the others begin with, and once.
#[test]
fn a_realm_opens_with_what_the_plugins_begin_with() {
    let mut app = App::new();
    app.init_main::<Count>().insert_main(Count(5));
    let world = app.world_mut();
    let opened = open_realm(world, realm(1));
    assert_eq!(world.get::<Count>(opened), Some(&Count(0)));
    world.entity_mut(opened).insert(Count(9));
    assert_eq!(open_realm(world, realm(1)), opened, "it is open already");
    assert_eq!(world.get::<Count>(opened), Some(&Count(9)));
    assert_eq!(app.main_state::<Count>(), Some(&Count(5)));
}

/// What follows the rules of the content does in every realm that opens once they are known.
#[test]
fn a_state_may_begin_otherwise_than_with_its_default() {
    let mut app = App::new();
    app.init_main::<Count>();
    let world = app.world_mut();
    begins_as(world, |_| Count(4));
    begins_as(world, |_| Count(5));
    world.init_main::<Count>();
    let opened = open_realm(world, realm(1));
    assert_eq!(world.get::<Count>(opened), Some(&Count(5)));
    assert_eq!(app.main_state::<Count>(), Some(&Count(0)), "open already");
}

/// What a command changes in the main realm is so in the others, whenever they opened, but in one that says its own.
#[test]
fn a_realm_follows_the_main_one_until_it_says_otherwise() {
    let mut app = App::new();
    begins_as_main::<Count>(app.world_mut());
    app.insert_main(Count(1))
        .add_systems(Update, follow::<Count>);
    let alike = open_realm(app.world_mut(), realm(1));
    let own = open_realm(app.world_mut(), realm(2));
    differs(&mut app.world_mut().entity_mut(own), Count(50));
    let counts = |app: &App| [alike, own].map(|realm| app.world().get::<Count>(realm).unwrap().0);
    assert_eq!(counts(&app), [1, 50]);
    app.update();
    app.main_state_mut::<Count>().unwrap().0 = 2;
    app.update();
    assert_eq!(counts(&app), [2, 50]);
    let later = open_realm(app.world_mut(), realm(3));
    assert_eq!(app.world().get::<Count>(later), Some(&Count(2)));
    app.update();
    assert_eq!(counts(&app), [2, 50]);
}

/// A query would leave the realm out, and the system would do nothing for it.
#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "is open without all of")]
fn a_realm_that_lacks_a_state_is_told() {
    let mut app = App::new();
    app.insert_main(Count(1));
    open_realm(app.world_mut(), realm(1));
    app.add_systems(Update, |realms: Realms<'_, '_, &'static Count>| {
        let _ = realms.get(realm(1));
    });
    app.update();
}

/// At the same coordinates in two realms: each stands or falls by the blocks of its own. One whose realm is not open
/// stays where it is.
#[test]
fn players_move_through_the_blocks_of_their_own_realm() {
    use bevy::time::TimeUpdateStrategy;
    use game_sim::{
        Blocks, OneWorldPlugin, SimPlugin, SimPos, TICK_DURATION, VoxelWorld, player_bundle,
    };
    use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(SimPlugin.build().disable::<OneWorldPlugin>())
        .add_plugins(plugin)
        .insert_resource(TimeUpdateStrategy::ManualDuration(TICK_DURATION))
        .insert_resource(Blocks(game_content::test_support::shipped_registry()))
        .insert_main(RealmBlocks(crate::creatures::tests::field()));
    let world = app.world_mut();
    let opened = open_realm(world, realm(1));
    let mut nothing = VoxelWorld::default();
    for (x, z) in (-1..1).flat_map(|x| (-1..1).map(move |z| (x, z))) {
        for y in -1..=0 {
            nothing.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
        }
    }
    world.entity_mut(opened).insert(RealmBlocks(nothing));
    // Two blocks over the ground of the main realm.
    let feet = SubBlockPos::new(0, 2 * SUB_BLOCK_UNITS, 0);
    let players = [MAIN, realm(1), realm(2)]
        .map(|realm| world.spawn((player_bundle(feet), InRealm(realm))).id());
    for _ in 0..60 {
        app.update();
    }
    let [stands, falls, waits] =
        players.map(|player| app.world().get::<SimPos>(player).unwrap().0.y);
    assert_eq!(stands, 0);
    assert!(falls < 0, "{falls}");
    assert_eq!(waits, feet.y);
}
