//! What a display's elements say of the gauges they read (ADR 0086), for [`crate::hud`] to keep in step:
//! put there as the display is built.

use bevy::prelude::*;
use game_content::modes::ModeRule;
use game_content::screens::{Compare, Direction, HudCondition, Mark};
use game_sim::GaugeNames;

/// An element shown only while this holds.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HudShown {
    /// The server told the gauges.
    Told,
    /// They were told, and this rule of the player's mode holds.
    Mode(ModeRule),
    Gauge(usize, Compare, Mark),
}

impl HudShown {
    /// The `condition` of a display of `pack`; `None` when it is about a gauge the world has not.
    pub fn of(gauges: &GaugeNames, pack: &str, condition: &str) -> Option<Self> {
        Some(match HudCondition::parse(pack, condition)? {
            HudCondition::Mode(rule) => Self::Mode(rule),
            HudCondition::Gauge(gauge, compare, mark) => {
                Self::Gauge(gauges.number(&gauge)?, compare, mark)
            }
        })
    }
}

/// A text saying the value of the gauge of this number, or the highest it may have now.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct HudText {
    pub gauge: usize,
    pub max: bool,
}

/// The window that reveals as much of a picture or of a bar as a gauge is full.
#[derive(Component, Debug)]
pub(crate) struct HudFill {
    pub gauge: usize,
    pub toward: Direction,
}
