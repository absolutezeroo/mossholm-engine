//! What a sky looks like ([`SkyLook`], ADR 0080): its colours and its light by hour. Data alone, which
//! only a client reads and which a server never judges: changing it changes no content hash.

mod load;

#[cfg(test)]
mod tests;

pub use load::load_sky_looks;

/// A colour, in sRGB bytes.
pub type Rgb = [u8; 3];

/// The most keys of a list by hour.
pub const MAX_HOUR_KEYS: usize = 32;

/// A value that follows the hour: from each key to the next, around midnight.
#[derive(Clone, PartialEq, Debug)]
pub struct ByHour<T> {
    /// By hour, each from 0 to under 24 and after the one before it.
    keys: Vec<(f32, T)>,
}

impl<T> Default for ByHour<T> {
    fn default() -> Self {
        Self { keys: Vec::new() }
    }
}

impl<T> ByHour<T> {
    /// The same `value` at every hour.
    #[must_use]
    pub fn constant(value: T) -> Self {
        Self {
            keys: vec![(0.0, value)],
        }
    }

    /// The keys before and after `hour` (0 to under 24) and how far it is from the first to the
    /// second, 0 to 1; `None` without a key. With one key, it is both.
    #[must_use]
    pub fn around(&self, hour: f32) -> Option<(&T, &T, f32)> {
        let next = self.keys.partition_point(|(from, _)| *from <= hour);
        let after = self.keys.get(next).or(self.keys.first())?;
        let before = next
            .checked_sub(1)
            .map_or(self.keys.last(), |place| self.keys.get(place))?;
        let hours = |from: f32, to: f32| (to - from).rem_euclid(24.0);
        let whole = hours(before.0, after.0);
        let share = if whole > 0.0 {
            (hours(before.0, hour) / whole).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some((&before.1, &after.1, share))
    }

    /// Every value, in the keys' order.
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.keys.iter().map(|(_, value)| value)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// The colours of the sky itself, which what is far fades to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SkyColors {
    /// High up.
    pub zenith: Rgb,
    /// At the horizon, and below.
    pub horizon: Rgb,
    /// At the horizon, on the side the light comes from.
    pub lit: Rgb,
}

/// The light an open sky gives.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct OpenLight {
    /// A factor in linear light, 0 to 1: 1 is full day.
    pub level: f32,
    /// The same when the disc with phases shows none of itself.
    pub at_new: f32,
    /// Its colour.
    pub tint: Rgb,
}

/// The fog, as shares of the distance drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FogLook {
    /// Where it starts, 0 to 1; `None`: the client's own.
    pub start: Option<f32>,
    /// Where it hides everything, 0.1 to 1.
    pub end: f32,
}

/// What a sky looks like. What it leaves out is `None` or empty: the client's own.
#[derive(Clone, PartialEq, Debug)]
pub struct SkyLook {
    pub colors: ByHour<SkyColors>,
    /// The height, in degrees, where the colour high up is reached.
    pub horizon_degrees: f32,
    pub light: ByHour<OpenLight>,
    /// The level below which nothing but the hour takes the light.
    pub light_least: f32,
    /// The light left where neither the sky nor a block lights.
    pub darkness: Option<f32>,
    pub fog: FogLook,
}

impl Default for SkyLook {
    fn default() -> Self {
        Self {
            colors: ByHour::default(),
            horizon_degrees: 35.0,
            light: ByHour::default(),
            light_least: 0.1,
            darkness: None,
            fog: FogLook {
                start: None,
                end: 1.0,
            },
        }
    }
}
