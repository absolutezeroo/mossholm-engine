//! `game/key`: presses physical keys as if typed, for repro steps and chords. Parameters:
//! `key: "KeyW"` or `keys: ["F3", "KeyG"]` (Bevy `KeyCode` names: `KeyA`..`KeyZ`, `Digit0`..,
//! `F1`.., `Space`, `ShiftLeft`, `Escape`...), and how long they stay down: either `frames`
//! (default 1) or `duration_ms`. The keys go down in the listed order, one per frame, stay
//! down `frames` frames (or `duration_ms` of real time) after the last one, then are released
//! together (in reverse order). So `keys: ["F3", "KeyG"]` is the F3+G chord, and
//! `key: "KeyW", frames: 60` walks forward for about a second.
//!
//! Movement advances per 30 Hz simulation tick, not per frame: a hold of N frames covers
//! fewer ticks on a faster build, so two builds would not move the same distance.
//! `duration_ms` holds for the same real time, hence about the same ticks, whatever the frame
//! rate (to a frame: the release comes at the first frame past the duration). Benchmarks
//! (`cargo xtask fly-bench`) use it.
//!
//! Injected as `KeyboardInput` messages before Bevy's input systems, so they go through the
//! same path as the keyboard: the F3 chord reader, `ButtonInput<KeyCode>`, the player input.
//! Physical keys: on AZERTY, `KeyW` is the key labelled Z. The mouse buttons are named
//! `MouseLeft`, `MouseRight` and `MouseMiddle`, injected as `MouseButtonInput` the same way
//! (breaking and placing blocks as a click does; the first click of a session may only grab
//! the cursor).

use std::time::Duration;

use bevy::{
    input::{
        ButtonState, InputSystems,
        keyboard::{Key, KeyboardInput, NativeKey},
        mouse::MouseButtonInput,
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
    pub duration_ms: Option<u32>,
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
    #[error("`duration_ms` must be within 1..={0}")]
    Duration(u32),
    #[error("give either `frames` or `duration_ms`, not both")]
    FramesAndDuration,
    #[error("{0} key requests are already playing; retry later")]
    Busy(usize),
}

impl From<KeyError> for BrpError {
    fn from(error: KeyError) -> Self {
        invalid_params(error)
    }
}

/// How long the keys of a batch stay down after the last one is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Frames(u32),
    /// Real time (`Time<Real>`): released at the first frame at least this long after the
    /// last press.
    Duration(Duration),
}

/// Keys of one request being played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBatch {
    pub keys: Vec<Press>,
    pub hold: Hold,
    /// Frames played so far.
    pub age: u32,
    /// `Time<Real>::elapsed` when the last key went down.
    pub last_press: Option<Duration>,
}

impl KeyBatch {
    /// Whether this frame (at real time `now`) releases the keys.
    fn releases(&self, now: Duration) -> bool {
        match self.hold {
            Hold::Frames(frames) => self.age == release_age(self.keys.len(), frames),
            Hold::Duration(duration) => self
                .last_press
                .is_some_and(|pressed| now.saturating_sub(pressed) >= duration),
        }
    }
}

/// Requests being played, oldest first.
#[derive(Resource, Default, Debug)]
pub struct KeyInjections(pub Vec<KeyBatch>);

/// One key or mouse button of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Key(KeyCode),
    Mouse(MouseButton),
}

/// A key from its `KeyCode` variant name (`"KeyW"`), through reflection: `KeyCode` has no
/// serde impl without the `bevy/serialize` feature. Only unit variants (not `Unidentified`).
/// `MouseLeft`, `MouseRight` and `MouseMiddle` are the mouse buttons.
pub fn parse_key(name: &str) -> Option<Press> {
    match name {
        "MouseLeft" => Some(Press::Mouse(MouseButton::Left)),
        "MouseRight" => Some(Press::Mouse(MouseButton::Right)),
        "MouseMiddle" => Some(Press::Mouse(MouseButton::Middle)),
        _ => KeyCode::from_reflect(&DynamicEnum::new(name, DynamicVariant::Unit)).map(Press::Key),
    }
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
    let hold = match (params.frames, params.duration_ms) {
        (Some(_), Some(_)) => return Err(KeyError::FramesAndDuration),
        (frames, None) => {
            let frames = frames.unwrap_or(1);
            if frames == 0 || frames > settings.max_key_frames {
                return Err(KeyError::Frames(settings.max_key_frames));
            }
            Hold::Frames(frames)
        }
        (None, Some(ms)) => {
            if ms == 0 || ms > settings.max_key_duration_ms {
                return Err(KeyError::Duration(settings.max_key_duration_ms));
            }
            Hold::Duration(Duration::from_millis(u64::from(ms)))
        }
    };
    Ok(KeyBatch {
        keys,
        hold,
        age: 0,
        last_press: None,
    })
}

