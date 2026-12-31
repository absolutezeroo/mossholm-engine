//! A key, a mouse button, or a button or a stick of a controller, and its name in `client.ron` and in the debug channel.

use bevy::prelude::{FromReflect as _, GamepadAxis, GamepadButton, KeyCode, MouseButton};
use bevy::reflect::enums::{DynamicEnum, DynamicVariant};
use bevy_enhanced_input::prelude::Binding;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Key(KeyCode),
    Mouse(MouseButton),
    Pad(GamepadButton),
    Stick(StickWay),
}

/// A way of the left stick, as a key: the right one looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StickWay {
    Up,
    Down,
    Left,
    Right,
}

impl StickWay {
    /// Its axis, and whether it is where that one is over zero.
    pub fn axis(self) -> (GamepadAxis, bool) {
        match self {
            Self::Up => (GamepadAxis::LeftStickY, true),
            Self::Down => (GamepadAxis::LeftStickY, false),
            Self::Left => (GamepadAxis::LeftStickX, false),
            Self::Right => (GamepadAxis::LeftStickX, true),
        }
    }
}

/// The button of a controller no action may have: it opens and closes the pause.
pub const PAUSES: GamepadButton = GamepadButton::Start;

/// By place, as the players of every maker know them: `PadSouth` is A, or a cross.
const PAD_NAMES: [(&str, GamepadButton); 16] = [
    ("PadSouth", GamepadButton::South),
    ("PadEast", GamepadButton::East),
    ("PadNorth", GamepadButton::North),
    ("PadWest", GamepadButton::West),
    ("PadLeftShoulder", GamepadButton::LeftTrigger),
    ("PadRightShoulder", GamepadButton::RightTrigger),
    ("PadLeftTrigger", GamepadButton::LeftTrigger2),
    ("PadRightTrigger", GamepadButton::RightTrigger2),
    ("PadLeftStick", GamepadButton::LeftThumb),
    ("PadRightStick", GamepadButton::RightThumb),
    ("PadUp", GamepadButton::DPadUp),
    ("PadDown", GamepadButton::DPadDown),
    ("PadLeft", GamepadButton::DPadLeft),
    ("PadRight", GamepadButton::DPadRight),
    ("PadSelect", GamepadButton::Select),
    ("PadStart", PAUSES),
];

const STICK_NAMES: [(&str, StickWay); 4] = [
    ("StickUp", StickWay::Up),
    ("StickDown", StickWay::Down),
    ("StickLeft", StickWay::Left),
    ("StickRight", StickWay::Right),
];

fn named<T: Copy>(names: &[(&str, T)], name: &str) -> Option<T> {
    let found = names.iter().find(|(known, _)| *known == name);
    found.map(|(_, of)| *of)
}

fn name_of<T: PartialEq + std::fmt::Debug>(names: &[(&str, T)], of: &T) -> String {
    let found = names.iter().find(|(_, known)| known == of);
    found.map_or_else(|| format!("{of:?}"), |(name, _)| (*name).to_owned())
}

/// Keys no action may have: the menus' Escape, the F3 chords and the F4 camera, which would act
/// with it.
pub const RESERVED: [KeyCode; 3] = [
    KeyCode::Escape,
    KeyCode::F3,
    crate::debug_options::free_camera::TOGGLE,
];

const MOUSE_NAMES: [(&str, MouseButton); 5] = [
    ("MouseLeft", MouseButton::Left),
    ("MouseRight", MouseButton::Right),
    ("MouseMiddle", MouseButton::Middle),
    ("MouseBack", MouseButton::Back),
    ("MouseForward", MouseButton::Forward),
];

impl Trigger {
    /// A key by its `KeyCode` variant (`KeyW`, a physical position), through reflection:
    /// `KeyCode` has no serde impl without the `bevy/serialize` feature. Only unit variants
    /// (not `Unidentified`).
    pub fn named(name: &str) -> Option<Self> {
        let key =
            || KeyCode::from_reflect(&DynamicEnum::new(name, DynamicVariant::Unit)).map(Self::Key);
        named(&MOUSE_NAMES, name)
            .map(Self::Mouse)
            .or_else(|| named(&PAD_NAMES, name).map(Self::Pad))
            .or_else(|| named(&STICK_NAMES, name).map(Self::Stick))
            .or_else(key)
    }

    /// What [`Trigger::named`] reads back.
    pub fn name(self) -> String {
        match self {
            Self::Key(key) => format!("{key:?}"),
            Self::Mouse(button) => name_of(&MOUSE_NAMES, &button),
            Self::Pad(button) => name_of(&PAD_NAMES, &button),
            Self::Stick(way) => name_of(&STICK_NAMES, &way),
        }
    }

    /// All that a controller has.
    #[cfg(test)]
    pub(crate) fn of_pads() -> impl Iterator<Item = Self> {
        let buttons = PAD_NAMES.iter().map(|(_, button)| Self::Pad(*button));
        buttons.chain(STICK_NAMES.iter().map(|(_, way)| Self::Stick(*way)))
    }

    /// It is of a controller.
    pub fn is_of_pad(self) -> bool {
        matches!(self, Self::Pad(_) | Self::Stick(_))
    }
}

impl From<Trigger> for Binding {
    fn from(trigger: Trigger) -> Self {
        match trigger {
            Trigger::Key(key) => key.into(),
            Trigger::Mouse(button) => button.into(),
            Trigger::Pad(button) => button.into(),
            Trigger::Stick(way) => way.axis().0.into(),
        }
    }
}
