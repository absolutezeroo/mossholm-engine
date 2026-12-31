//! The game's own actions, their names and their default keys ([`ACTIONS`]); with
//! the packs' ([`ActionList`]).

use bevy::prelude::{GamepadButton, KeyCode, MouseButton, Resource};

use super::Device;
use super::trigger::{StickWay, Trigger};

pub const FORWARD: &str = "mossholm.forward";
pub const BACK: &str = "mossholm.back";
pub const LEFT: &str = "mossholm.left";
pub const RIGHT: &str = "mossholm.right";
pub const JUMP: &str = "mossholm.jump";
pub const SPRINT: &str = "mossholm.sprint";
pub const SNEAK: &str = "mossholm.sneak";
pub const BREAK: &str = "mossholm.break";
pub const USE: &str = "mossholm.use";
pub const NEXT_BLOCK: &str = "mossholm.next_block";
pub const PREVIOUS_BLOCK: &str = "mossholm.previous_block";
pub const VIEW: &str = "mossholm.view";
pub const CONSOLE: &str = "mossholm.console";
/// Shows the emotes while it is held.
pub const EMOTES: &str = "mossholm.emotes";
pub const INVENTORY: &str = "mossholm.inventory";
/// Throws one of what is in hand, all of it while sneaking.
pub const THROW: &str = "mossholm.throw";
/// Takes the item of the block aimed at in hand.
pub const PICK_BLOCK: &str = "mossholm.pick_block";
/// The first nine places of the block bar.
pub const SLOTS: [&str; 9] = [
    "mossholm.slot_1",
    "mossholm.slot_2",
    "mossholm.slot_3",
    "mossholm.slot_4",
    "mossholm.slot_5",
    "mossholm.slot_6",
    "mossholm.slot_7",
    "mossholm.slot_8",
    "mossholm.slot_9",
];

/// One action: its name in `client.ron`, its default keys (physical ones: `KeyW` is the key
/// labelled Z on an AZERTY keyboard).
#[derive(Clone, Copy, Debug)]
pub struct ActionMeta {
    pub name: &'static str,
    pub defaults: &'static [Trigger],
    /// Its default buttons of a controller.
    pub pads: &'static [Trigger],
    /// The name of the pack that declares it; empty for the game's own.
    pub pack: &'static str,
}

impl ActionMeta {
    pub fn defaults_on(&self, device: Device) -> &'static [Trigger] {
        match device {
            Device::Keys => self.defaults,
            Device::Pad => self.pads,
        }
    }

    /// The key of its label in the language files (ADR 0073): `my_mod.wave` is
    /// `my_mod.action.wave`.
    pub fn text_key(&self) -> String {
        let (pack, name) = self.name.split_once('.').unwrap_or(("", self.name));
        format!("{pack}.action.{name}")
    }
}

/// Every action, the game's then the packs' (`settings::packs`), in the order the options list
/// them.
#[derive(Resource, Clone, Debug)]
pub struct ActionList(pub Vec<ActionMeta>);

impl ActionList {
    pub fn with_packs(packs: &[ActionMeta]) -> Self {
        Self([ACTIONS, packs].concat())
    }
}

impl Default for ActionList {
    fn default() -> Self {
        Self::with_packs(&[])
    }
}

const fn action(
    name: &'static str,
    defaults: &'static [Trigger],
    pads: &'static [Trigger],
) -> ActionMeta {
    ActionMeta {
        name,
        defaults,
        pads,
        pack: "",
    }
}

/// The game's own actions, in the order the options list them.
pub const ACTIONS: &[ActionMeta] = &[
    action(
        FORWARD,
        &[Trigger::Key(KeyCode::KeyW)],
        &[Trigger::Stick(StickWay::Up)],
    ),
    action(
        BACK,
        &[Trigger::Key(KeyCode::KeyS)],
        &[Trigger::Stick(StickWay::Down)],
    ),
    action(
        LEFT,
        &[Trigger::Key(KeyCode::KeyA)],
        &[Trigger::Stick(StickWay::Left)],
    ),
    action(
        RIGHT,
        &[Trigger::Key(KeyCode::KeyD)],
        &[Trigger::Stick(StickWay::Right)],
    ),
    action(
        JUMP,
        &[Trigger::Key(KeyCode::Space)],
        &[Trigger::Pad(GamepadButton::South)],
    ),
    action(
        SPRINT,
        &[Trigger::Key(KeyCode::ShiftLeft)],
        &[Trigger::Pad(GamepadButton::LeftThumb)],
    ),
    action(
        SNEAK,
        &[Trigger::Key(KeyCode::ControlLeft)],
        &[Trigger::Pad(GamepadButton::East)],
    ),
    action(
        BREAK,
        &[Trigger::Mouse(MouseButton::Left)],
        &[Trigger::Pad(GamepadButton::RightTrigger2)],
    ),
    action(
        USE,
        &[Trigger::Mouse(MouseButton::Right)],
        &[Trigger::Pad(GamepadButton::LeftTrigger2)],
    ),
    action(
        NEXT_BLOCK,
        &[Trigger::Key(KeyCode::KeyE)],
        &[
            Trigger::Pad(GamepadButton::RightTrigger),
            Trigger::Pad(GamepadButton::DPadRight),
        ],
    ),
    action(
        PREVIOUS_BLOCK,
        &[Trigger::Key(KeyCode::KeyQ)],
        &[
            Trigger::Pad(GamepadButton::LeftTrigger),
            Trigger::Pad(GamepadButton::DPadLeft),
        ],
    ),
    action(SLOTS[0], &[Trigger::Key(KeyCode::Digit1)], &[]),
    action(SLOTS[1], &[Trigger::Key(KeyCode::Digit2)], &[]),
    action(SLOTS[2], &[Trigger::Key(KeyCode::Digit3)], &[]),
    action(SLOTS[3], &[Trigger::Key(KeyCode::Digit4)], &[]),
    action(SLOTS[4], &[Trigger::Key(KeyCode::Digit5)], &[]),
    action(SLOTS[5], &[Trigger::Key(KeyCode::Digit6)], &[]),
    action(SLOTS[6], &[Trigger::Key(KeyCode::Digit7)], &[]),
    action(SLOTS[7], &[Trigger::Key(KeyCode::Digit8)], &[]),
    action(SLOTS[8], &[Trigger::Key(KeyCode::Digit9)], &[]),
    action(
        VIEW,
        &[Trigger::Key(KeyCode::F5)],
        &[Trigger::Pad(GamepadButton::DPadUp)],
    ),
    action(CONSOLE, &[Trigger::Key(KeyCode::KeyT)], &[]),
    action(EMOTES, &[Trigger::Key(KeyCode::KeyB)], &[]),
    action(
        INVENTORY,
        &[Trigger::Key(KeyCode::KeyI)],
        &[Trigger::Pad(GamepadButton::North)],
    ),
    action(
        THROW,
        &[Trigger::Key(KeyCode::KeyG)],
        &[Trigger::Pad(GamepadButton::DPadDown)],
    ),
    action(
        PICK_BLOCK,
        &[Trigger::Mouse(MouseButton::Middle)],
        &[Trigger::Pad(GamepadButton::West)],
    ),
];
