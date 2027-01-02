//! What a passage waits for, and what becomes of one that another follows.

use bevy::ecs::system::RunSystemOnce as _;

use super::*;
use crate::realms::RealmGuards;
use crate::realms::tests::{FLAT, realms_of};
use crate::test_support::shipped_content;

#[derive(Resource, Default)]
struct Told(Vec<(String, &'static str)>);

fn arena() -> RealmName {
    RealmName::only("mymod:arena")
}

fn place(x: i32) -> Destination {
    Destination::Place {
        realm: RealmId::new(3).unwrap(),
        name: Some(arena()),
        feet: SubBlockPos::new(x, 0, 0),
    }
}

/// Asked for the same realm again and again, a passage still ends in time; asked for another, the first is told of.
#[test]
fn who_is_sent_on_the_way_waits_no_longer_and_goes_to_the_last() {
    let mut app = App::new();
    app.init_resource::<Told>().add_observer(
        |refused: On<'_, '_, RealmRefusedTo>, mut told: ResMut<'_, Told>| {
            told.0.push((refused.to.clone(), refused.why.word()));
        },
    );
    let player = app.world_mut().spawn_empty().id();
    let mut send = |to: Destination, now: u32| {
        let asks = move |going: Query<'_, '_, &Going>, mut commands: Commands<'_, '_>| {
            let going = (player, going.get(player).ok());
            goes(&mut commands, going, to.clone(), Tick(now));
        };
        app.world_mut().run_system_once(asks).unwrap();
        app.world_mut().flush();
        let going = app.world().get::<Going>(player).unwrap().clone();
        let told = std::mem::take(&mut app.world_mut().resource_mut::<Told>().0);
        (going.to, going.since.0, told)
    };
    let to = Destination::Realm {
        name: arena(),
        makes: MadeFor::Nobody,
    };
    assert_eq!(send(to.clone(), 5), (to.clone(), 5, vec![]));
    assert_eq!(send(to.clone(), 40), (to, 5, vec![]));
    assert_eq!(send(place(1), 50), (place(1), 5, vec![]));
    assert_eq!(send(place(2), 60), (place(2), 5, vec![]));
    let first = vec![("mymod:arena".to_owned(), "replaced")];
    assert_eq!(send(Destination::Main, 70), (Destination::Main, 70, first));
    let second = vec![("main".to_owned(), "replaced")];
    assert_eq!(send(Destination::Back, 80), (Destination::Back, 80, second));
}

/// A realm whose guards do not run is there still: who goes back to it is refused, and has not lost the way.
#[test]
fn the_way_back_stays_while_the_guards_are_stopped() {
    let (registry, _) = shipped_content();
    let guards = RealmGuards(vec!["claims".to_owned()]);
    let mut realms = realms_of(&[("arena.ron", FLAT)], registry).guarded_by(&guards);
    let mut way = Way::default();
    let from = Place {
        at: WayPlace {
            realm: RealmId::new(3).unwrap(),
            pos: SubBlockPos::new(1, 2, 3),
            yaw: 0,
        },
        name: Some(arena()),
    };
    way.goes(from.clone(), RealmId::new(4).unwrap());
    let mut ways = Ways {
        realms: Some(&mut realms),
        limits: &RealmLimits::default(),
        now: Tick(1),
        player: PlayerId::new(1).unwrap(),
        leaves: false,
    };
    let goes = ways.step(&Destination::Back, &mut way, false);
    assert!(matches!(goes, Goes::Not(Stays::Closed, _)));
    assert_eq!(way.last(), Some(&from));
}
