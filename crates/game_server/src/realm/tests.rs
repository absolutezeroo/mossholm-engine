//! The main realm's state as systems and apps reach it: changed as a resource is, and never missing unseen.

use bevy::prelude::*;

use super::{Main, MainMut, MainRealm, MainState as _};

#[derive(Component, Default, PartialEq, Debug)]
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
