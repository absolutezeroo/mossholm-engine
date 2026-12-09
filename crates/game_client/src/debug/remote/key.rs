//! `game/key`: presses physical keys as if typed, for repro steps and chords. Parameters:
//! `key: "KeyW"` or `keys: ["F3", "KeyG"]` (Bevy `KeyCode` names: `KeyA`..`KeyZ`, `Digit0`..,
//! `F1`.., `Space`, `ShiftLeft`, `Escape`...), and `frames` (default 1). The keys go down in
//! the listed order, one per frame, stay down `frames` frames after the last one, then are
//! released together (in reverse order). So `keys: ["F3", "KeyG"]` is the F3+G chord, and
//! `key: "KeyW", frames: 60` walks forward for about a second.
//!
//! Injected as `KeyboardInput` messages before Bevy's input systems, so they go through the
//! same path as the keyboard: the F3 chord reader, `ButtonInput<KeyCode>`, the player input.
//! Physical keys: on AZERTY, `KeyW` is the key labelled Z.

use bevy::{
    input::{
        ButtonState, InputSystems,
        keyboard::{Key, KeyboardInput, NativeKey},
    },
    prelude::*,
    reflect::{
        FromReflect,
        enums::{DynamicEnum, DynamicVariant},
    },
    window::PrimaryWindow,
};
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{RemoteSettings, add_method, invalid_params, parse_params, to_result};

pub const METHOD: &str = "game/key";

pub fn plugin(app: &mut App) {
    app.init_resource::<KeyInjections>()
        .add_systems(PreUpdate, inject_keys.before(InputSystems));
    add_method(app, METHOD, key);
}

#[derive(Deserialize, Debug, Default, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub key: Option<String>,
    pub keys: Option<Vec<String>>,
    pub frames: Option<u32>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    #[error("give either `key` or `keys`")]
    KeyOrKeys,
    #[error("`keys` must hold 1 to {0} keys")]
    KeyCount(usize),
    #[error("unknown key `{0}` (use Bevy `KeyCode` names: KeyW, Digit1, F3, Space, ShiftLeft...)")]
    UnknownKey(String),
    #[error("`keys` lists `{0}` twice")]
    Duplicate(String),
    #[error("`frames` must be within 1..={0}")]
    Frames(u32),
    #[error("{0} key requests are already playing; retry later")]
    Busy(usize),
}

impl From<KeyError> for BrpError {
    fn from(error: KeyError) -> Self {
        invalid_params(error)
    }
}

/// Keys of one request being played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBatch {
    pub keys: Vec<KeyCode>,
    /// Frames the keys stay down after the last press.
    pub hold: u32,
    /// Frames played so far.
    pub age: u32,
}

/// Requests being played, oldest first.
#[derive(Resource, Default, Debug)]
pub struct KeyInjections(pub Vec<KeyBatch>);

/// A `KeyCode` from its variant name (`"KeyW"`), through reflection: `KeyCode` has no serde
/// impl without the `bevy/serialize` feature. Only unit variants (not `Unidentified`).
pub fn parse_key(name: &str) -> Option<KeyCode> {
    KeyCode::from_reflect(&DynamicEnum::new(name, DynamicVariant::Unit))
}

/// Checks `params` into a batch.
pub fn batch(params: &Params, settings: &RemoteSettings) -> Result<KeyBatch, KeyError> {
    let names: Vec<&str> = match (&params.key, &params.keys) {
        (Some(key), None) => vec![key.as_str()],
        (None, Some(keys)) => keys.iter().map(String::as_str).collect(),
        _ => return Err(KeyError::KeyOrKeys),
    };
    if names.is_empty() || names.len() > settings.max_keys_per_request {
        return Err(KeyError::KeyCount(settings.max_keys_per_request));
    }
    let mut keys = Vec::with_capacity(names.len());
    for name in names {
        let key = parse_key(name).ok_or_else(|| KeyError::UnknownKey(name.to_owned()))?;
        if keys.contains(&key) {
            return Err(KeyError::Duplicate(name.to_owned()));
        }
        keys.push(key);
    }
    let hold = params.frames.unwrap_or(1);
    if hold == 0 || hold > settings.max_key_frames {
        return Err(KeyError::Frames(settings.max_key_frames));
    }
    Ok(KeyBatch { keys, hold, age: 0 })
}

