//! The Keys page driven by real key messages.

use bevy::input::gamepad::{GamepadSettings, RawGamepadButtonChangedEvent, RawGamepadEvent};
use bevy::input::mouse::MouseButtonInput;
use bevy::window::PrimaryWindow;

use super::super::tests::{app, app_with, is_open, press, texts};
use super::*;
use crate::input::action;
use crate::ui::test_support::{focus_on, focused, label, named, tap};

fn keys_page() -> App {
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    press(&mut app, "tab:keys");
    app
}

/// Presses `name`'s button, then `key`, and lets the page follow.
fn rebind(app: &mut App, name: &str, key: KeyCode) {
    press(app, name);
    assert!(app.world().contains_resource::<Capture>());
    tap(app, key);
    app.update();
    app.update();
}

fn shown(app: &mut App, name: &str) -> String {
    let button = named(app, name);
    label(app, button)
}

fn triggers(app: &App, action: &str) -> Vec<Trigger> {
    app.world().resource::<Keymap>().triggers(action).to_vec()
}

const JUMP_0: &str = "key:mossholm.jump:0";
const JUMP_1: &str = "key:mossholm.jump:1";

#[test]
fn a_new_key_is_taken_shown_and_reset() {
    let mut app = keys_page();
    assert_eq!(shown(&mut app, JUMP_0), "Space");
    assert_eq!(shown(&mut app, JUMP_1), "-");
    rebind(&mut app, JUMP_1, KeyCode::KeyJ);
    assert_eq!(shown(&mut app, JUMP_1), "J");
    rebind(&mut app, JUMP_0, KeyCode::KeyK);
    assert_eq!(
        triggers(&app, action::JUMP),
        [Trigger::Key(KeyCode::KeyK), Trigger::Key(KeyCode::KeyJ)]
    );
    // The same key twice is one key.
    rebind(&mut app, JUMP_0, KeyCode::KeyJ);
    assert_eq!(triggers(&app, action::JUMP), [Trigger::Key(KeyCode::KeyJ)]);
    press(&mut app, "reset-key:mossholm.jump");
    app.update();
    assert_eq!(shown(&mut app, JUMP_0), "Space");
    assert_eq!(
        *app.world().resource::<KeyBindings>(),
        KeyBindings::default()
    );
}

/// Neither the menu's Escape, nor the focused button's Enter, nor Tab sees a key that is asked for.
#[test]
fn the_key_taken_does_nothing_else() {
    let mut app = keys_page();
    let button = named(&mut app, JUMP_0);
    focus_on(&mut app, button);
    rebind(&mut app, JUMP_0, KeyCode::Escape);
    assert!(is_open(&app), "Escape only cancels");
    assert_eq!(triggers(&app, action::JUMP), [Trigger::Key(KeyCode::Space)]);
    for key in [KeyCode::Enter, KeyCode::Tab] {
        rebind(&mut app, JUMP_0, key);
        assert_eq!(triggers(&app, action::JUMP), [Trigger::Key(key)]);
        assert!(!app.world().contains_resource::<Capture>());
        // The rows were made again: the focus is on the same button.
        let button = named(&mut app, JUMP_0);
        assert_eq!(focused(&app), Some(button));
    }
    tap(&mut app, KeyCode::Escape);
    app.update();
    assert!(!is_open(&app), "and Escape leaves again");
}

#[test]
fn delete_leaves_no_key_and_the_debug_keys_are_refused() {
    let mut app = keys_page();
    press(&mut app, JUMP_0);
    tap(&mut app, KeyCode::F3);
    app.update();
    assert!(app.world().contains_resource::<Capture>(), "still asking");
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains("F3 and F4 are"))
    );
    tap(&mut app, KeyCode::Delete);
    app.update();
    app.update();
    assert_eq!(triggers(&app, action::JUMP), []);
    assert_eq!(shown(&mut app, JUMP_0), "-");
}

#[test]
fn a_mouse_button_is_a_key_too() {
    let mut app = keys_page();
    press(&mut app, JUMP_0);
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    world.write_message(MouseButtonInput {
        button: MouseButton::Back,
        state: ButtonState::Pressed,
        window,
    });
    app.update();
    app.update();
    assert_eq!(
        triggers(&app, action::JUMP),
        [Trigger::Mouse(MouseButton::Back)]
    );
}

