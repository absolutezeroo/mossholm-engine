//! The console opened and closed: the keys that do it, what is typed while it is open and never
//! reaches the game, the pause and the other screens.

use bevy::camera_controller::free_camera::FreeCameraState;

use super::{
    character, console, console_app, controls_active, escape, field, field_text, fields, key_event,
    keys, open, pause, pending, press, release, sent, tap, type_text,
};
use crate::ClientPhase;
use crate::console::*;
use crate::player::input_gate::Pause;

#[test]
fn t_opens_the_console_with_its_field_focused_and_the_t_is_not_typed() {
    let mut app = console_app();
    assert!(controls_active(&mut app));
    open(&mut app);
    let field = field(&mut app);
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    // `EditableText::new("")`'s own caret move, and no `Insert("t")`.
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
    assert_eq!(field_text(&mut app), "");
    assert!(!controls_active(&mut app), "the keys are the console's");
}

/// AZERTY: `/` is Shift and the key at the US `.` (`KeyCode::Period`); matched on the
/// logical key, it opens wherever the layout puts it.
#[test]
fn slash_opens_the_console_by_its_logical_key_and_is_not_typed() {
    let mut app = console_app();
    tap(&mut app, KeyCode::Period, character("/"), Some("/"));
    assert_eq!(console(&app), Some(Console::Open));
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
}

/// OS repeats of the T that opened the console are not typed; once released, T types.
#[test]
fn holding_the_opening_key_types_nothing_until_it_is_released() {
    let mut app = console_app();
    press(&mut app, KeyCode::KeyT, character("t"), Some("t"));
    assert_eq!(console(&app), Some(Console::Open));
    for _ in 0..3 {
        key_event(
            &mut app,
            KeyCode::KeyT,
            character("t"),
            Some("t"),
            ButtonState::Pressed,
            true,
        );
        app.update();
    }
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
    release(&mut app, KeyCode::KeyT, character("t"));
    type_text(&mut app, "t");
    assert_eq!(
        pending(&mut app),
        [TextEdit::TextEnd(false), TextEdit::Insert("t".into())]
    );
}

#[test]
fn keys_typed_go_into_the_field_and_never_reach_gameplay_until_released() {
    let mut app = console_app();
    open(&mut app);
    type_text(&mut app, "tp 1");
    assert_eq!(
        pending(&mut app),
        [
            TextEdit::TextEnd(false),
            TextEdit::Insert("t".into()),
            TextEdit::Insert("p".into()),
            TextEdit::Insert(" ".into()),
            TextEdit::Insert("1".into()),
        ]
    );
    assert!(sent(&mut app).is_empty(), "typing sends nothing");

    // W held while typing: never pressed for gameplay, even once the console is closed,
    // until it is released (an OS repeat would press it again otherwise).
    press(&mut app, KeyCode::KeyW, character("w"), Some("w"));
    assert!(!keys(&app).pressed(KeyCode::KeyW));
    escape(&mut app);
    assert_eq!(console(&app), Some(Console::Closed));
    key_event(
        &mut app,
        KeyCode::KeyW,
        character("w"),
        Some("w"),
        ButtonState::Pressed,
        true,
    );
    app.update();
    assert!(!keys(&app).pressed(KeyCode::KeyW), "still the console's");
    release(&mut app, KeyCode::KeyW, character("w"));
    assert!(!keys(&app).just_released(KeyCode::KeyW));
    press(&mut app, KeyCode::KeyW, character("w"), Some("w"));
    assert!(keys(&app).pressed(KeyCode::KeyW), "a new press walks");
    assert!(controls_active(&mut app));
}

/// Bevy's text field blurs on Escape during its focus dispatch and lets the key go on: without
/// the console's own handling, the same press would also open the pause.
#[test]
fn escape_closes_the_console_and_never_opens_the_pause() {
    let mut app = console_app();
    open(&mut app);
    press(&mut app, KeyCode::Escape, Key::Escape, None);
    assert_eq!(console(&app), Some(Console::Closed));
    assert_eq!(pause(&app), Some(Pause::Running));
    assert!(
        fields(&mut app).is_empty(),
        "the field goes with the console"
    );

    // Escape still held: its OS repeats are not a new Escape for the pause.
    key_event(
        &mut app,
        KeyCode::Escape,
        Key::Escape,
        None,
        ButtonState::Pressed,
        true,
    );
    app.update();
    assert_eq!(pause(&app), Some(Pause::Running));
    release(&mut app, KeyCode::Escape, Key::Escape);

    // A new Escape is the pause's.
    escape(&mut app);
    assert_eq!(pause(&app), Some(Pause::Paused));
}

