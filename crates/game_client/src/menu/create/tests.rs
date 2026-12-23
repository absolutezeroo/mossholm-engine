//! The creation form headless: its values read and checked, Create (or Enter in a field)
//! asks the binary and returns to the list, an empty name says why and asks nothing.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::text::EditableText;
use bevy::window::Window;

use super::super::title::tests::{Requests, menu_app, press, screen, texts};
use super::*;

fn form_app() -> App {
    let mut app = menu_app(true, None);
    press(&mut app, "solo");
    app.update();
    press(&mut app, "new-world");
    app.update();
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    app.world_mut().resource_mut::<Requests>().0.clear();
    app
}

fn field(app: &mut App, name: &str) -> Entity {
    let world = app.world_mut();
    world
        .query::<(Entity, &UiField)>()
        .iter(world)
        .find(|(_, field)| field.name == name)
        .map(|(entity, _)| entity)
        .unwrap_or_else(|| panic!("no field `{name}`"))
}

fn type_in(app: &mut App, name: &str, text: &str) {
    let entity = field(app, name);
    app.world_mut()
        .get_mut::<EditableText>(entity)
        .unwrap()
        .editor
        .set_text(text);
}

#[test]
fn the_form_checks_the_name_and_reads_the_seed() {
    assert_eq!(
        read_form("  My World ", ""),
        Ok(("My World".to_owned(), None))
    );
    assert_eq!(read_form("A", "42"), Ok(("A".to_owned(), Some(42))));
    assert!(read_form("   ", "").is_err());
    assert!(read_form("A", "18446744073709551616").is_err(), "past u64");
}

#[test]
fn create_asks_with_the_default_name_and_a_random_seed_then_shows_the_list() {
    let mut app = form_app();
    press(&mut app, "create");
    app.update();
    // Then the list, shown again, asks for the worlds.
    assert_eq!(
        app.world().resource::<Requests>().0,
        [
            SoloRequest::Create {
                name: "New World".to_owned(),
                seed: None,
                allow_cheats: false,
            },
            SoloRequest::Refresh
        ]
    );
    assert_eq!(screen(&app), MenuScreen::Solo);
}

#[test]
fn an_empty_name_says_why_and_asks_nothing() {
    let mut app = form_app();
    type_in(&mut app, "world-name", "   ");
    press(&mut app, "create");
    app.update();
    assert!(app.world().resource::<Requests>().0.is_empty());
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "give the world a name")
    );
}

/// Either Enter key: the numeric keypad's did nothing before (audit A75).
#[test]
fn enter_in_a_field_sends_the_form() {
    for key in [KeyCode::Enter, KeyCode::NumpadEnter] {
        enter_sends_the_form(key);
    }
}

fn enter_sends_the_form(key_code: KeyCode) {
    let mut app = form_app();
    type_in(&mut app, "world-name", "Viking Bay");
    type_in(&mut app, "seed", "123");
    let seed = field(&mut app, "seed");
    // A real window: the event bubbles up to it and stops there.
    let window = app.world_mut().spawn(Window::default()).id();
    app.world_mut().trigger(FocusedInput::new(
        seed,
        KeyboardInput {
            key_code,
            logical_key: Key::Enter,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        },
        window,
    ));
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [
            SoloRequest::Create {
                name: "Viking Bay".to_owned(),
                seed: Some(123),
                allow_cheats: false,
            },
            SoloRequest::Refresh
        ]
    );
}

#[test]
fn cancel_returns_to_the_list_without_asking() {
    let mut app = form_app();
    press(&mut app, "cancel");
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::Refresh],
        "only the list's own refresh"
    );
    assert_eq!(screen(&app), MenuScreen::Solo);
}

/// Enter and a click in one frame (the screen changes the next one) create one world.
#[test]
fn the_form_is_sent_once_per_visit() {
    let mut app = form_app();
    let create = super::super::title::tests::button(&mut app, "create").unwrap();
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: create });
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: create });
    app.update();
    let creates = app
        .world()
        .resource::<Requests>()
        .0
        .iter()
        .filter(|request| matches!(request, SoloRequest::Create { .. }))
        .count();
    assert_eq!(creates, 1);
}

/// A click focuses the field it lands on, as in the real game: `PointerFocusPlugin` asks with a
/// bubbling `AcquireFocus`, which only a `TabIndex` entity takes; otherwise it reaches the
/// window, which clears the focus (click outside to unfocus). Failed without the fields'
/// `TabIndex`: a click took the focus away and nothing could be typed (the fields had only
/// been filled by `game/menu fill` and in tests, never typed into).
#[test]
fn clicking_a_field_focuses_it() {
    use bevy::input_focus::pointer_focus::PointerFocusPlugin;
    use bevy::input_focus::{AcquireFocus, InputFocus};
    use bevy::window::PrimaryWindow;

    let mut app = form_app();
    app.add_plugins(PointerFocusPlugin);
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    for name in ["world-name", "seed"] {
        let target = field(&mut app, name);
        app.world_mut().trigger(AcquireFocus {
            focused_entity: target,
            window,
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().resource::<InputFocus>().get(),
            Some(target),
            "{name}"
        );
    }
}

/// Step D5-5a: "Allow cheats" is off on every visit; the toggle says its state and the world
/// is asked with it.
#[test]
fn the_cheats_toggle_is_off_by_default_and_asks_with_its_state() {
    let mut app = form_app();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Allow cheats: OFF")
    );
    press(&mut app, "allow-cheats");
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Allow cheats: ON")
    );
    press(&mut app, "create");
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0.first(),
        Some(&SoloRequest::Create {
            name: "New World".to_owned(),
            seed: None,
            allow_cheats: true,
        })
    );
    // A new visit starts off again.
    press(&mut app, "new-world");
    app.update();
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Allow cheats: OFF")
    );
    app.world_mut().resource_mut::<Requests>().0.clear();
    press(&mut app, "create");
    app.update();
    assert!(matches!(
        app.world().resource::<Requests>().0.first(),
        Some(SoloRequest::Create {
            allow_cheats: false,
            ..
        })
    ));
}
