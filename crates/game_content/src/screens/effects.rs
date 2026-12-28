//! What an element is painted with beside its colours and its textures (ADR 0079): a gradient and a shadow in its `frame`, a
//! shadow under words, and the breathing of a picture or a box of a menu.
//!
//! None of it changes the size nor the place of anything, and a look that says nothing of it is drawn as before.

use serde::Deserialize;

use super::look::{Direction, Element, ElementKind, Offset};
use super::motion::shift_problem;

/// The most colours of a gradient.
pub const MAX_GRADIENT_COLORS: usize = 4;
/// The furthest the shadow of a box may be, in look pixels, each way, and the widest its blur.
pub const MAX_BOX_SHADOW: u16 = 32;
/// The furthest the shadow of words may be, in look pixels, each way.
pub const MAX_WORD_SHADOW: u16 = 8;
/// The shortest and the longest a breath may last, in milliseconds: nothing of a menu may flash.
pub const BREATH_MS: std::ops::RangeInclusive<u16> = 1_000..=60_000;
/// The most elements of a menu that breathe: each costs a little every frame.
pub const MAX_BREATHING: usize = 4;

/// Colours that pass one into the next, evenly apart, over the `background` of a box.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxGradient {
    /// The side the last colour is on. This or `round`.
    #[serde(default)]
    pub toward: Option<Direction>,
    /// From the middle of the box to its edges.
    #[serde(default)]
    pub round: bool,
    /// Two to four colours, each written as that of a Frame. One that lets see through fades away.
    pub colors: Vec<String>,
}

/// The shadow of a box.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameShadow {
    /// Written as that of a Frame.
    pub color: String,
    /// How far it is from the box, 32 pixels at most each way; right under it without.
    #[serde(default)]
    pub at: Offset,
    /// How far its edge fades, in pixels, 32 at most; a sharp one without.
    #[serde(default)]
    pub blur: u16,
}

/// The shadow of words.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordShadow {
    /// Written as that of the words.
    pub color: String,
    /// How far it is from the words, 8 pixels at most each way.
    pub at: Offset,
}

/// The opacity of an element's own picture and box, that goes down and back again and again. It is whole while the window is not the
/// one in use, and for a player who chose less motion.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breathing {
    /// How long it takes to go down and back, in milliseconds, 1000 to 60000.
    pub ms: u16,
    /// What is left of it at the least, in percent, 99 at most.
    pub least: u8,
}

impl BoxGradient {
    pub(super) fn problems(&self) -> impl Iterator<Item = String> {
        let count = self.colors.len();
        let many = (!(2..=MAX_GRADIENT_COLORS).contains(&count))
            .then(|| format!("a gradient has 2 to {MAX_GRADIENT_COLORS} colors, not {count}"));
        let way = (self.toward.is_some() == self.round)
            .then(|| "a gradient takes `toward` or `round: true`, one of the two".to_owned());
        [many, way].into_iter().flatten()
    }
}

impl FrameShadow {
    pub(super) fn problems(&self) -> impl Iterator<Item = String> {
        let blur = (self.blur > MAX_BOX_SHADOW).then(|| {
            format!(
                "a shadow's `blur` of {}, at most {MAX_BOX_SHADOW}",
                self.blur
            )
        });
        [shift_problem(self.at, MAX_BOX_SHADOW), blur]
            .into_iter()
            .flatten()
    }
}

impl WordShadow {
    pub(super) fn problem(&self) -> Option<String> {
        shift_problem(self.at, MAX_WORD_SHADOW)
    }
}

impl Breathing {
    /// What is wrong with it on `element`, wherever that is.
    pub(super) fn problems(self, element: &Element) -> impl Iterator<Item = String> {
        let ms = (!BREATH_MS.contains(&self.ms)).then(|| {
            let (from, to) = (BREATH_MS.start(), BREATH_MS.end());
            format!("breathes: expected {from} to {to} `ms`")
        });
        let least = (self.least > 99).then(|| "breathes: `least` is 0 to 99 percent".to_owned());
        let painted = match element.kind {
            ElementKind::Image { fill: None, .. } => true,
            ElementKind::Panel => element.frame.is_some() || element.image.is_some(),
            _ => false,
        };
        // What is read or used over it would be harder to see each time.
        let on = (!painted || !element.children.is_empty()).then(|| {
            "`breathes` goes on an Image, or on a Panel with a `frame` or an `image`, that holds nothing"
                .to_owned()
        });
        [ms, least, on].into_iter().flatten()
    }
}

#[cfg(test)]
mod tests;
