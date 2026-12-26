//! How fast a block plays its textures' animations and in which states they glow: a texture played
//! otherwise than its own way takes a layer number of its own.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::blocks::Condition;
use crate::texture_meta::{Glow, TextureAnimation};

/// How fast a block plays its textures' animations, see [`AppearanceEntry::animation`](super::AppearanceEntry::animation): 1 is
/// the texture's own speed, 0 stays on its first frame, a negative one plays it backwards; at
/// most [`MAX_ANIMATION_SPEED`](crate::texture_meta::MAX_ANIMATION_SPEED) either way.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockAnimation {
    /// In the states no entry of `states` names.
    #[serde(default = "own_speed")]
    pub speed: f64,
    /// The first entry whose condition a state meets gives its speed.
    #[serde(default)]
    pub states: Vec<AnimatedStates>,
}

/// The speed in the states `when` names (as a permutation's condition: property to value, or
/// to a list of values).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatedStates {
    pub when: BTreeMap<String, Condition>,
    pub speed: f64,
}

/// In which states a block's textures glow, see [`AppearanceEntry::glow`](super::AppearanceEntry::glow).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockGlow {
    /// In the states no entry of `states` names.
    #[serde(default = "glows")]
    pub on: bool,
    /// The first entry whose condition a state meets decides.
    #[serde(default)]
    pub states: Vec<GlowingStates>,
}

/// Whether the states `when` names glow.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlowingStates {
    pub when: BTreeMap<String, Condition>,
    pub on: bool,
}

pub(super) fn glows() -> bool {
    true
}

/// Whether the state whose values are `values` meets the condition `when`.
pub(super) fn meets(when: &BTreeMap<String, Condition>, values: &BTreeMap<&str, &str>) -> bool {
    when.iter().all(|(property, Condition(accepted))| {
        values
            .get(property.as_str())
            .is_some_and(|value| accepted.iter().any(|one| one == value))
    })
}

// Compared as the files wrote them; a NaN is refused before anything compares it.
impl Eq for BlockAnimation {}
impl Eq for AnimatedStates {}

fn own_speed() -> f64 {
    1.0
}

/// Thousandths of a texture's own speed: how two speeds are told apart.
pub(super) const OWN_SPEED: i32 = 1000;

impl BlockAnimation {
    /// The speed in the state whose values are `values`, in thousandths.
    pub(super) fn speed_in(&self, values: &BTreeMap<&str, &str>) -> i32 {
        let state = self.states.iter().find(|state| meets(&state.when, values));
        thousandths(state.map_or(self.speed, |state| state.speed))
    }

    /// Every speed written, in thousandths.
    pub(super) fn speeds(&self) -> impl Iterator<Item = i32> {
        self.states
            .iter()
            .map(|states| states.speed)
            .chain([self.speed])
            .map(thousandths)
    }
}

impl BlockGlow {
    /// Whether the state whose values are `values` glows.
    pub(super) fn on_in(&self, values: &BTreeMap<&str, &str>) -> bool {
        let state = self.states.iter().find(|state| meets(&state.when, values));
        state.map_or(self.on, |state| state.on)
    }

    /// Whether some state may not glow.
    pub(super) fn goes_off(&self) -> bool {
        !self.on || self.states.iter().any(|state| !state.on)
    }
}

/// `speed` in thousandths (checked: within [`MAX_ANIMATION_SPEED`](crate::texture_meta::MAX_ANIMATION_SPEED)).
pub(super) fn thousandths(speed: f64) -> i32 {
    (speed * f64::from(OWN_SPEED)).round() as i32
}

/// A layer number of its own for a texture played at another speed than its own, or drawn
/// without its glow: the texture's images are not stored twice, the client only plays them
/// apart.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Replay {
    /// The texture's layer.
    pub layer: u16,
    /// In thousandths of the texture's own speed; 0 stays on the first frame.
    pub speed: i32,
    /// Whether the texture's glow is drawn (`true` for one without).
    pub glows: bool,
}

/// The glow of a texture ([`GLOW_SUFFIX`](crate::texture_meta::GLOW_SUFFIX)).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GlowTexture {
    /// The glow's own image, `ns:<name>_glow`.
    pub texture: String,
    pub glow: Glow,
    /// Its own animation, over a still texture.
    pub animation: Option<TextureAnimation>,
}

/// What of a wanted `speed` and `glows` changes a texture, `animated` or not and with its
/// `glow` if it has one: `None` when it plays its own way.
pub(super) fn replay_of(
    animated: bool,
    glow: Option<&GlowTexture>,
    speed: i32,
    glows: bool,
) -> Option<(i32, bool)> {
    let glows = glows || glow.is_none();
    let plays = animated || glows && glow.is_some_and(|glow| glow.animation.is_some());
    let speed = if plays { speed } else { OWN_SPEED };
    ((speed, glows) != (OWN_SPEED, true)).then_some((speed, glows))
}
