//! How long mining a block takes (ADR 0021 and 0023): the one integer formula the client
//! predicts with and the server judges with.
//!
//! A block's [`Mining`] names a time and, perhaps, a tool class. A tool of that class divides the
//! time by its speed; anything else multiplies it by the block's wrong-tool percent. Both round
//! up, so a block that has a time never breaks at once.

use game_voxel::mining::{Mining, Tool};

#[cfg(test)]
mod tests;

/// What mining one block with what is held takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MiningOutcome {
    /// Ticks of mining before it breaks; 0: at once.
    pub ticks: u32,
    /// Whether it yields what it holds: not for a block that requires a tool, mined without
    /// one of its class and tier.
    pub harvest: bool,
}

/// What mining a block of `block`'s rules with an item takes, `tools` being what it is, one for each of its
/// classes (none: a hand, or an item that is no tool). A block without rules breaks at once.
#[must_use]
pub fn mining_outcome(block: Option<&Mining>, tools: &[Tool]) -> MiningOutcome {
    let Some(block) = block else {
        return MiningOutcome {
            ticks: 0,
            harvest: true,
        };
    };
    let time = u32::from(block.ticks);
    let Some(class) = &block.tool else {
        return MiningOutcome {
            ticks: time,
            harvest: true,
        };
    };
    // A `u16` time by at most 10,000 percent: far inside a `u32`.
    match Tool::of_class(tools, class) {
        Some(tool) => MiningOutcome {
            // A speed under 100 is refused by the registry; never a division by zero.
            ticks: (time * 100).div_ceil(u32::from(tool.speed.max(1))),
            harvest: !block.requires_tool || tool.tier >= block.tier,
        },
        None => MiningOutcome {
            ticks: (time * u32::from(block.wrong_tool)).div_ceil(100),
            harvest: !block.requires_tool,
        },
    }
}
