//! `screens/<name>.ron`: what a screen may exchange. The order of each list is meaningful: a
//! message will name an entry by its index.

use serde::Deserialize;

/// Contents of a definition file.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenDef {
    #[serde(default)]
    pub slots: Vec<SlotGroup>,
    #[serde(default)]
    pub values: Vec<ValueDef>,
    #[serde(default)]
    pub actions: Vec<String>,
}

/// A run of slots the screen shows from one container.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotGroup {
    pub name: String,
    pub count: u16,
}

/// One value the server tells the screen.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueDef {
    pub name: String,
    pub kind: ValueKind,
}

/// What a value holds, with its bounds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ValueKind {
    Number { min: i32, max: i32 },
    Flag,
    Text { max_length: u16 },
    Item,
}
