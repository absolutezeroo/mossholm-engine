//! Escape on each screen, headless. Failed before: it did nothing on any of these.

use bevy::prelude::*;

use super::super::MenuScreen;
use super::super::solo::{SoloRequest, WorldEntry, WorldList, WorldStatus};
use super::super::title::tests::{Requests, button, menu_app, press, screen};
use crate::ClientPhase;
use crate::app_state::AppState;
use crate::player::input_gate::Pause;
use crate::session::LeaveSession;

/// Presses Escape for one frame (no `InputPlugin` here to clear it), then lets the screen follow.
fn escape(app: &mut App) {
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    keys.release(KeyCode::Escape);
    keys.clear();
    app.update();
}

/// The Solo screen over one world.
fn solo_app() -> App {
    let mut app = menu_app(true, None);
    press(&mut app, "solo");
    app.update();
    *app.world_mut().resource_mut::<WorldList>() = WorldList {
        worlds: vec![WorldEntry {
            id: "a".to_owned(),
            name: "World a".to_owned(),
            last_played: None,
            status: WorldStatus::Ready,
            packs: Vec::new(),
            mode: None,
            allow_cheats: false,
            cheats_used: false,
            preview: None,
        }],
        loaded: true,
        ..WorldList::default()
    };
    app.update();
    app
}

#[test]
fn escape_goes_back_one_screen_at_a_time() {
    let mut app = solo_app();
    press(&mut app, "new-world");
    app.update();
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Solo, "the form is cancelled");
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Main);
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Main, "nothing behind it");

    press(&mut app, "multiplayer");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Multiplayer);
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Main);
}

#[test]
fn escape_cancels_the_question_before_the_screen() {
    let mut app = solo_app();
    press(&mut app, "delete:a");
    assert!(button(&mut app, "confirm-delete").is_some());
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Solo);
    assert!(button(&mut app, "confirm-delete").is_none());
    assert!(button(&mut app, "play:a").is_some(), "the list is back");
    let asked = &app.world().resource::<Requests>().0;
    assert!(
        !asked
            .iter()
            .any(|request| matches!(request, SoloRequest::Delete(_))),
        "{asked:?}"
    );
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Main);
}

#[test]
fn escape_gives_up_a_session_still_loading() {
    #[derive(Resource, Default)]
    struct Left(u32);

    let mut app = menu_app(true, None);
    app.init_resource::<Left>().add_observer(
        |_: On<'_, '_, LeaveSession>, mut left: ResMut<'_, Left>| {
            left.0 += 1;
        },
    );
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    escape(&mut app);
    assert_eq!(app.world().resource::<Left>().0, 1);

    // In game but without its player yet, the screen is still there: no pause under it.
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.update();
    escape(&mut app);
    assert_eq!(app.world().resource::<Left>().0, 2);
    let pause = app.world().resource::<State<Pause>>();
    assert_eq!(*pause.get(), Pause::Running);
}