#[test]
fn a_shared_key_is_said_on_both_rows_and_kept_where_asked() {
    let mut app = keys_page();
    rebind(&mut app, JUMP_0, KeyCode::ControlLeft);
    let said = texts(&mut app);
    assert!(said.contains(&"! Same key: Sneak".to_owned()), "{said:?}");
    assert!(said.iter().any(|text| text.starts_with("! Same key: Jump")));
    press(&mut app, "only:mossholm.jump");
    app.update();
    assert_eq!(triggers(&app, action::SNEAK), []);
    assert_eq!(
        triggers(&app, action::JUMP),
        [Trigger::Key(KeyCode::ControlLeft)]
    );
    assert!(
        !texts(&mut app)
            .iter()
            .any(|text| text.starts_with("! Same"))
    );
    press(&mut app, "reset-keys");
    app.update();
    assert_eq!(
        *app.world().resource::<KeyBindings>(),
        KeyBindings::default()
    );
}

#[test]
fn undo_puts_the_keys_back() {
    let mut app = keys_page();
    rebind(&mut app, JUMP_0, KeyCode::KeyJ);
    press(&mut app, "undo-changes");
    app.update();
    assert_eq!(shown(&mut app, JUMP_0), "Space");
}

/// Stage O-13: a pack's actions come under its name; a default key already used is said, not
/// taken, and can be chosen all the same.
#[test]
fn a_packs_actions_are_listed_changed_and_reset() {
    const WAVE_0: &str = "key:my_mod.wave:0";
    let (mut app, _) = app_with(Vec::new(), crate::settings::packs::tests::my_mod());
    press(&mut app, "options");
    press(&mut app, "tab:keys");
    assert!(texts(&mut app).contains(&"My mod".to_owned()));
    assert!(texts(&mut app).contains(&"! W is used by: Walk forward".to_owned()));
    assert_eq!(shown(&mut app, WAVE_0), "H");
    rebind(&mut app, WAVE_0, KeyCode::KeyW);
    assert_eq!(shown(&mut app, WAVE_0), "W");
    assert_eq!(
        triggers(&app, action::FORWARD),
        [Trigger::Key(KeyCode::KeyW)],
        "shared once the player says so"
    );
    press(&mut app, "reset-key:my_mod.wave");
    app.update();
    assert_eq!(shown(&mut app, WAVE_0), "H");
    assert_eq!(
        *app.world().resource::<KeyBindings>(),
        KeyBindings::default()
    );
}

/// The Controller page: a button for each action, asked of the controller; no key is one, and Start gives up.
#[test]
fn a_button_is_asked_of_the_controller() {
    const JUMP: &str = "pad:mossholm.jump";
    let (mut app, _) = app(Vec::new());
    press(&mut app, "options");
    press(&mut app, "tab:pad");
    assert_eq!(shown(&mut app, JUMP), "A (bottom)");
    let pad = app.world_mut().spawn(Gamepad::default()).id();
    let push = |app: &mut App, button: GamepadButton| {
        let settings = app.world().get::<GamepadSettings>(pad).cloned();
        assert!(settings.is_some(), "Bevy reads it");
        for value in [1.0, 0.0] {
            let raw = RawGamepadButtonChangedEvent::new(pad, button, value);
            app.world_mut().write_message(RawGamepadEvent::Button(raw));
            app.update();
        }
        app.update();
    };
    let buttons = |app: &App| {
        let keymap = app.world().resource::<Keymap>().on(Device::Pad);
        keymap.triggers(action::JUMP).to_vec()
    };
    press(&mut app, JUMP);
    tap(&mut app, KeyCode::KeyJ);
    assert!(app.world().contains_resource::<Capture>(), "still asking");
    push(&mut app, GamepadButton::North);
    assert_eq!(buttons(&app), [Trigger::Pad(GamepadButton::North)]);
    assert_eq!(shown(&mut app, JUMP), "Y (top)");
    // The keys are as they were.
    assert_eq!(triggers(&app, action::JUMP), [Trigger::Key(KeyCode::Space)]);
    assert!(!app.world().contains_resource::<Capture>());

    press(&mut app, JUMP);
    push(&mut app, GamepadButton::Start);
    assert!(!app.world().contains_resource::<Capture>());
    assert!(is_open(&app), "it gave up the question alone");
    assert_eq!(buttons(&app), [Trigger::Pad(GamepadButton::North)]);

    press(&mut app, "reset-key:mossholm.jump");
    assert_eq!(buttons(&app), [Trigger::Pad(GamepadButton::South)]);
}
