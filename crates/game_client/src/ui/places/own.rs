//! What the player chose for a display over the game ([`OwnPlace`]), as `client.ron` keeps it.

use std::collections::BTreeMap;

use bevy::math::{Rect, Vec2};
use bevy::prelude::Resource;
use game_content::screens::Region;
use serde::{Deserialize, Serialize};

use crate::fields::choices;
use crate::fields::read::Rule;

/// The sizes a player may give a display, in percent of the one it was made for.
pub(crate) const SIZES: std::ops::RangeInclusive<u16> = 50..=200;
/// The most displays a choice is kept for, those of packs that are gone included.
const MOST: usize = 256;
/// The longest name of a display, in bytes.
const LONGEST_NAME: usize = 128;
/// The furthest from its point of the window a display is kept, in the interface's pixels.
const FURTHEST: i32 = 16_384;

/// The `displays` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Arrangement {
    /// By the full name of the display: `pack:name`, or the name alone of one of the engine's.
    pub places: BTreeMap<String, OwnPlace>,
}

impl Arrangement {
    pub(crate) fn of(&self, id: &str) -> OwnPlace {
        self.places.get(id).copied().unwrap_or_default()
    }
}

choices! {
    /// The point of the window that a display is so far from.
    pub enum Anchor {
        /// None: it is where its pack says.
        #[default]
        Pack = "pack";
        TopLeft = "top_left";
        Top = "top";
        TopRight = "top_right";
        Left = "left";
        Middle = "middle";
        Right = "right";
        BottomLeft = "bottom_left";
        Bottom = "bottom";
        BottomRight = "bottom_right";
    }
}

impl Anchor {
    const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Middle,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    /// How far it is across the window, and down it: 0, a half or 1.
    fn share(self) -> Option<Vec2> {
        let (x, y) = match self {
            Self::Pack => return None,
            Self::TopLeft => (0.0, 0.0),
            Self::Top => (0.5, 0.0),
            Self::TopRight => (1.0, 0.0),
            Self::Left => (0.0, 0.5),
            Self::Middle => (0.5, 0.5),
            Self::Right => (1.0, 0.5),
            Self::BottomLeft => (0.0, 1.0),
            Self::Bottom => (0.5, 1.0),
            Self::BottomRight => (1.0, 1.0),
        };
        Some(Vec2::new(x, y))
    }
}

/// What the player chose for one display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OwnPlace {
    /// The point of the window it is placed from, by the same point of its own.
    pub from: Anchor,
    /// How far to the right of it, and how far below, in the interface's pixels.
    pub x: i32,
    pub y: i32,
    /// In percent of the size it was made for.
    pub size: u16,
    pub hidden: bool,
}

impl Default for OwnPlace {
    fn default() -> Self {
        Self {
            from: Anchor::Pack,
            x: 0,
            y: 0,
            size: 100,
            hidden: false,
        }
    }
}

impl OwnPlace {
    /// The place at the edge that `region` is of.
    pub(crate) fn at_edge(region: Region) -> Self {
        let from = match region {
            Region::TopLeft => Anchor::TopLeft,
            Region::Top => Anchor::Top,
            Region::TopRight => Anchor::TopRight,
            Region::Left => Anchor::Left,
            Region::Right => Anchor::Right,
            Region::BottomLeft => Anchor::BottomLeft,
            Region::Bottom => Anchor::Bottom,
            Region::BottomRight => Anchor::BottomRight,
        };
        Self {
            from,
            ..Self::default()
        }
    }

    /// Where a display of `size` is in `window`, whole in it if it can be; `None` where its pack says.
    pub(crate) fn rect(self, window: Vec2, size: Vec2) -> Option<Rect> {
        let share = self.from.share()?;
        let room = window - size;
        let at = room * share + Vec2::new(self.x as f32, self.y as f32);
        // What is larger than the window keeps its top left corner in it.
        let at = at.min(room).max(Vec2::ZERO).round();
        Some(Rect::from_corners(at, at + size))
    }

    /// This one, with the display at `rect` of `window`: from the point it is nearest to, so that it stays there in a
    /// window of another size.
    #[must_use]
    pub(crate) fn moved(self, rect: Rect, window: Vec2) -> Self {
        let room = window - rect.size();
        let from = |anchor: &Anchor| {
            let share = anchor.share().unwrap_or_default();
            rect.min - room * share
        };
        let away = |anchor: &Anchor| from(anchor).length_squared();
        let nearest = (Anchor::ALL.iter())
            .min_by(|a, b| away(a).total_cmp(&away(b)))
            .copied()
            .unwrap_or_default();
        let at = from(&nearest).round();
        Self {
            from: nearest,
            // Bounded by the window, whose sides are far below what an `i32` holds.
            x: at.x as i32,
            y: at.y as i32,
            ..self
        }
    }

    /// This one a step larger, or smaller.
    #[must_use]
    pub(crate) fn sized(self, larger: bool) -> Self {
        const STEP: u16 = 10;
        let size = if larger {
            self.size.saturating_add(STEP)
        } else {
            self.size.saturating_sub(STEP)
        };
        Self {
            size: size.min(*SIZES.end()).max(*SIZES.start()),
            ..self
        }
    }

    /// How many of the interface's pixels one of its look takes.
    pub(crate) fn scale(self) -> f32 {
        f32::from(self.size) / 100.0
    }
}

/// What the file may say of the places.
pub(crate) struct OwnPlaces;

impl Rule<BTreeMap<String, OwnPlace>> for OwnPlaces {
    fn check(&self, places: &BTreeMap<String, OwnPlace>) -> Result<(), String> {
        if places.len() > MOST {
            return Err(format!("{} displays, at most {MOST}", places.len()));
        }
        for (name, place) in places {
            if name.len() > LONGEST_NAME {
                return Err(format!(
                    "a name of {} bytes, at most {LONGEST_NAME}",
                    name.len()
                ));
            }
            if !SIZES.contains(&place.size) {
                return Err(format!(
                    "`{name}` has a size of {}: expected {} to {}",
                    place.size,
                    SIZES.start(),
                    SIZES.end()
                ));
            }
            let far = -FURTHEST..=FURTHEST;
            if !far.contains(&place.x) || !far.contains(&place.y) {
                return Err(format!("`{name}` is further than {FURTHEST}"));
            }
        }
        Ok(())
    }

    fn describe(&self) -> Option<String> {
        Some(format!(
            "A size goes from {} to {}, in percent.",
            SIZES.start(),
            SIZES.end()
        ))
    }
}

#[cfg(test)]
mod tests;
