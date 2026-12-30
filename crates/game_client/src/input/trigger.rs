//! A key or a mouse button, and its name in `client.ron` and in the debug channel.

use bevy::prelude::{FromReflect as _, KeyCode, MouseButton};
use bevy::reflect::enums::{DynamicEnum, DynamicVariant};
use bevy_enhanced_input::prelude::Binding;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Key(KeyCode),
    Mouse(MouseButton),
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
        if let Some((_, button)) = MOUSE_NAMES.iter().find(|(known, _)| *known == name) {
            return Some(Self::Mouse(*button));
        }
        KeyCode::from_reflect(&DynamicEnum::new(name, DynamicVariant::Unit)).map(Self::Key)
    }

    /// What [`Trigger::named`] reads back.
    pub fn name(self) -> String {
        match self {
            Self::Key(key) => format!("{key:?}"),
            Self::Mouse(button) => MOUSE_NAMES
                .iter()
                .find(|(_, known)| *known == button)
                .map_or_else(|| format!("{button:?}"), |(name, _)| (*name).to_owned()),
        }
    }
}

impl From<Trigger> for Binding {
    fn from(trigger: Trigger) -> Self {
        match trigger {
            Trigger::Key(key) => key.into(),
            Trigger::Mouse(button) => button.into(),
        }
    }
}
