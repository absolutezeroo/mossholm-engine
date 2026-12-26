//! Where and when an ambience is there ([`Ambience`]): each thing it asks for as a share, 0 to 1.

use serde::Deserialize;

use crate::between::Between;

/// From `least` to `most`, and how far past each it still is there a little: `(least: 0.3, fade: 0.2)`.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Band {
    /// Not under this; any when left out.
    pub least: Option<f32>,
    /// Not over this; any when left out.
    pub most: Option<f32>,
    /// It gives way evenly from there to this far past them.
    pub fade: f32,
}

impl Band {
    /// How much `value` is in it: 1 inside, 0 past the fade.
    #[must_use]
    pub fn share(&self, value: f32) -> f32 {
        let under = self.least.map_or(0.0, |least| least - value);
        let over = self.most.map_or(0.0, |most| value - most);
        let past = under.max(over);
        if past <= 0.0 {
            1.0
        } else if past < self.fade {
            1.0 - past / self.fade
        } else {
            0.0
        }
    }
}

/// Blocks or fluids that must be around: as much as there are.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Near {
    /// Any of these, `pack:name`, in any state.
    pub of: Vec<String>,
    /// How many there must be past which it begins to be there.
    #[serde(default)]
    pub least: f32,
    /// How many make it wholly there.
    pub whole: f32,
}

impl Near {
    /// How much it is there with `count` of them around.
    #[must_use]
    pub fn share(&self, count: f32) -> f32 {
        ((count - self.least) / (self.whole - self.least).max(f32::EPSILON)).clamp(0.0, 1.0)
    }
}

/// How something falls from the sky where it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallsAs {
    Warm,
    Cold,
}

/// Not all the time.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct NowAndThen {
    pub every_s: Between,
    /// How far from the player.
    pub around: Between,
}

/// An ambience, checked. What its file says ([`AmbienceFile`](super::AmbienceFile)).
#[derive(Clone, PartialEq, Debug)]
pub struct Ambience {
    /// `pack:name`.
    pub sound: String,
    pub volume: f32,
    /// All the time when `None`.
    pub now_and_then: Option<NowAndThen>,
    pub biomes: Vec<String>,
    pub not_biomes: Vec<String>,
    pub weathers: Vec<String>,
    pub falls: Option<FallsAs>,
    pub hours: Option<(f32, f32)>,
    pub hours_fade: f32,
    pub open: Option<Band>,
    pub room: Option<Band>,
    pub height: Option<Band>,
    pub under: Option<Band>,
    pub sky_light: Option<Band>,
    pub near: Vec<Near>,
    pub in_fluid: Option<String>,
    pub quiets: f32,
    pub fade_s: f32,
}

impl Ambience {
    /// How much it is there at `hour`, 0 to 24.
    #[must_use]
    pub fn at_hour(&self, hour: f32) -> f32 {
        let Some((from, to)) = self.hours else {
            return 1.0;
        };
        // How long after the start, and how long all of it is, around the clock.
        let lasts = (to - from).rem_euclid(24.0);
        let since = (hour - from).rem_euclid(24.0);
        if since <= lasts {
            return 1.0;
        }
        let (after, before) = (since - lasts, 24.0 - since);
        let past = after.min(before);
        if past < self.hours_fade {
            1.0 - past / self.hours_fade
        } else {
            0.0
        }
    }
}