#[derive(Serialize, Debug)]
struct Answer {
    /// Frames until the keys are released.
    frames: u32,
}

fn key(
    In(params): In<Option<Value>>,
    settings: Res<'_, RemoteSettings>,
    mut injections: ResMut<'_, KeyInjections>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let batch = batch(&params, &settings)?;
    if injections.0.len() >= settings.max_key_batches {
        return Err(KeyError::Busy(injections.0.len()).into());
    }
    let frames = release_age(&batch) + 1;
    injections.0.push(batch);
    to_result(&Answer { frames })
}

/// The age at which a batch releases its keys.
fn release_age(batch: &KeyBatch) -> u32 {
    let presses = u32::try_from(batch.keys.len()).unwrap_or(u32::MAX);
    presses.saturating_sub(1).saturating_add(batch.hold)
}

fn keyboard_input(key_code: KeyCode, state: ButtonState, window: Entity) -> KeyboardInput {
    KeyboardInput {
        key_code,
        logical_key: Key::Unidentified(NativeKey::Unidentified),
        state,
        text: None,
        repeat: false,
        window,
    }
}

/// Plays one frame of every batch: the next press, or the release.
fn inject_keys(
    mut injections: ResMut<'_, KeyInjections>,
    windows: Query<'_, '_, Entity, With<PrimaryWindow>>,
    mut input: MessageWriter<'_, KeyboardInput>,
) {
    if injections.0.is_empty() {
        return;
    }
    let window = windows.single().unwrap_or(Entity::PLACEHOLDER);
    injections.0.retain_mut(|batch| {
        if let Some(&key) = usize::try_from(batch.age)
            .ok()
            .and_then(|age| batch.keys.get(age))
        {
            input.write(keyboard_input(key, ButtonState::Pressed, window));
        }
        if batch.age == release_age(batch) {
            for &key in batch.keys.iter().rev() {
                input.write(keyboard_input(key, ButtonState::Released, window));
            }
            return false;
        }
        batch.age += 1;
        true
    });
}

#[cfg(test)]
mod tests {
    use bevy::input::keyboard::{KeyboardFocusLost, keyboard_input_system};
    use serde_json::json;

    use super::*;
    use crate::debug::{DebugAction, DebugSettings, chord};

    #[test]
    fn key_names_are_bevy_keycode_variants() {
        assert_eq!(parse_key("KeyW"), Some(KeyCode::KeyW));
        assert_eq!(parse_key("F3"), Some(KeyCode::F3));
        assert_eq!(parse_key("Digit1"), Some(KeyCode::Digit1));
        assert_eq!(parse_key("ShiftLeft"), Some(KeyCode::ShiftLeft));
        assert_eq!(parse_key("w"), None);
        assert_eq!(parse_key("Unidentified"), None);
        assert_eq!(parse_key(""), None);
    }

