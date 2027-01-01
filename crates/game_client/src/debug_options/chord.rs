//! The F3 modifier. Holding F3 turns the next key presses into chords: F3+key sends its
//! [`DebugAction`], and a plain tap of F3 (press then release with no other key in between)
//! toggles the overlay.
//!
//! Swallowing: every key pressed while F3 is held is removed from `ButtonInput<KeyCode>`
//! (`reset`) until it is released, even after F3 is let go. The system runs in `PreUpdate`
//! right after Bevy's keyboard input system, before any gameplay system reads keys, so
//! gameplay needs no change: F3+1 never picks the first place of the bar, F3+W never walks. A key that
//! In a text field a chord types nothing: its key press loses its letter before the focused widget is given it. A key that
//! was already held before F3 (walking while opening a chord) is left alone.
//!
//! Chords are read from `KeyboardInput` messages, not `ButtonInput`, to see OS key repeats
//! (`repeat`): a held F3+G toggles once, not at the keyboard's repeat rate.

use bevy::{
    input::{
        ButtonState, InputSystems,
        keyboard::{Key, KeyboardFocusLost, KeyboardInput, NativeKey},
    },
    input_focus::InputFocusSystems,
    prelude::*,
};

use crate::debug_options::{DebugAction, DebugSettings};

/// Where the modifier stands, and the keys hidden from gameplay.
#[derive(Resource, Default, Debug)]
pub struct ChordState {
    held: bool,
    /// A chord was pressed since the modifier went down: its release is not a tap.
    chorded: bool,
    /// Keys pressed while the modifier was held and not released yet.
    swallowed: Vec<KeyCode>,
}

impl ChordState {
    /// Whether the F3 modifier is held, read from the keyboard's messages: right even when
    /// another reader (the console) hid it from `ButtonInput<KeyCode>`.
    pub fn held(&self) -> bool {
        self.held
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<ChordState>().add_systems(
        PreUpdate,
        read_chords
            .after(InputSystems)
            .before(InputFocusSystems::Dispatch),
    );
}

pub fn read_chords(
    mut events: MessageMutator<'_, '_, KeyboardInput>,
    mut focus_lost: MessageReader<'_, '_, KeyboardFocusLost>,
    mut keys: ResMut<'_, ButtonInput<KeyCode>>,
    settings: Res<'_, DebugSettings>,
    mut state: ResMut<'_, ChordState>,
    mut actions: MessageWriter<'_, DebugAction>,
) {
    for event in events.read() {
        let key = event.key_code;
        match event.state {
            ButtonState::Pressed if key == settings.modifier => {
                if !event.repeat {
                    state.held = true;
                    state.chorded = false;
                }
            }
            ButtonState::Released if key == settings.modifier => {
                if state.held && !state.chorded {
                    actions.write(DebugAction::Overlay);
                }
                state.held = false;
            }
            ButtonState::Pressed => {
                if state.held && !event.repeat {
                    state.chorded = true;
                    if let Some(&(_, action)) = settings.chords.iter().find(|(k, _)| *k == key) {
                        actions.write(action);
                    }
                    if !state.swallowed.contains(&key) {
                        state.swallowed.push(key);
                    }
                }
                // Its repeats too, even once the modifier is let go.
                if state.swallowed.contains(&key) {
                    event.logical_key = Key::Unidentified(NativeKey::Unidentified);
                    event.text = None;
                }
            }
            ButtonState::Released => state.swallowed.retain(|&k| k != key),
        }
    }
    // Bevy releases every key on focus loss without sending the releases.
    if !focus_lost.is_empty() {
        focus_lost.clear();
        *state = ChordState::default();
    }
    for &key in &state.swallowed {
        keys.reset(key);
    }
}

/// `KeyCode::Digit1` as `1`, `KeyCode::KeyG` as `G`, others by their `KeyCode` name.
pub fn key_label(key: KeyCode) -> String {
    let name = format!("{key:?}");
    let short = name
        .strip_prefix("Digit")
        .or_else(|| name.strip_prefix("Key"))
        .unwrap_or(&name);
    short.to_owned()
}

#[cfg(test)]
mod tests {
    use bevy::input::keyboard::keyboard_input_system;

    use super::*;
    use crate::debug_options::shown::Entry;

    #[derive(Resource, Default)]
    struct Fired(Vec<DebugAction>);

    fn app() -> App {
        let mut app = App::new();
        app.add_message::<KeyboardInput>()
            .add_message::<KeyboardFocusLost>()
            .add_message::<DebugAction>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<Key>>()
            .init_resource::<DebugSettings>()
            .init_resource::<Fired>()
            .add_plugins(plugin)
            .add_systems(PreUpdate, keyboard_input_system.in_set(InputSystems))
            .add_systems(
                Update,
                |mut actions: MessageReader<'_, '_, DebugAction>, mut fired: ResMut<'_, Fired>| {
                    fired.0.extend(actions.read().copied());
                },
            );
        app
    }

    fn send(app: &mut App, key: KeyCode, state: ButtonState, repeat: bool) {
        app.world_mut().write_message(KeyboardInput {
            key_code: key,
            logical_key: Key::Unidentified(bevy::input::keyboard::NativeKey::Unidentified),
            state,
            text: None,
            repeat,
            window: Entity::PLACEHOLDER,
        });
        app.update();
    }

    fn press(app: &mut App, key: KeyCode) {
        send(app, key, ButtonState::Pressed, false);
    }

    fn release(app: &mut App, key: KeyCode) {
        send(app, key, ButtonState::Released, false);
    }

    fn fired(app: &mut App) -> Vec<DebugAction> {
        std::mem::take(&mut app.world_mut().resource_mut::<Fired>().0)
    }