/// One of the two fields, like the request.
#[derive(Serialize, Debug)]
struct Answer {
    /// Frames until the keys are released.
    #[serde(skip_serializing_if = "Option::is_none")]
    frames: Option<u32>,
    /// Real time the keys stay down after the last press (released at the first frame past
    /// it).
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u32>,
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
    let answer = match batch.hold {
        Hold::Frames(frames) => Answer {
            frames: Some(release_age(batch.keys.len(), frames).saturating_add(1)),
            duration_ms: None,
        },
        Hold::Duration(_) => Answer {
            frames: None,
            duration_ms: params.duration_ms,
        },
    };
    injections.0.push(batch);
    to_result(&answer)
}

/// The age at which a batch of `keys` keys held `frames` frames releases them.
fn release_age(keys: usize, frames: u32) -> u32 {
    let presses = u32::try_from(keys).unwrap_or(u32::MAX);
    presses.saturating_sub(1).saturating_add(frames)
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
    time: Res<'_, Time<Real>>,
    windows: Query<'_, '_, Entity, With<PrimaryWindow>>,
    mut keyboard: MessageWriter<'_, KeyboardInput>,
    mut mouse: MessageWriter<'_, MouseButtonInput>,
) {
    if injections.0.is_empty() {
        return;
    }
    let now = time.elapsed();
    let window = windows.single().unwrap_or(Entity::PLACEHOLDER);
    injections.0.retain_mut(|batch| {
        let age = usize::try_from(batch.age).unwrap_or(usize::MAX);
        let mut send = |press: Press, state: ButtonState| match press {
            Press::Key(key) => {
                keyboard.write(keyboard_input(key, state, window));
            }
            Press::Mouse(button) => {
                mouse.write(MouseButtonInput {
                    button,
                    state,
                    window,
                });
            }
        };
        if let Some(&key) = batch.keys.get(age) {
            send(key, ButtonState::Pressed);
            if age + 1 == batch.keys.len() {
                batch.last_press = Some(now);
            }
        }
        if batch.releases(now) {
            for &key in batch.keys.iter().rev() {
                send(key, ButtonState::Released);
            }
            return false;
        }
        batch.age = batch.age.saturating_add(1);
        true
    });
}

#[cfg(test)]
mod tests {
    use bevy::input::keyboard::{KeyboardFocusLost, keyboard_input_system};
    use bevy::input::mouse::mouse_button_input_system;
    use bevy::time::TimeUpdateStrategy;
    use serde_json::json;

    use super::*;
    use crate::debug::{DebugAction, DebugSettings, chord};