    #[test]
    fn bad_parameters_are_typed_errors() {
        let settings = RemoteSettings::default();
        let params = |value: Value| serde_json::from_value::<Params>(value).unwrap();
        for (value, expected) in [
            (json!({}), KeyError::KeyOrKeys),
            (
                json!({"key": "KeyW", "keys": ["KeyA"]}),
                KeyError::KeyOrKeys,
            ),
            (json!({"keys": []}), KeyError::KeyCount(4)),
            (
                json!({"keys": ["KeyA", "KeyB", "KeyC", "KeyD", "KeyE"]}),
                KeyError::KeyCount(4),
            ),
            (
                json!({"key": "Kew"}),
                KeyError::UnknownKey("Kew".to_owned()),
            ),
            (
                json!({"keys": ["F3", "F3"]}),
                KeyError::Duplicate("F3".to_owned()),
            ),
            (json!({"key": "KeyW", "frames": 0}), KeyError::Frames(600)),
            (json!({"key": "KeyW", "frames": 601}), KeyError::Frames(600)),
        ] {
            assert_eq!(
                batch(&params(value.clone()), &settings),
                Err(expected),
                "{value}"
            );
        }
        assert_eq!(
            batch(
                &params(json!({"keys": ["F3", "KeyG"], "frames": 3})),
                &settings
            ),
            Ok(KeyBatch {
                keys: vec![KeyCode::F3, KeyCode::KeyG],
                hold: 3,
                age: 0
            })
        );
    }

    #[derive(Resource, Default)]
    struct Fired(Vec<DebugAction>);

    /// Bevy's keyboard input system, the F3 chord reader and the injector.
    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<KeyboardInput>()
            .add_message::<KeyboardFocusLost>()
            .add_message::<DebugAction>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<Key>>()
            .init_resource::<DebugSettings>()
            .init_resource::<RemoteSettings>()
            .init_resource::<Fired>()
            .add_plugins(chord::plugin)
            .add_systems(PreUpdate, keyboard_input_system.in_set(InputSystems))
            .add_systems(
                Update,
                |mut actions: MessageReader<'_, '_, DebugAction>, mut fired: ResMut<'_, Fired>| {
                    fired.0.extend(actions.read().copied());
                },
            );
        // The plugin minus `add_method`: the handler alone, without bevy_remote's table.
        app.init_resource::<KeyInjections>()
            .add_systems(PreUpdate, inject_keys.before(InputSystems));
        let id = app.world_mut().register_system(key);
        app.insert_resource(KeyHandler(id));
        app
    }

    #[derive(Resource)]
    struct KeyHandler(bevy::ecs::system::SystemId<In<Option<Value>>, BrpResult>);

    fn request(app: &mut App, params: Value) -> BrpResult {
        let id = app.world().resource::<KeyHandler>().0;
        app.world_mut().run_system_with(id, Some(params)).unwrap()
    }

    #[test]
    fn a_held_key_is_pressed_for_the_requested_frames() {
        let mut app = app();
        assert_eq!(
            request(&mut app, json!({"key": "KeyW", "frames": 3})).unwrap(),
            json!({"frames": 4})
        );
        let mut pressed = Vec::new();
        for _ in 0..5 {
            app.update();
            pressed.push(
                app.world()
                    .resource::<ButtonInput<KeyCode>>()
                    .pressed(KeyCode::KeyW),
            );
        }
        assert_eq!(pressed, [true, true, true, false, false]);
        assert!(app.world().resource::<KeyInjections>().0.is_empty());
    }

    #[test]
    fn two_keys_make_an_f3_chord() {
        let mut app = app();
        request(&mut app, json!({"keys": ["F3", "KeyG"]})).unwrap();
        for _ in 0..4 {
            app.update();
        }
        // The chord fires, and its release is not an overlay tap.
        assert_eq!(
            app.world().resource::<Fired>().0,
            [DebugAction::ChunkBorders]
        );
        let keys = app.world().resource::<ButtonInput<KeyCode>>();
        assert!(!keys.pressed(KeyCode::F3) && !keys.pressed(KeyCode::KeyG));
    }

    #[test]
    fn concurrent_requests_are_bounded() {
        let mut app = app();
        let max = app.world().resource::<RemoteSettings>().max_key_batches;
        for _ in 0..max {
            request(&mut app, json!({"key": "KeyW", "frames": 10})).unwrap();
        }
        let error = request(&mut app, json!({"key": "KeyW"})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
    }
}
