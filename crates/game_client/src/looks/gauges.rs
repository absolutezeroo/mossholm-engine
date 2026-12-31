//! What a display's elements say of the gauges they read (ADR 0086) and of what scripts tell the player
//! (`docs/specs/displays.md`), for [`crate::hud`] to keep in step: put there as the display is built.

use bevy::prelude::*;
use game_content::modes::ModeRule;
use game_content::screens::{
    Compare, Direction, HudCondition, Mark, ScreenDef, ScreenDefs, ValueKind, full_name, said_of,
};
use game_sim::GaugeNames;

use super::{MenuLook, NotBuilt};

/// What an element of a display follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Measure {
    /// The gauge of this number.
    Gauge(usize),
    /// What a script says there.
    Said(Said),
}

/// The value of that index of the screen of that number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Said {
    pub screen: u16,
    pub value: u8,
    pub kind: ValueKind,
}

/// What a display may read in this world.
#[derive(Clone, Copy)]
pub(crate) struct Reads<'a> {
    pack: &'a str,
    gauges: &'a GaugeNames,
    /// The number of the screen it `shows`, and its file.
    shows: Option<(u16, &'a ScreenDef)>,
}

impl<'a> Reads<'a> {
    /// What `display` reads; `None` when it shows a screen that the world has not, or one of which it could show only a
    /// part.
    pub fn of(
        display: &'a MenuLook,
        gauges: &'a GaugeNames,
        screens: &'a ScreenDefs,
    ) -> Option<Self> {
        let shows = match &display.shows {
            Some(name) => {
                let number = screens.number_of(name)?;
                let (_, definition) = screens.get(number)?;
                if !definition.is_display() {
                    return None;
                }
                Some((number, definition))
            }
            None => None,
        };
        Some(Self {
            pack: &display.pack,
            gauges,
            shows,
        })
    }

    /// The value `name` of the screen it shows.
    fn said(&self, name: &str) -> Option<Said> {
        let (screen, definition) = self.shows?;
        let (value, kind) = definition.value(name)?;
        Some(Said {
            screen,
            value,
            kind,
        })
    }

    /// The number that the display calls `name`: of what it shows first, else a gauge.
    pub fn number(&self, name: &str) -> Option<Measure> {
        if let Some(said) = self.said(name) {
            return matches!(said.kind, ValueKind::Number { .. }).then_some(Measure::Said(said));
        }
        let gauge = self.gauges.number(&full_name(self.pack, name))?;
        Some(Measure::Gauge(gauge))
    }

    /// What a text calls `name`: as [`Self::number`], or a text a script gives.
    pub fn words(&self, name: &str) -> Option<Measure> {
        match self.said(name) {
            Some(said) if matches!(said.kind, ValueKind::Text { .. }) => Some(Measure::Said(said)),
            _ => self.number(name),
        }
    }

    /// What a text that names `value` follows.
    pub fn text(&self, value: &str) -> Option<HudText> {
        let (name, max) = said_of(value);
        let says = if max {
            self.number(name)?
        } else {
            self.words(name)?
        };
        Some(HudText { says, max })
    }

    /// When an element of this `condition` is shown; `None` when it is about something the world has not.
    pub fn condition(&self, condition: &str) -> Option<HudShown> {
        // A flag of its own before a rule of the modes of the same name, as its other values are before the gauges.
        let own = self.said(condition.trim());
        if let Some(flag) = own.filter(|said| said.kind == ValueKind::Flag) {
            return Some(HudShown::Flag(flag));
        }
        Some(match HudCondition::parse(self.pack, condition)? {
            HudCondition::Mode(rule) => HudShown::Mode(rule),
            HudCondition::Flag(name) => HudShown::Flag(
                self.said(&name)
                    .filter(|said| said.kind == ValueKind::Flag)?,
            ),
            HudCondition::Compares(name, compare, mark) => {
                HudShown::Compares(self.number(&name)?, compare, mark)
            }
        })
    }

    /// Tells whoever wrote the display that nothing here is called as it says, `wanted`: what reads it is left out.
    pub(super) fn missing(&self, wanted: &str) -> NotBuilt {
        warn!(
            pack = self.pack,
            "a display reads `{wanted}`: this world has no such value nor gauge"
        );
        NotBuilt
    }

    /// When the whole display is: `condition` is its root's.
    pub fn whole(&self, condition: Option<&str>) -> Option<HudShown> {
        let own = match condition {
            Some(condition) => self.condition(condition)?,
            None => HudShown::Told,
        };
        // Its form has the condition itself: a display that shows what scripts say always has a place.
        let told = self.shows.map(|(screen, _)| HudShown::Display(screen));
        Some(told.unwrap_or(own))
    }
}

/// An element shown only while this holds.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HudShown {
    /// The server told the gauges.
    Told,
    /// A script shows the player the screen of this number.
    Display(u16),
    /// The gauges were told, and this rule of the player's mode holds.
    Mode(ModeRule),
    /// A script turned this flag on.
    Flag(Said),
    Compares(Measure, Compare, Mark),
}

/// A text saying this, or the highest it may be now.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct HudText {
    pub says: Measure,
    pub max: bool,
}

/// On a text of the language files ([`crate::ui::rich::Worded`]): what its arguments follow.
#[derive(Component, Clone, Debug)]
pub(crate) struct HudWords(pub Vec<HudText>);

/// The window that reveals as much of a picture or of a bar as this is full.
#[derive(Component, Debug)]
pub(crate) struct HudFill {
    pub by: Measure,
    pub toward: Direction,
}
