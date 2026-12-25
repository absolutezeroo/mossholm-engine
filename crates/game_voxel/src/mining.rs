//! What mining a block takes and what a tool gives (ADR 0021 and 0023): data only, read by the
//! one formula of `game_sim`.

use crate::registry::is_valid_name;

/// The most ticks a block takes with a tool of its class: 200 s at 30 ticks a second.
pub const MAX_MINING_TICKS: u16 = 6000;
/// A tool's speed and a block's wrong-tool penalty, in percent: from a hand's to a hundred
/// times that.
pub const MIN_MINING_PERCENT: u16 = 100;
pub const MAX_MINING_PERCENT: u16 = 10_000;
/// The wrong-tool penalty of a block that declares none, in percent.
pub const DEFAULT_WRONG_TOOL_PERCENT: u16 = 300;

/// What mining one block takes. A block without this breaks at once.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mining {
    /// How long it takes, 1 to [`MAX_MINING_TICKS`].
    pub ticks: u16,
    /// The tool class it wants (`namespace:name`); `None`: a hand is as good as any tool.
    pub tool: Option<String>,
    /// The least tier of that class it yields to, when `requires_tool`.
    pub tier: u8,
    /// Without such a tool it still breaks, and yields nothing.
    pub requires_tool: bool,
    /// What `ticks` is multiplied by without a tool of its class, in percent.
    pub wrong_tool: u16,
}

impl Mining {
    /// Whether it is within its bounds, and says nothing about a tool it does not name (one
    /// form per meaning).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let percent = MIN_MINING_PERCENT..=MAX_MINING_PERCENT;
        (1..=MAX_MINING_TICKS).contains(&self.ticks)
            && percent.contains(&self.wrong_tool)
            && match &self.tool {
                Some(class) => is_valid_name(class),
                None => {
                    self.tier == 0
                        && !self.requires_tool
                        && self.wrong_tool == DEFAULT_WRONG_TOOL_PERCENT
                }
            }
    }
}

/// What a tool gives to the blocks of its class.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tool {
    /// `namespace:name`, what a block's [`Mining::tool`] names.
    pub class: String,
    pub tier: u8,
    /// Its speed on those blocks, in percent of a hand's.
    pub speed: u16,
}

impl Tool {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        is_valid_name(&self.class)
            && (MIN_MINING_PERCENT..=MAX_MINING_PERCENT).contains(&self.speed)
    }
}
