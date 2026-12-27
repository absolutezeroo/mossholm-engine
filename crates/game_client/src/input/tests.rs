//! Actions headless: the default keys, the player's changes, faulty entries.

use std::collections::BTreeSet;

use bevy::input::InputPlugin;
use bevy::input::keyboard::KeyCode;

use super::*;

fn app(bindings: &[(&str, &[&str])]) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, InputPlugin))
        .insert_resource(keys(bindings));
    ensure(&mut app);
    // A second plugin that needs the actions.
    ensure(&mut app);
    app.finish();
    app.update();
    app
}

fn keys(bindings: &[(&str, &[&str])]) -> KeyBindings {
    KeyBindings {
        bindings: bindings
            .iter()
            .map(|(action, names)| {
                let names = names.iter().map(|name| (*name).to_owned()).collect();
                ((*action).to_owned(), KeyNames(names))
            })
            .collect(),
    }
}

fn set(app: &mut App, trigger: Trigger, down: bool) {
    let world = app.world_mut();
    match trigger {
        Trigger::Key(key) => {
            let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
            if down {
                keys.press(key);
            } else {
                keys.release(key);
            }
        }
        Trigger::Mouse(button) => {
            let mut buttons = world.resource_mut::<ButtonInput<MouseButton>>();
            if down {
                buttons.press(button);
            } else {
                buttons.release(button);
            }
        }
    }
}

/// The actions down, and those that began this frame.
fn read(app: &mut App) -> (Vec<&'static str>, Vec<&'static str>) {
    app.world_mut()
        .run_system_cached(|actions: Actions<'_, '_>| {
            let names = || action::ACTIONS.iter().map(|action| action.name);
            (
                names().filter(|name| actions.pressed(name)).collect(),
                names().filter(|name| actions.just_pressed(name)).collect(),
            )
        })
        .unwrap()
}

/// Presses `trigger` alone for a frame, then releases it: the actions it began.
fn tap(app: &mut App, trigger: Trigger) -> Vec<&'static str> {
    set(app, trigger, true);
    app.update();
    let (_, began) = read(app);
    set(app, trigger, false);
    app.update();
    assert_eq!(read(app), (vec![], vec![]), "{trigger:?} released");
    began
}

/// The controls the game had before actions existed, key by key.
#[test]
fn the_defaults_are_the_keys_the_game_always_had() {
    let mut app = app(&[]);
    let expected = [
        ("KeyW", action::FORWARD),
        ("KeyS", action::BACK),
        ("KeyA", action::LEFT),
        ("KeyD", action::RIGHT),
        ("Space", action::JUMP),
        ("ShiftLeft", action::SPRINT),
        ("ControlLeft", action::SNEAK),
        ("MouseLeft", action::BREAK),
        ("MouseRight", action::USE),
        ("KeyE", action::NEXT_BLOCK),
        ("KeyQ", action::PREVIOUS_BLOCK),
        ("F5", action::VIEW),
        ("KeyT", action::CONSOLE),
        ("KeyB", action::EMOTES),
        ("KeyI", action::INVENTORY),
        ("KeyG", action::THROW),
        ("MouseMiddle", action::PICK_BLOCK),
        ("Digit1", action::SLOTS[0]),
        ("Digit2", action::SLOTS[1]),
        ("Digit3", action::SLOTS[2]),
        ("Digit4", action::SLOTS[3]),
        ("Digit5", action::SLOTS[4]),
        ("Digit6", action::SLOTS[5]),
        ("Digit7", action::SLOTS[6]),
        ("Digit8", action::SLOTS[7]),
        ("Digit9", action::SLOTS[8]),
    ];
    assert_eq!(expected.len(), action::ACTIONS.len(), "every action");
    for (key, action) in expected {
        let trigger = Trigger::named(key).unwrap();
        assert_eq!(tap(&mut app, trigger), [action], "{key}");
    }
}

#[test]
fn a_key_is_read_back_from_its_name() {
    let defaults = action::ACTIONS.iter().flat_map(|action| action.defaults);
    for trigger in defaults.copied().chain([
        Trigger::Mouse(MouseButton::Back),
        Trigger::Key(KeyCode::NumpadAdd),
    ]) {
        assert_eq!(Trigger::named(&trigger.name()), Some(trigger));
    }
}

#[test]
fn action_names_are_unique_and_namespaced() {
    let names: BTreeSet<_> = action::ACTIONS.iter().map(|action| action.name).collect();
    assert_eq!(names.len(), action::ACTIONS.len());
    assert!(names.iter().all(|name| name.contains('.')));
}

#[test]
fn a_held_key_begins_its_action_once() {
    let mut app = app(&[]);
    set(&mut app, Trigger::Key(KeyCode::KeyW), true);
    app.update();
    assert_eq!(
        read(&mut app),
        (vec![action::FORWARD], vec![action::FORWARD])
    );
    app.update();
    assert_eq!(read(&mut app), (vec![action::FORWARD], vec![]));
}

