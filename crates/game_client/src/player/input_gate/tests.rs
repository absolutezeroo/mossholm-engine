//! The player's controls headless: paused, or typing in a text field, a held movement key
//! writes no movement button (the input is still written, so the player stands still), and
//! the run condition is false; resumed, or the focus elsewhere, they read the keys again.

use std::time::Duration;

use bevy::ecs::system::RunSystemOnce as _;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::time::TimeUpdateStrategy;
use game_net::{LocalInputMarker, MoveActionState};
use game_protocol::MoveInput;

use super::*;
use crate::ClientPhase;
use crate::app_state::AppState;
use crate::menu::{DeathScreen, LoadingScreen};
use crate::player::aim::TargetedBlock;
use crate::player::camera::OrbitCamera;

/// The player's control plugin in game, with a local player's input state and W held.
fn game_app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::app_state::plugin))
        .add_sub_state::<ClientPhase>()
        .add_sub_state::<Pause>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        // Read by `scroll_fly_speed`; Bevy's `InputPlugin` would insert them.
        .init_resource::<AccumulatedMouseScroll>()
        .init_resource::<MouseScrollPixelsPerLine>()
        .init_resource::<TargetedBlock>()
        .init_resource::<InputFocus>()
        .add_plugins(crate::player::control::plugin);
    // The actions' systems (`crate::input`) are made there.
    app.finish();
    app.world_mut().spawn(OrbitCamera::default());
    let player = app
        .world_mut()
        .spawn((MoveActionState::default(), LocalInputMarker::default()))
        .id();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.update();
    assert_eq!(
        *app.world().resource::<State<Pause>>().get(),
        Pause::Running
    );
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyW);
    app.update();
    (app, player)
}

/// The buttons a tick writes into the local player's input.
fn sent(app: &mut App, player: Entity) -> u8 {
    app.world_mut().run_schedule(FixedPreUpdate);
    app.world()
        .get::<MoveActionState>(player)
        .unwrap()
        .0
        .0
        .buttons
}

fn active(app: &mut App) -> bool {
    app.world_mut()
        .run_system_once(player_controls_active)
        .unwrap()
}

fn set_pause(app: &mut App, pause: Pause) {
    app.world_mut()
        .resource_mut::<NextState<Pause>>()
        .set(pause);
    app.update();
}

#[test]
fn paused_the_player_stands_still_until_resumed() {
    let (mut app, player) = game_app();
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD);
    assert!(active(&mut app));

    set_pause(&mut app, Pause::Paused);
    assert_eq!(sent(&mut app, player), 0, "still written, with no button");
    assert!(!active(&mut app));

    set_pause(&mut app, Pause::Running);
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD);
    assert!(active(&mut app));
}

/// The mouse picks, the feet go on.
#[test]
fn while_it_picks_an_emote_the_player_walks_on() {
    let (mut app, player) = game_app();
    let wheel = app.world_mut().spawn(MouseTaken).id();
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD);
    assert!(!active(&mut app));
    app.world_mut().despawn(wheel);
    assert!(active(&mut app));
}

/// A jump shorter than a tick, while an emote is picked, is not lost, nor made twice.
#[test]
fn while_it_picks_an_emote_a_short_jump_is_kept() {
    let (mut app, player) = game_app();
    // No tick runs in these frames.
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    app.world_mut().spawn(MouseTaken);
    let space = |app: &mut App, down: bool| {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        // As Bevy's `InputPlugin` does each frame: a key just pressed counts as down.
        keys.clear();
        if down {
            keys.press(KeyCode::Space);
        } else {
            keys.release(KeyCode::Space);
        }
        app.update();
    };
    space(&mut app, true);
    space(&mut app, false);
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD | MoveInput::JUMP);
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD);
}

/// The player exists before the loading screen goes; it does not walk unseen.
#[test]
fn behind_the_loading_screen_the_player_stands_still() {
    let (mut app, player) = game_app();
    let screen = app.world_mut().spawn(LoadingScreen::default()).id();
    assert_eq!(sent(&mut app, player), 0);
    assert!(!active(&mut app));

    app.world_mut().despawn(screen);
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD);
    assert!(active(&mut app));
}

/// Whatever is drawn over the game stops the player for as long as it is there: the mark alone, and the
/// death screen with it.
#[test]
fn behind_a_screen_drawn_over_the_game_the_player_stands_still() {
    let (mut app, player) = game_app();
    let screens = [
        app.world_mut().spawn(KeysTaken).id(),
        app.world_mut().spawn(DeathScreen).id(),
    ];
    for screen in screens {
        assert!(app.world().get::<KeysTaken>(screen).is_some());
        assert_eq!(sent(&mut app, player), 0);
        assert!(!active(&mut app));
        app.world_mut().despawn(screen);
    }
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD);
    assert!(active(&mut app));
}

/// A `TextInput` consumes its keys for the text, but `ButtonInput<KeyCode>` still has them.
#[test]
fn keys_typed_in_a_focused_text_field_move_nothing() {
    let (mut app, player) = game_app();
    let field = app.world_mut().spawn(EditableText::new("")).id();
    app.insert_resource(InputFocus::from_entity(field));
    assert_eq!(sent(&mut app, player), 0);
    assert!(!active(&mut app));

    // The focus on something else (a button): the keys are the player's again.
    let button = app.world_mut().spawn_empty().id();
    app.insert_resource(InputFocus::from_entity(button));
    assert_eq!(sent(&mut app, player), MoveInput::FORWARD);
    assert!(active(&mut app));
}