    #[test]
    fn key_names_are_bevy_keycode_variants() {
        assert_eq!(parse_key("KeyW"), Some(Press::Key(KeyCode::KeyW)));
        assert_eq!(parse_key("F3"), Some(Press::Key(KeyCode::F3)));
        assert_eq!(parse_key("Digit1"), Some(Press::Key(KeyCode::Digit1)));
        assert_eq!(parse_key("ShiftLeft"), Some(Press::Key(KeyCode::ShiftLeft)));
        assert_eq!(
            parse_key("MouseRight"),
            Some(Press::Mouse(MouseButton::Right))
        );
        assert_eq!(
            parse_key("MouseLeft"),
            Some(Press::Mouse(MouseButton::Left))
        );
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
            (
                json!({"key": "KeyW", "duration_ms": 0}),
                KeyError::Duration(60_000),
            ),
            (
                json!({"key": "KeyW", "duration_ms": 60_001}),
                KeyError::Duration(60_000),
            ),
            (
                json!({"key": "KeyW", "frames": 2, "duration_ms": 100}),
                KeyError::FramesAndDuration,
            ),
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
                keys: vec![Press::Key(KeyCode::F3), Press::Key(KeyCode::KeyG)],
                hold: Hold::Frames(3),
                age: 0,
                last_press: None,
            })
        );
        assert_eq!(
            batch(&params(json!({"key": "KeyW"})), &settings).map(|b| b.hold),
            Ok(Hold::Frames(1))
        );
        assert_eq!(
            batch(
                &params(json!({"keys": ["ShiftLeft", "KeyW"], "duration_ms": 60_000})),
                &settings
            )
            .map(|b| b.hold),
            Ok(Hold::Duration(Duration::from_secs(60)))
        );
        // A negative or fractional duration is not a `u32`.
        for bad in [json!(-1), json!(1.5)] {
            assert!(
                serde_json::from_value::<Params>(json!({"key": "KeyW", "duration_ms": bad}))
                    .is_err()
            );
        }
    }

    #[derive(Resource, Default)]
    struct Fired(Vec<DebugAction>);

    /// Bevy's keyboard input system, the F3 chord reader and the injector.
    pub(super) fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<KeyboardInput>()
            .add_message::<MouseButtonInput>()
            .add_message::<KeyboardFocusLost>()
            .add_message::<DebugAction>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<Key>>()
            .init_resource::<DebugSettings>()
            .init_resource::<RemoteSettings>()
            .init_resource::<Fired>()
            .add_plugins(chord::plugin)
            .add_systems(
                PreUpdate,
                (keyboard_input_system, mouse_button_input_system).in_set(InputSystems),
            )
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

    pub(super) fn request(app: &mut App, params: Value) -> BrpResult {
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

    /// Frames during which `key` reads as pressed, playing `params` at a fixed frame time.
    fn pressed_frames(params: Value, frame: Duration, key: KeyCode) -> Vec<bool> {
        let mut app = app();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(frame));
        let answer = request(&mut app, params).unwrap();
        assert!(answer.get("frames").is_none(), "{answer}");
        let mut pressed = Vec::new();
        for _ in 0..12 {
            app.update();
            pressed.push(app.world().resource::<ButtonInput<KeyCode>>().pressed(key));
        }
        assert!(app.world().resource::<KeyInjections>().0.is_empty());
        pressed
    }

    #[test]
    fn a_duration_holds_the_same_real_time_whatever_the_frame_rate() {
        let params = json!({"key": "KeyW", "duration_ms": 30});
        // Pressed at 0 ms (the first frame), released at the first frame at 30 ms or later.
        let at_100_fps = pressed_frames(params.clone(), Duration::from_millis(10), KeyCode::KeyW);
        assert_eq!(
            at_100_fps.iter().filter(|&&p| p).count(),
            3,
            "{at_100_fps:?}"
        );
        let at_200_fps = pressed_frames(params, Duration::from_millis(5), KeyCode::KeyW);
        assert_eq!(
            at_200_fps.iter().filter(|&&p| p).count(),
            6,
            "{at_200_fps:?}"
        );
        // Held from the first frame, then released for good.
        assert!(at_200_fps[..6].iter().all(|&p| p) && !at_200_fps[6..].iter().any(|&p| p));
    }

    #[test]
    fn a_duration_starts_after_the_last_key_of_a_chord() {
        let params = json!({"keys": ["ShiftLeft", "KeyW"], "duration_ms": 20});
        // Shift goes down at frame 0, W at frame 1 (10 ms); both are released at 30 ms.
        let shift = pressed_frames(
            params.clone(),
            Duration::from_millis(10),
            KeyCode::ShiftLeft,
        );
        let w = pressed_frames(params, Duration::from_millis(10), KeyCode::KeyW);
        assert_eq!(&shift[..4], [true, true, true, false]);
        assert_eq!(&w[..4], [false, true, true, false]);
    }

    #[test]
    fn a_duration_answer_echoes_it() {
        let mut app = app();
        assert_eq!(
            request(&mut app, json!({"key": "Space", "duration_ms": 1500})).unwrap(),
            json!({"duration_ms": 1500})
        );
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

#[cfg(test)]
mod mouse_tests {
    use serde_json::json;

    use super::tests::{app, request};
    use super::*;

    /// A mouse button goes down and up through `ButtonInput<MouseButton>`, as a click does
    /// (placing a block in a scripted check of the real game).
    #[test]
    fn a_mouse_button_is_pressed_then_released() {
        let mut app = app();
        request(&mut app, json!({"key": "MouseRight", "frames": 2})).unwrap();
        let mut pressed = Vec::new();
        for _ in 0..4 {
            app.update();
            pressed.push(
                app.world()
                    .resource::<ButtonInput<MouseButton>>()
                    .pressed(MouseButton::Right),
            );
        }
        assert_eq!(pressed, [true, true, false, false]);
    }
}