#[test]
fn an_action_has_the_players_keys_instead_of_its_own() {
    let mut app = app(&[(action::JUMP, &["KeyJ", "MouseBack"]), (action::SNEAK, &[])]);
    for (key, began) in [
        ("KeyJ", vec![action::JUMP]),
        ("MouseBack", vec![action::JUMP]),
        ("Space", vec![]),
        ("ControlLeft", vec![]),
    ] {
        assert_eq!(tap(&mut app, Trigger::named(key).unwrap()), began, "{key}");
    }
}

#[test]
fn a_change_applies_in_the_running_game() {
    let mut app = app(&[]);
    app.insert_resource(keys(&[(action::JUMP, &["KeyJ"])]));
    app.update();
    let key = |name: &str| Trigger::named(name).unwrap();
    assert_eq!(tap(&mut app, key("KeyJ")), [action::JUMP]);
    assert_eq!(tap(&mut app, key("Space")), [] as [&str; 0]);
    app.insert_resource(KeyBindings::default());
    app.update();
    assert_eq!(tap(&mut app, key("Space")), [action::JUMP]);
}

/// One bad entry never costs the player their other keys.
#[test]
fn a_faulty_entry_keeps_its_default_and_an_unknown_action_is_kept() {
    let written = r#"{
        "mossholm.jump": ["KeyJ"],
        "mossholm.sneak": ["NoSuchKey"],
        "mossholm.sprint": 12,
        "mossholm.view": "F6",
        "other.action": ["KeyO"],
    }"#;
    // As the settings read it: a generic value first.
    let bindings: BTreeMap<String, KeyNames> = ron::from_str::<ron::Value>(written)
        .unwrap()
        .into_rust()
        .unwrap();
    let (keymap, warnings) = Keymap::new(
        action::ACTIONS,
        &KeyBindings {
            bindings: bindings.clone(),
        },
    );
    let key = |name: &str| vec![Trigger::named(name).unwrap()];
    assert_eq!(keymap.triggers(action::JUMP), key("KeyJ"));
    assert_eq!(keymap.triggers(action::SNEAK), key("ControlLeft"));
    assert_eq!(keymap.triggers(action::SPRINT), key("ShiftLeft"));
    assert_eq!(keymap.triggers(action::VIEW), key("F6"));
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(bindings.contains_key("other.action"), "still in the file");
}

/// Stage O-13: a pack's default key gives way to every key in use, comes back when it is free,
/// and is the player's to choose all the same.
#[test]
fn a_packs_default_key_never_takes_one_in_use() {
    let packs = crate::settings::packs::tests::my_mod().actions;
    let actions = action::ActionList::with_packs(&packs);
    let (map, wave) = (packs[0], packs[1]);
    let keymap = |bindings: &KeyBindings| Keymap::new(&actions.0, bindings).0;
    let key = |key| Trigger::Key(key);

    let free = keymap(&KeyBindings::default());
    assert_eq!(free.triggers(map.name), [key(KeyCode::KeyM)]);
    assert_eq!(free.triggers(wave.name), [key(KeyCode::KeyH)]);
    assert_eq!(free.taken(wave.name), [key(KeyCode::KeyW)]);
    assert_eq!(free.triggers(action::FORWARD), [key(KeyCode::KeyW)]);

    // The player gives the pack's key to the game, then to the pack again.
    let mut bindings = keys(&[(action::JUMP, &["KeyM"])]);
    let used = keymap(&bindings);
    assert!(used.triggers(map.name).is_empty());
    assert_eq!(used.taken(map.name), [key(KeyCode::KeyM)]);
    bindings.set(&map, &[key(KeyCode::KeyM)]);
    let chosen = keymap(&bindings);
    assert_eq!(chosen.triggers(map.name), [key(KeyCode::KeyM)]);
    assert_eq!(chosen.triggers(action::JUMP), [key(KeyCode::KeyM)]);
    assert!(chosen.taken(map.name).is_empty());
    assert!(chosen.is_changed(map.name));
}

/// The action is read by its name, with no code of its own.
#[test]
fn a_packs_action_is_pressed_by_its_key() {
    let packs = crate::settings::packs::tests::my_mod().actions;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, InputPlugin))
        .insert_resource(action::ActionList::with_packs(&packs));
    ensure(&mut app);
    app.finish();
    app.update();
    set(&mut app, Trigger::Key(KeyCode::KeyM), true);
    app.update();
    let pressed = app
        .world_mut()
        .run_system_cached(|actions: Actions<'_, '_>| {
            (
                actions.just_pressed("my_mod.map"),
                actions.pressed("my_mod.wave"),
            )
        })
        .unwrap();
    assert_eq!(pressed, (true, false));
}