    fn keys(app: &App) -> &ButtonInput<KeyCode> {
        app.world().resource::<ButtonInput<KeyCode>>()
    }

    /// What the focused widget is given, after the chords.
    #[derive(Resource, Default)]
    struct Typed(Vec<Key>);

    /// In a text field, F3+R typed an R.
    #[test]
    fn a_chord_types_nothing() {
        let mut app = app();
        app.init_resource::<Typed>().add_systems(
            Update,
            |mut presses: MessageReader<'_, '_, KeyboardInput>, mut typed: ResMut<'_, Typed>| {
                let presses = presses.read().filter(|press| press.state.is_pressed());
                typed
                    .0
                    .extend(presses.map(|press| press.logical_key.clone()));
            },
        );
        let r = Key::Character("r".into());
        let press_r = |app: &mut App, repeat: bool| {
            app.world_mut().write_message(KeyboardInput {
                key_code: KeyCode::KeyR,
                logical_key: Key::Character("r".into()),
                state: ButtonState::Pressed,
                text: Some("r".into()),
                repeat,
                window: Entity::PLACEHOLDER,
            });
            app.update();
            std::mem::take(&mut app.world_mut().resource_mut::<Typed>().0)
        };
        assert_eq!(press_r(&mut app, false), std::slice::from_ref(&r));
        release(&mut app, KeyCode::KeyR);
        press(&mut app, KeyCode::F3);
        app.world_mut().resource_mut::<Typed>().0.clear();
        let nothing = Key::Unidentified(NativeKey::Unidentified);
        assert_eq!(press_r(&mut app, false), std::slice::from_ref(&nothing));
        release(&mut app, KeyCode::F3);
        assert_eq!(press_r(&mut app, true), [nothing]);
        release(&mut app, KeyCode::KeyR);
        assert_eq!(press_r(&mut app, false), [r]);
    }

    #[test]
    fn a_tap_toggles_the_overlay_on_release() {
        let mut app = app();
        press(&mut app, KeyCode::F3);
        assert_eq!(fired(&mut app), [], "nothing until F3 is released");
        release(&mut app, KeyCode::F3);
        assert_eq!(fired(&mut app), [DebugAction::Overlay]);
    }

    #[test]
    fn a_chord_fires_its_action_and_is_not_a_tap() {
        let mut app = app();
        press(&mut app, KeyCode::F3);
        press(&mut app, KeyCode::KeyG);
        assert_eq!(fired(&mut app), [DebugAction::Toggle(Entry::ChunkBorders)]);
        release(&mut app, KeyCode::KeyG);
        release(&mut app, KeyCode::F3);
        assert_eq!(
            fired(&mut app),
            [],
            "the release after a chord is not a tap"
        );
    }

    #[test]
    fn a_chord_key_never_reaches_gameplay() {
        let mut app = app();
        let bound = (KeyCode::Digit1, DebugAction::Capture);
        app.world_mut()
            .resource_mut::<DebugSettings>()
            .chords
            .push(bound);
        press(&mut app, KeyCode::F3);
        press(&mut app, KeyCode::Digit1);
        assert_eq!(fired(&mut app), [DebugAction::Capture]);
        assert!(!keys(&app).just_pressed(KeyCode::Digit1));
        assert!(!keys(&app).pressed(KeyCode::Digit1));

        // Still hidden while held after F3 goes up, and its release is not reported.
        release(&mut app, KeyCode::F3);
        app.update();
        assert!(!keys(&app).pressed(KeyCode::Digit1));
        release(&mut app, KeyCode::Digit1);
        assert!(!keys(&app).just_released(KeyCode::Digit1));

        // The next plain press is gameplay's again.
        press(&mut app, KeyCode::Digit1);
        assert!(keys(&app).just_pressed(KeyCode::Digit1));
        assert_eq!(fired(&mut app), []);
    }

    #[test]
    fn unbound_keys_are_swallowed_too_and_held_keys_are_kept() {
        let mut app = app();
        press(&mut app, KeyCode::KeyW);
        press(&mut app, KeyCode::F3);
        // An OS repeat of the key held before F3 keeps it pressed.
        send(&mut app, KeyCode::KeyW, ButtonState::Pressed, true);
        assert!(keys(&app).pressed(KeyCode::KeyW), "walking continues");

        press(&mut app, KeyCode::KeyK);
        assert!(!keys(&app).pressed(KeyCode::KeyK));
        release(&mut app, KeyCode::F3);
        assert_eq!(fired(&mut app), [], "an unbound chord is still not a tap");
    }

    /// F4 (free camera) is a plain key: without F3 it reaches `free_camera::toggle`.
    #[test]
    fn keys_without_f3_are_left_to_gameplay() {
        let mut app = app();
        press(&mut app, KeyCode::F4);
        assert!(keys(&app).just_pressed(KeyCode::F4));
        assert_eq!(fired(&mut app), []);
    }

    #[test]
    fn key_repeat_does_not_fire_again() {
        let mut app = app();
        press(&mut app, KeyCode::F3);
        press(&mut app, KeyCode::KeyB);
        send(&mut app, KeyCode::KeyB, ButtonState::Pressed, true);
        send(&mut app, KeyCode::KeyB, ButtonState::Pressed, true);
        assert_eq!(
            fired(&mut app),
            [DebugAction::Toggle(Entry::CollisionBoxes)]
        );
        assert!(!keys(&app).pressed(KeyCode::KeyB), "repeats stay swallowed");
    }

    #[test]
    fn keys_are_labelled_by_their_physical_position() {
        assert_eq!(key_label(KeyCode::Digit4), "4");
        assert_eq!(key_label(KeyCode::KeyG), "G");
        assert_eq!(key_label(KeyCode::F4), "F4");
    }
}
