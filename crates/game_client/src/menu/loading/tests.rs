//! The loading screen headless: shown from a session's start, its line following the phase,
//! gone once the local player exists and the land around it is drawn (the empty sky before it
//! is never seen), or after a wait.

use bevy::time::TimeUpdateStrategy;
use game_voxel::{ChunkPos, SUB_BLOCK_UNITS, SubBlockPos, chunk::FaceConnectivity};

use super::super::title::tests::{menu_app, press, texts};
use super::*;

/// The chunk of the player of [`entered_app`].
const HOME: ChunkPos = ChunkPos::new(2, 0, -1);
/// One frame of [`entered_app`].
const FRAME: Duration = Duration::from_millis(100);

fn session_app() -> App {
    let mut app = menu_app(true, None);
    app.add_sub_state::<ClientPhase>();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app
}

fn shown(app: &mut App) -> bool {
    let world = app.world_mut();
    world
        .query_filtered::<(), With<LoadingScreen>>()
        .iter(world)
        .next()
        .is_some()
}

#[test]
fn the_screen_follows_the_phase_until_the_local_player_is_there() {
    let mut app = session_app();
    assert!(shown(&mut app));
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t == "Preparing the world...")
    );
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::LoadingContent);
    app.update();
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t == "Loading the server's content...")
    );
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.update();
    app.update();
    assert!(shown(&mut app), "in game, but no player yet");
    app.world_mut().spawn(LocalPlayer);
    app.update();
    assert!(!shown(&mut app));
}

/// In game where terrain is drawn, none of it yet, the local player in [`HOME`] since the last
/// frame; each frame lasts [`FRAME`].
fn entered_app() -> App {
    let mut app = session_app();
    app.init_resource::<ChunkSight>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.update();
    let middle = |chunk: i32| (chunk * 32 + 16) * SUB_BLOCK_UNITS;
    let feet = SubBlockPos::new(middle(HOME.x), middle(HOME.y), middle(HOME.z));
    app.world_mut().spawn((LocalPlayer, SimPos(feet)));
    app.update();
    app
}

/// Chunk `pos` is in the scene (or known to have nothing to draw).
fn draw(app: &mut App, pos: ChunkPos) {
    app.world_mut()
        .resource_mut::<ChunkSight>()
        .set(pos, Some(FaceConnectivity::ALL));
}

/// Failed before: the screen went with the player's arrival, on an empty sky.
#[test]
fn the_screen_waits_for_the_land_around_the_player() {
    let mut app = entered_app();
    assert!(shown(&mut app), "the player alone is not enough");
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Drawing the land around you...")
    );
    let around = HOME.neighbourhood();
    for pos in around {
        assert!(shown(&mut app), "{pos:?} is not drawn yet");
        draw(&mut app, pos);
        app.update();
    }
    assert!(!shown(&mut app));
}

/// At the smallest view distance only the player's column is ever meshed.
#[test]
fn at_the_smallest_view_distance_the_players_column_is_enough() {
    let mut app = entered_app();
    // As the server granted it, whatever was asked.
    app.insert_resource(ViewDistance::default())
        .insert_resource(GrantedViewDistance(Some(2)));
    for y in -1..=1 {
        assert!(shown(&mut app));
        draw(&mut app, HOME.offset(0, y, 0));
        app.update();
    }
    assert!(!shown(&mut app));
}

/// A chunk that never comes does not keep the player out for ever; the wait starts with the
/// player, not with the session.
#[test]
fn the_screen_goes_without_the_land_after_a_while() {
    let mut app = entered_app();
    app.insert_resource(ConnectionSettings {
        land_timeout_ms: 1_000,
        ..ConnectionSettings::default()
    });
    // `entered_app` waited a frame already.
    for _ in 0..8 {
        app.update();
        assert!(shown(&mut app));
    }
    app.update();
    assert!(!shown(&mut app));
}

/// Another realm (ADR 0109): the screen is there again, names it, and waits for the land of the arrival, even while the
/// player is still said to be where it was.
#[test]
fn the_screen_comes_back_with_another_land() {
    let mut app = entered_app();
    for pos in HOME.neighbourhood() {
        draw(&mut app, pos);
    }
    app.update();
    assert!(!shown(&mut app));
    let arrival = HOME.offset(9, 0, 0);
    let told = game_protocol::EnterRealm {
        arrival,
        ..crate::session::land::tests::told(1)
    };
    crate::session::land::enter(app.world_mut(), told);
    app.update();
    assert!(shown(&mut app), "around the player is not enough");
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Entering Deep...")
    );
    for pos in arrival.neighbourhood() {
        draw(&mut app, pos);
    }
    app.update();
    assert!(!shown(&mut app));
}

#[test]
fn the_screen_goes_with_a_session_that_ends_first() {
    let mut app = session_app();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Title);
    app.update();
    assert!(!shown(&mut app));
}

/// Cancel gives up a session still loading (a server that does not answer).
#[test]
fn cancel_leaves_the_session() {
    let mut app = session_app();
    app.init_resource::<Left>().add_observer(
        |_: On<'_, '_, LeaveSession>, mut left: ResMut<'_, Left>| {
            left.0 += 1;
        },
    );
    press(&mut app, "cancel-loading");
    assert_eq!(app.world().resource::<Left>().0, 1);
}

/// How many `LeaveSession` were triggered (the session plugin, which answers it, is not here).
#[derive(Resource, Default)]
struct Left(u32);
