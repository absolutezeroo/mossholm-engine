//! The loading screen headless: shown from a session's start, its line following the phase,
//! gone once the local player exists (the empty sky before it is never seen).

use super::super::title::tests::{menu_app, press, texts};
use super::*;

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
