//! The game's own actions, their names and what the options say of them ([`ACTIONS`]); with
//! the packs' ([`ActionList`]).

use bevy::prelude::{KeyCode, MouseButton, Resource};

use super::trigger::Trigger;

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

/// One action: its name in `client.ron`, its label, its default keys (physical ones: `KeyW` is
/// the key labelled Z on an AZERTY keyboard).
#[derive(Clone, Copy, Debug)]
pub struct ActionMeta {
    pub name: &'static str,
    pub label: &'static str,
    pub defaults: &'static [Trigger],
    /// The name of the pack that declares it; empty for the game's own.
    pub pack: &'static str,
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
    label: &'static str,
    defaults: &'static [Trigger],
) -> ActionMeta {
    ActionMeta {
        name,
        label,
        defaults,
        pack: "",
    }
}

/// The game's own actions, in the order the options list them.
pub const ACTIONS: &[ActionMeta] = &[
    action(FORWARD, "Walk forward", &[Trigger::Key(KeyCode::KeyW)]),
    action(BACK, "Walk backward", &[Trigger::Key(KeyCode::KeyS)]),
    action(LEFT, "Walk left", &[Trigger::Key(KeyCode::KeyA)]),
    action(RIGHT, "Walk right", &[Trigger::Key(KeyCode::KeyD)]),
    action(JUMP, "Jump, twice to fly", &[Trigger::Key(KeyCode::Space)]),
    action(SPRINT, "Sprint", &[Trigger::Key(KeyCode::ShiftLeft)]),
    action(SNEAK, "Sneak", &[Trigger::Key(KeyCode::ControlLeft)]),
    action(BREAK, "Break a block", &[Trigger::Mouse(MouseButton::Left)]),
    action(
        USE,
        "Use or place a block",
        &[Trigger::Mouse(MouseButton::Right)],
    ),
    action(NEXT_BLOCK, "Next block", &[Trigger::Key(KeyCode::KeyE)]),
    action(
        PREVIOUS_BLOCK,
        "Previous block",
        &[Trigger::Key(KeyCode::KeyQ)],
    ),
    action(SLOTS[0], "Block 1", &[Trigger::Key(KeyCode::Digit1)]),
    action(SLOTS[1], "Block 2", &[Trigger::Key(KeyCode::Digit2)]),
    action(SLOTS[2], "Block 3", &[Trigger::Key(KeyCode::Digit3)]),
    action(SLOTS[3], "Block 4", &[Trigger::Key(KeyCode::Digit4)]),
    action(SLOTS[4], "Block 5", &[Trigger::Key(KeyCode::Digit5)]),
    action(SLOTS[5], "Block 6", &[Trigger::Key(KeyCode::Digit6)]),
    action(SLOTS[6], "Block 7", &[Trigger::Key(KeyCode::Digit7)]),
    action(SLOTS[7], "Block 8", &[Trigger::Key(KeyCode::Digit8)]),
    action(SLOTS[8], "Block 9", &[Trigger::Key(KeyCode::Digit9)]),
    action(VIEW, "First or third person", &[Trigger::Key(KeyCode::F5)]),
    action(CONSOLE, "Command console", &[Trigger::Key(KeyCode::KeyT)]),
];