/// Escape closes the console even when its field lost the focus (a click on the world), and
/// the pause stays shut: the field's "typing" guard does not hold then, the console's own
/// reading of Escape and the pause's console guard do (failed with both removed).
#[test]
fn escape_without_the_fields_focus_closes_the_console_not_into_the_pause() {
    let mut app = console_app();
    open(&mut app);
    app.world_mut().resource_mut::<InputFocus>().clear();
    press(&mut app, KeyCode::Escape, Key::Escape, None);
    release(&mut app, KeyCode::Escape, Key::Escape);
    assert_eq!(console(&app), Some(Console::Closed));
    assert_eq!(pause(&app), Some(Pause::Running));
}

#[test]
fn the_console_does_not_open_while_paused_with_the_free_camera_or_with_f3_held() {
    let mut app = console_app();
    let t = |app: &mut App| tap(app, KeyCode::KeyT, character("t"), Some("t"));

    escape(&mut app);
    assert_eq!(pause(&app), Some(Pause::Paused));
    t(&mut app);
    assert_eq!(console(&app), Some(Console::Closed), "paused");
    escape(&mut app);
    assert_eq!(pause(&app), Some(Pause::Running));

    // With F3 held every key is the debug modifier's (the chord reader hides it).
    press(&mut app, KeyCode::F3, Key::F3, None);
    t(&mut app);
    tap(&mut app, KeyCode::Period, character("/"), Some("/"));
    assert_eq!(console(&app), Some(Console::Closed), "F3 held");
    release(&mut app, KeyCode::F3, Key::F3);

    let mut free = FreeCameraState::default();
    free.enabled = true;
    let camera = app.world_mut().spawn(free).id();
    press(&mut app, KeyCode::KeyT, character("t"), Some("t"));
    assert_eq!(console(&app), Some(Console::Closed), "free camera");
    app.world_mut()
        .get_mut::<FreeCameraState>(camera)
        .unwrap()
        .enabled = false;
    // The press is still in Bevy's message buffer (two frames): read once, when the console
    // could not open, it never opens it later.
    app.update();
    assert_eq!(console(&app), Some(Console::Closed), "a press read once");
    release(&mut app, KeyCode::KeyT, character("t"));

    // Nothing in the way: T opens it.
    t(&mut app);
    assert_eq!(console(&app), Some(Console::Open));
}

#[test]
fn leaving_the_game_closes_the_console() {
    let mut app = console_app();
    open(&mut app);
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::Offline);
    app.update();
    assert_eq!(console(&app), None);
    assert!(fields(&mut app).is_empty());
}

/// Review of D5-7a: with the console open and its field's focus lost (a click on the world
/// clears it before the field takes it back), the player's controls stay off: only the
/// console's own term in `player_controls_active` keeps that click from grabbing the cursor
/// and editing a block.
#[test]
fn the_players_controls_stay_off_while_the_console_is_open_without_focus() {
    let mut app = console_app();
    open(&mut app);
    app.world_mut().resource_mut::<InputFocus>().clear();
    assert!(!controls_active(&mut app));
}

/// A key held from before the console opened no longer reaches gameplay while it is open.
#[test]
fn a_key_held_before_opening_is_hidden_while_open() {
    let mut app = console_app();
    key_event(
        &mut app,
        KeyCode::KeyW,
        Key::Character("w".into()),
        Some("w"),
        ButtonState::Pressed,
        false,
    );
    app.update();
    assert!(keys(&app).pressed(KeyCode::KeyW));
    open(&mut app);
    app.update();
    assert!(!keys(&app).pressed(KeyCode::KeyW));
}

/// T and Escape in one frame: the pause's Escape wins, the console stays closed.
#[test]
fn t_and_escape_in_one_frame_never_open_both() {
    let mut app = console_app();
    key_event(
        &mut app,
        KeyCode::KeyT,
        Key::Character("t".into()),
        Some("t"),
        ButtonState::Pressed,
        false,
    );
    key_event(
        &mut app,
        KeyCode::Escape,
        Key::Escape,
        None,
        ButtonState::Pressed,
        false,
    );
    app.update();
    app.update();
    assert_ne!(console(&app), Some(Console::Open));
}
