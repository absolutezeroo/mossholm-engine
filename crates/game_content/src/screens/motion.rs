//! What moves in a menu (ADR 0079): how a button passes from one of its states to another, and how a menu
//! opens. A look that says nothing of it moves nothing.
//!
//! Only what is painted takes time: a click counts, and a menu is used, from the first frame. A button itself
//! never moves, since a click falls where it is drawn: what is inside it does.

use serde::Deserialize;

use super::look::{Element, ElementKind, Length, Offset, ScreenLook};

/// The longest any passage may last, in milliseconds.
pub const MAX_MOTION_MS: u16 = 1000;
/// The furthest what is inside a button may go, in look pixels, each way.
pub const MAX_STATE_SHIFT: u16 = 8;
/// The furthest a menu may come from, in look pixels, each way.
pub const MAX_APPEARS_SHIFT: u16 = 64;

/// How a passage goes from its start to its end.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum Curve {
    /// As fast all along.
    Linear,
    /// Slow, then fast.
    In,
    /// Fast, then slow.
    #[default]
    Out,
    /// Slow at both ends.
    InOut,
}

impl Curve {
    /// How far the passage is, 0 to 1, once `time` of it went by, 0 to 1.
    #[must_use]
    pub fn at(self, time: f32) -> f32 {
        let time = time.clamp(0.0, 1.0);
        let left = 1.0 - time;
        match self {
            Self::Linear => time,
            Self::In => time * time,
            Self::Out => 1.0 - left * left,
            Self::InOut if time < 0.5 => 2.0 * time * time,
            Self::InOut => 1.0 - 2.0 * left * left,
        }
    }
}

/// How long a button takes to pass to each of its states, in milliseconds, 1000 at most. One left out, or
/// 0, is there at once.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ButtonMotion {
    /// Back at rest.
    pub normal: u16,
    /// Under the mouse.
    pub hover: u16,
    /// Held down.
    pub pressed: u16,
    /// While it cannot be used.
    pub disabled: u16,
    /// How each of these passages goes.
    pub curve: Curve,
}

/// What the states of a button change of what is inside it. One left out is as at rest.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ButtonStates {
    /// Under the mouse.
    pub hover: Option<StateLook>,
    /// Held down.
    pub pressed: Option<StateLook>,
    /// While it cannot be used.
    pub disabled: Option<StateLook>,
}

/// One state of a button.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StateLook {
    /// The colour of all the words in the button, written as the `color` of a Text.
    pub text: Option<String>,
    /// How far what is inside the button goes, 8 pixels at most each way. The button stays where it is.
    pub shift: Option<Offset>,
}

/// How a menu opens. It is used from the first frame, and the one before it is gone at once.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Appears {
    /// How long it takes, in milliseconds, 1 to 1000.
    pub ms: u16,
    /// A colour over the menu that goes away, written as the `color` of a Text; none without. Not shown
    /// when the menu before has the same thing furthest behind, which would then be hidden for nothing.
    #[serde(default)]
    pub veil: Option<String>,
    /// Where what is in the menu comes from, 64 pixels at most each way; it is in its place at once without.
    /// The background does not move.
    #[serde(default)]
    pub from: Option<Offset>,
    /// How it goes.
    #[serde(default)]
    pub curve: Curve,
}

/// Why something may not last `ms`.
pub(super) fn ms_problem(ms: u16) -> Option<String> {
    (ms > MAX_MOTION_MS).then(|| format!("{ms} milliseconds, at most {MAX_MOTION_MS}"))
}

/// Why something may not be moved by `shift`, `most` each way.
pub(super) fn shift_problem(shift: Offset, most: u16) -> Option<String> {
    let far = shift.x.unsigned_abs().max(shift.y.unsigned_abs());
    (far > most).then(|| format!("moved by {far} pixels, at most {most} each way"))
}

impl ButtonMotion {
    pub(super) fn problems(&self) -> impl Iterator<Item = String> {
        [self.normal, self.hover, self.pressed, self.disabled]
            .into_iter()
            .filter_map(ms_problem)
    }
}

impl ButtonStates {
    pub(super) fn all(&self) -> impl Iterator<Item = &StateLook> {
        [&self.hover, &self.pressed, &self.disabled]
            .into_iter()
            .flatten()
    }

    pub(super) fn all_mut(&mut self) -> impl Iterator<Item = &mut StateLook> {
        [&mut self.hover, &mut self.pressed, &mut self.disabled]
            .into_iter()
            .flatten()
    }
}

impl Element {
    /// Whether it is a part of a menu's background: placed over the whole of it, holding nothing.
    #[must_use]
    pub fn is_background(&self) -> bool {
        let whole = Some(Length::Percent(100));
        let layout = &self.layout;
        layout.at == Some(Offset { x: 0, y: 0 })
            && layout.width == whole
            && layout.height == whole
            && self.children.is_empty()
            && self.visible_if.is_none()
            && matches!(self.kind, ElementKind::Panel | ElementKind::Image { .. })
    }
}

impl ScreenLook {
    /// The elements behind all the others of a menu: those its root starts with that are its background.
    pub fn background(&self) -> impl Iterator<Item = &Element> {
        let children = self.root.children.iter();
        children.take_while(|element| element.is_background())
    }
}

#[cfg(test)]
mod tests;
