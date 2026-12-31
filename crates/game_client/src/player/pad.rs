//! A controller (`docs/specs/keys-and-pads.md`). In the game its buttons trigger the player's actions (`crate::input`) and
//! its right stick is a mouse that moves ([`look`]). In the interface it presses the interface's keys ([`press_keys`]): every
//! menu, list, field and slot is used by it as from the keyboard, with no code of its own.
//!
//! A button counts where it went down: what opened a screen does nothing in it, and what closed one is taken away from the
//! game until it is pressed again. Several controllers are one.

use std::time::Duration;

use bevy::input::ButtonState;
use bevy::input::InputSystems;
use bevy::input::gamepad::GamepadButton as Button;
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::time::Real;
use bevy::window::PrimaryWindow;
use bevy_enhanced_input::EnhancedInputSystems;

use super::input_gate::PlayerControls;
use crate::ClientPhase;
use crate::input::pad::{PadAsked, PadSettings};
use crate::input::trigger::PAUSES;

/// The key that `button` presses in the interface, and whether with Shift.
fn key_of(button: Button) -> Option<(KeyCode, bool)> {
    Some(match button {
        Button::South => (KeyCode::Enter, false),
        // Sends a stack away, makes all.
        Button::North => (KeyCode::Enter, true),
        // Takes half, puts one.
        Button::West => (KeyCode::Space, false),
        Button::East | PAUSES => (KeyCode::Escape, false),
        Button::RightTrigger => (KeyCode::Tab, false),
        Button::LeftTrigger => (KeyCode::Tab, true),
        // Sorts, and throws one of what is in hand (`screens::keys`).
        Button::LeftThumb => (KeyCode::KeyR, false),
        Button::RightThumb => (KeyCode::Delete, false),
        _ => return None,
    })
}

/// The way a controller is pushed, as the key it holds: the cross first, then the left stick; the right one goes by
/// pages.
fn way_of(pad: &Gamepad, press: f32) -> Option<KeyCode> {
    let cross = [
        (Button::DPadUp, KeyCode::ArrowUp),
        (Button::DPadDown, KeyCode::ArrowDown),
        (Button::DPadLeft, KeyCode::ArrowLeft),
        (Button::DPadRight, KeyCode::ArrowRight),
    ];
    if let Some((_, key)) = cross.iter().find(|(button, _)| pad.pressed(*button)) {
        return Some(*key);
    }
    let stick = pad.left_stick();
    // The way it is pushed the most: a stick is never pushed quite straight.
    if stick.abs().max_element() >= press {
        return Some(match (stick.x.abs() > stick.y.abs(), stick) {
            (true, Vec2 { x, .. }) if x > 0.0 => KeyCode::ArrowRight,
            (true, _) => KeyCode::ArrowLeft,
            (false, Vec2 { y, .. }) if y > 0.0 => KeyCode::ArrowUp,
            (false, _) => KeyCode::ArrowDown,
        });
    }
    let pages = pad.right_stick().y;
    (pages.abs() >= press).then_some(if pages > 0.0 {
        KeyCode::PageUp
    } else {
        KeyCode::PageDown
    })
}

/// What a key types; none for a letter, which is pressed for where it is.
fn typed(key: KeyCode) -> Key {
    match key {
        KeyCode::Enter => Key::Enter,
        KeyCode::Escape => Key::Escape,
        KeyCode::Space => Key::Space,
        KeyCode::Tab => Key::Tab,
        KeyCode::Delete => Key::Delete,
        KeyCode::ShiftLeft => Key::Shift,
        KeyCode::ArrowUp => Key::ArrowUp,
        KeyCode::ArrowDown => Key::ArrowDown,
        KeyCode::ArrowLeft => Key::ArrowLeft,
        KeyCode::ArrowRight => Key::ArrowRight,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        _ => Key::Unidentified(NativeKey::Unidentified),
    }
}

/// What the controllers were doing at the last frame.
#[derive(Default)]
pub(super) struct Held {
    /// They pressed the interface's keys.
    in_interface: bool,
    /// One was asked for, for an action.
    asked: bool,
    /// The way held, and in how long it repeats; never one held since before the interface was there.
    way: Option<(KeyCode, Option<Duration>)>,
    /// Shift is down, for the key of the last frame.
    shift: bool,
}

/// Whether the interface has the keys: a menu, a screen, the pause, the console.
fn is_in_interface(phase: Option<&State<ClientPhase>>, controls: &PlayerControls<'_, '_>) -> bool {
    phase.is_none_or(|phase| *phase.get() != ClientPhase::InGame) || !controls.walks()
}

