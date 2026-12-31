//! What a key is called on screen: what it typed when it was last pressed (the keyboard's layout
//! is known no other way without `unsafe`), else its name on a US keyboard.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::trigger::Trigger;
use crate::texts::Texts;

/// What the pressed keys typed, for this run of the game.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct KeyLabels(HashMap<KeyCode, String>);

impl KeyLabels {
    /// Remembers what `press` typed; `false` if it says nothing new.
    fn learn(&mut self, press: &KeyboardInput) -> bool {
        let Some(typed) = typed(press) else {
            return false;
        };
        self.0.insert(press.key_code, typed.clone()) != Some(typed)
    }

    pub fn of(&self, trigger: Trigger, texts: &Texts) -> String {
        match trigger {
            Trigger::Key(key) => self.0.get(&key).cloned().unwrap_or_else(|| us_name(key)),
            Trigger::Mouse(MouseButton::Left) => texts.get("mossholm.key.mouse_left"),
            Trigger::Mouse(MouseButton::Right) => texts.get("mossholm.key.mouse_right"),
            Trigger::Mouse(MouseButton::Middle) => texts.get("mossholm.key.mouse_middle"),
            Trigger::Mouse(button) => {
                texts.say("mossholm.key.mouse_other", &[&format!("{button:?}")])
            }
            // `PadLeftShoulder` is the text `mossholm.pad.left_shoulder`.
            Trigger::Pad(_) | Trigger::Stick(_) => texts.get(&pad_key(trigger)),
        }
    }
}

/// The key of the text that names a button or a stick of a controller.
pub(crate) fn pad_key(trigger: Trigger) -> String {
    let name = trigger.name();
    let name = name.strip_prefix("Pad").unwrap_or(&name);
    let mut key = "mossholm.pad".to_owned();
    for letter in name.chars() {
        if letter.is_uppercase() {
            key.push(if key.ends_with("pad") { '.' } else { '_' });
        }
        key.push(letter.to_ascii_lowercase());
    }
    key
}

/// The digit rows keep their digits: they are printed on the keys, even where they type another
/// character first.
fn typed(press: &KeyboardInput) -> Option<String> {
    let name = format!("{:?}", press.key_code);
    if press.state != ButtonState::Pressed
        || name.starts_with("Digit")
        || name.starts_with("Numpad")
    {
        return None;
    }
    match &press.logical_key {
        Key::Character(typed) if !typed.trim().is_empty() => Some(typed.to_uppercase()),
        _ => None,
    }
}

/// `KeyW` is `W`, `ShiftLeft` is `Left Shift`, `ArrowUp` is `Arrow Up`.
fn us_name(key: KeyCode) -> String {
    let name = format!("{key:?}");
    if let Some(short) = name
        .strip_prefix("Digit")
        .or_else(|| name.strip_prefix("Key"))
    {
        return short.to_owned();
    }
    for side in ["Left", "Right"] {
        if let Some(key) = name.strip_suffix(side)
            && !matches!(key, "Arrow" | "Bracket")
        {
            return format!("{side} {key}");
        }
    }
    let mut spaced = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !spaced.is_empty() {
            spaced.push(' ');
        }
        spaced.push(letter);
    }
    spaced
}

/// Runs in `PreUpdate`: the options clear the presses they take for a new key.
pub(crate) fn learn_labels(
    mut presses: MessageReader<'_, '_, KeyboardInput>,
    mut labels: ResMut<'_, KeyLabels>,
) {
    for press in presses.read() {
        if labels.bypass_change_detection().learn(press) {
            labels.set_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key_code: KeyCode, typed: &str) -> KeyboardInput {
        KeyboardInput {
            key_code,
            logical_key: Key::Character(typed.into()),
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        }
    }

    /// AZERTY: the key at W types z, the one at 1 types & but shows a 1.
    #[test]
    fn a_key_is_called_by_what_it_typed() {
        let mut labels = KeyLabels::default();
        let texts = Texts::default();
        let at_w = Trigger::Key(KeyCode::KeyW);
        assert_eq!(labels.of(at_w, &texts), "W");
        assert!(labels.learn(&press(KeyCode::KeyW, "z")));
        assert_eq!(labels.of(at_w, &texts), "Z");
        assert!(!labels.learn(&press(KeyCode::KeyW, "Z")), "nothing new");
        assert!(!labels.learn(&press(KeyCode::Digit1, "&")));
        assert_eq!(labels.of(Trigger::Key(KeyCode::Digit1), &texts), "1");
        assert!(!labels.learn(&press(KeyCode::Space, " ")));
    }

    #[test]
    fn other_keys_have_readable_names() {
        for (key, name) in [
            (KeyCode::Space, "Space"),
            (KeyCode::ShiftLeft, "Left Shift"),
            (KeyCode::ControlRight, "Right Control"),
            (KeyCode::ArrowLeft, "Arrow Left"),
            (KeyCode::F5, "F5"),
        ] {
            assert_eq!(us_name(key), name);
        }
    }
}
