//! What goes with the land shown, what stays, and which messages are still of the one left.

use bevy::state::app::StatesPlugin;
use game_content::skies::{PackSkies, SkyRules};

use super::*;
use crate::app_state::AppState;

#[derive(Resource, Default, PartialEq, Debug)]
struct OfTheLand(u32);

#[derive(Resource, Default, PartialEq, Debug)]
struct OfThePlayer(u32);

/// Something of the land, and a count that goes on.
#[derive(Resource, Default, PartialEq, Debug)]
struct Both {
    land: u32,
    count: u32,
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, StatesPlugin))
        .init_state::<AppState>()
        .insert_resource(OfTheLand(1))
        .insert_resource(OfThePlayer(1))
        .insert_resource(Both { land: 1, count: 7 });
    super::plugin(&mut app);
    reset_with_land::<OfTheLand>(&mut app);
    forget_with_land(&mut app, |both: &mut Both| both.land = 0);
    crate::session::reset_on_leave::<OfThePlayer>(&mut app);
    app
}

/// What the server says of the realm of `epoch`.
pub(crate) fn told(epoch: u32) -> EnterRealm {
    EnterRealm {
        epoch,
        realm: game_protocol::ContentName::new("test:deep"),
        sky: None,
        own_day: false,
        edge: None,
        arrival: ChunkPos::new(1, 2, 3),
    }
}

#[test]
fn what_is_of_the_land_goes_and_the_rest_stays() {
    let mut app = app();
    let drawn = app.world_mut().spawn(OfLand).id();
    let other = app.world_mut().spawn_empty().id();
    enter(app.world_mut(), told(1));
    let world = app.world();
    assert_eq!(*world.resource::<OfTheLand>(), OfTheLand(0));
    assert_eq!(*world.resource::<OfThePlayer>(), OfThePlayer(1));
    assert_eq!(*world.resource::<Both>(), Both { land: 0, count: 7 });
    assert!(world.get_entity(drawn).is_err());
    assert!(world.get_entity(other).is_ok());
    let shown = world.resource::<ShownRealm>();
    assert_eq!(shown.name(), Some("test:deep"));
    assert_eq!(shown.arrival(), Some(ChunkPos::new(1, 2, 3)));
}

/// What a session leaves is nothing, of the land or not.
#[test]
fn all_goes_with_the_session() {
    let mut app = app();
    let go = |app: &mut App, to| {
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(to);
        app.update();
    };
    go(&mut app, AppState::Session);
    enter(app.world_mut(), told(1));
    app.insert_resource(OfTheLand(2));
    go(&mut app, AppState::Title);
    let world = app.world();
    assert_eq!(*world.resource::<OfTheLand>(), OfTheLand(0));
    assert_eq!(*world.resource::<OfThePlayer>(), OfThePlayer(0));
    assert_eq!(*world.resource::<Both>(), Both::default());
    let shown = world.resource::<ShownRealm>();
    assert!(shown.name().is_none() && !shown.awaits(Marked::Far));
}

/// Two passages before the marks of the first come: only those of the second count.
#[test]
fn each_channel_waits_for_the_last_mark() {
    let mut app = app();
    assert!(!app.world().resource::<ShownRealm>().awaits(Marked::Far));
    enter(app.world_mut(), told(1));
    enter(app.world_mut(), told(2));
    let mut shown = app.world_mut().resource_mut::<ShownRealm>();
    shown.marked(Marked::Far, 1);
    assert!(shown.awaits(Marked::Far));
    shown.marked(Marked::Far, 2);
    assert!(!shown.awaits(Marked::Far));
    assert!(shown.awaits(Marked::Creatures), "each its own");
    shown.marked(Marked::Creatures, 2);
    assert!(!shown.awaits(Marked::Creatures));
}

/// The sky of the realm is the one read from then on, and the world's is found again, however many were shown since.
#[test]
fn the_sky_of_the_world_is_kept() {
    let mut app = app();
    let skies = ["t:home", "t:low", "t:red"].map(|name| (name.to_owned(), SkyRules::default()));
    let skies = PackSkies::new(skies.into(), Some(0)).expect("three skies");
    app.insert_resource(Skies(skies));
    let over = |app: &mut App, epoch, sky| {
        enter(app.world_mut(), EnterRealm { sky, ..told(epoch) });
        let skies = app.world().resource::<Skies>();
        let shown = app.world().resource::<ShownRealm>();
        assert_eq!(shown.home_sky(skies), Some(0));
        skies.world_index()
    };
    assert_eq!(over(&mut app, 1, Some(2)), Some(2));
    assert_eq!(over(&mut app, 2, Some(1)), Some(1));
    assert_eq!(over(&mut app, 3, Some(9)), Some(0), "one that is not there");
    assert_eq!(over(&mut app, 4, Some(1)), Some(1));
    assert_eq!(over(&mut app, 5, None), Some(0));
}