/// A press of `key`, told at once with its release: a held one is only told again.
#[derive(Clone, Copy)]
struct Stroke {
    key: KeyCode,
    shift: bool,
    repeat: bool,
}

/// Writes the interface's keys as the keyboard would, from what the controllers did in the frame before.
pub(super) fn press_keys(
    mut pads: Query<'_, '_, &mut Gamepad>,
    (phase, controls): (Option<Res<'_, State<ClientPhase>>>, PlayerControls<'_, '_>),
    (asked, settings): (Res<'_, PadAsked>, Res<'_, PadSettings>),
    time: Res<'_, Time<Real>>,
    windows: Query<'_, '_, Entity, With<PrimaryWindow>>,
    mut held: Local<'_, Held>,
    mut keys: MessageWriter<'_, KeyboardInput>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    // A button asked for an action is that action's, and no key.
    let now = !asked.0 && is_in_interface(phase.as_deref(), &controls);
    let before = std::mem::replace(&mut held.in_interface, now);
    let asked = std::mem::replace(&mut held.asked, asked.0) || asked.0;
    let mut strokes = Vec::new();
    for mut pad in &mut pads {
        let down: Vec<Button> = pad.get_just_pressed().copied().collect();
        for button in down {
            // What went down in the game is the game's, but for the pause.
            let ours = (now && before) || (button == PAUSES && !asked);
            let Some((key, shift)) = key_of(button).filter(|_| ours) else {
                continue;
            };
            // The game does not find it held once the interface is gone.
            pad.digital_mut().reset(button);
            pad.analog_mut().set(button, 0.0);
            // In a text these would be typed.
            let types = matches!(key, KeyCode::Space | KeyCode::KeyR | KeyCode::Delete);
            if !(types && controls.typing()) {
                strokes.push(Stroke {
                    key,
                    shift,
                    repeat: false,
                });
            }
        }
    }
    let way = (pads.iter())
        .find_map(|pad| way_of(pad, settings.stick_press))
        .filter(|_| now);
    let go = |key, repeat| Stroke {
        key,
        shift: false,
        repeat,
    };
    held.way = match (way, held.way) {
        (None, _) => None,
        // Pushed since before the interface was there: it goes on walking for nobody.
        (Some(key), _) if !before => Some((key, None)),
        (Some(key), Some((same, left))) if same == key => match left {
            Some(left) if left <= time.delta() => {
                strokes.push(go(key, true));
                Some((key, Some(Duration::from_millis(settings.repeat_every_ms))))
            }
            left => Some((key, left.map(|left| left.saturating_sub(time.delta())))),
        },
        (Some(key), _) => {
            strokes.push(go(key, false));
            Some((key, Some(Duration::from_millis(settings.repeat_after_ms))))
        }
    };

    let mut write = |key: KeyCode, state: ButtonState, repeat: bool| {
        keys.write(KeyboardInput {
            key_code: key,
            logical_key: typed(key),
            state,
            text: None,
            repeat,
            window,
        });
    };
    if std::mem::take(&mut held.shift) {
        write(KeyCode::ShiftLeft, ButtonState::Released, false);
    }
    for Stroke { key, shift, repeat } in strokes {
        if shift {
            // Until the next frame: who is told of the key asks whether Shift is down.
            write(KeyCode::ShiftLeft, ButtonState::Pressed, false);
            held.shift = true;
        }
        write(key, ButtonState::Pressed, repeat);
        write(key, ButtonState::Released, false);
    }
}

/// The right stick is a mouse that moves, in the game.
pub(super) fn look(
    pads: Query<'_, '_, &Gamepad>,
    (phase, controls): (Option<Res<'_, State<ClientPhase>>>, PlayerControls<'_, '_>),
    settings: Res<'_, PadSettings>,
    time: Res<'_, Time<Real>>,
    motion: Option<ResMut<'_, AccumulatedMouseMotion>>,
) {
    let turn: Vec2 = (pads.iter())
        .map(|pad| settings.look(pad.right_stick()))
        .sum();
    let Some(mut motion) = motion.filter(|_| turn != Vec2::ZERO) else {
        return;
    };
    if !is_in_interface(phase.as_deref(), &controls) {
        // A frame that lasted does not turn the player round.
        motion.delta += turn * time.delta_secs().min(0.1);
    }
}

pub(super) fn plugin(app: &mut App) {
    crate::input::ensure_keymap(app);
    app.add_systems(
        PreUpdate,
        (
            // The keyboard's own system reads them in this frame.
            press_keys.before(InputSystems),
            look.after(InputSystems)
                .before(PickingSystems::Hover)
                .before(EnhancedInputSystems::Prepare),
        ),
    );
}

#[cfg(test)]
mod tests;
