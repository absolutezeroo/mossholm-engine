//! What a sky shows at a moment, layer over layer (ADR 0080): the world's own look, then what the
//! biomes around the player change in it, shared by how much of the land near them each is
//! ([`BiomeShares`]), then what the weather changes over both, shared between the one that goes and the
//! one that comes ([`WeatherShares`]). Every layer may follow the hour, so a biome may have a night of
//! its own.

use bevy::prelude::*;
use game_content::skies::SkyRules;
use game_content::skies::looks::changes::{
    ColorChange, FogChange, LookChange, Mix as Mixed, WeatherLook,
};
use game_content::skies::looks::{Rgb, SkyLook};

use super::biomes::BiomeShares;
use super::weather::WeatherShares;
use crate::shading::fog::OpenFog;
use crate::shading::sky::{SkyFog, SkyNow};

pub(super) fn srgb([red, green, blue]: Rgb) -> Oklaba {
    Srgba::rgb_u8(red, green, blue).into()
}

/// The colour `share` of the way between two, as the eye judges it.
pub(super) fn between(from: Rgb, to: Rgb, share: f32) -> Color {
    srgb(from).mix(&srgb(to), share).into()
}

/// What the layers over the world's own are made with.
#[derive(Clone, Copy)]
pub(super) struct Under<'a> {
    pub look: &'a SkyLook,
    pub rules: &'a SkyRules,
    pub hour: f32,
    /// The fog of a sky that says nothing.
    pub open: &'a OpenFog,
}

impl<'a> Under<'a> {
    /// What the weather number `weather` looks like; `None` for one the look says nothing of.
    pub fn weather(&self, weather: u8) -> Option<&'a WeatherLook> {
        let (name, _) = self.rules.weathers.get(usize::from(weather))?;
        let mut looks = self.look.weathers.iter();
        let (_, look) = looks.find(|(other, _)| other == name)?;
        Some(look)
    }
}

/// What a sky shows, but for what hangs in it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Shown {
    pub sky: SkyNow,
    /// The share of the sky its clouds cover.
    pub cover: f32,
    /// Their colour; under a look that gives them none by hour, before the sky lights them.
    pub cloud: Color,
}

impl Shown {
    /// The world's own look at `hour`, its sky being `sky`.
    pub fn of(look: &SkyLook, sky: SkyNow, hour: f32) -> Self {
        let clouds = look.clouds.as_ref();
        let color = clouds.and_then(|clouds| clouds.color.around(hour));
        Self {
            sky,
            cover: clouds.map_or(0.0, |clouds| clouds.cover),
            cloud: color.map_or(Color::WHITE, |(from, to, share)| between(*from, *to, share)),
        }
    }

    /// The same, as `change` makes it.
    pub fn changed(mut self, change: &LookChange, under: &Under<'_>) -> Self {
        let (hour, sky) = (under.hour, &mut self.sky);
        match &change.sky {
            Some(ColorChange::Mixed(mix)) => {
                for color in [&mut sky.zenith, &mut sky.horizon, &mut sky.lit] {
                    *color = mixed(*color, *mix);
                }
            }
            Some(ColorChange::Keys(keys)) => {
                if let Some((from, to, share)) = keys.around(hour) {
                    sky.zenith = between(from.zenith, to.zenith, share);
                    sky.horizon = between(from.horizon, to.horizon, share);
                    sky.lit = between(from.lit, to.lit, share);
                }
            }
            None => {}
        }
        if let Some(light) = &change.light {
            // Only the hour takes it under the least.
            let least = under.look.light_least.min(sky.level);
            sky.level = (sky.level * light.times).min(1.0).max(least);
            sky.tint = mixed(sky.tint, Mixed::Tint(light.tint));
        }
        if let Some(fog) = &change.fog {
            sky.fog = nearer(sky.fog, fog, under.open);
        }
        sky.clear *= change.clear.unwrap_or(1.0);
        if let Some(clouds) = &change.clouds {
            self.cover = clouds.cover.unwrap_or(self.cover);
            match &clouds.color {
                Some(ColorChange::Mixed(mix)) => self.cloud = mixed(self.cloud, *mix),
                Some(ColorChange::Keys(keys)) => {
                    if let Some((from, to, share)) = keys.around(hour) {
                        self.cloud = between(*from, *to, share);
                    }
                }
                None => {}
            }
        }
        self
    }

    /// Of the way from this to `other`: `sky` for the sky, its light and its fog, `clouds` for the
    /// clouds.
    fn toward(self, other: &Self, sky: f32, clouds: f32, open: &OpenFog) -> Self {
        Self {
            sky: sky_toward(self.sky, &other.sky, sky, open),
            cover: number(self.cover, other.cover, clouds),
            cloud: color(self.cloud, other.cloud, clouds),
        }
    }

    /// This, the world's, shared between what each biome of `shares` makes of it.
    pub fn over_biomes(self, shares: &BiomeShares, under: &Under<'_>) -> Self {
        let mut mean = Mean::of(self);
        for (biome, share) in shares.iter() {
            let name = under.rules.biome(biome).map(|(name, _)| name);
            let mut looks = under.look.biomes.iter();
            let change = name.and_then(|name| looks.find(|(other, _)| other == name));
            let there = change.map_or(self, |(_, change)| self.changed(change, under));
            mean.meet(&there, share, share, under.open);
        }
        mean.shown
    }

    /// This, the biomes', shared between what each weather of `shares` makes of it.
    pub fn over_weathers(self, shares: &WeatherShares, under: &Under<'_>) -> Self {
        let mut mean = Mean::of(self);
        for (weather, parts) in shares.iter() {
            let look = under.weather(weather);
            let there = look.map_or(self, |look| self.changed(&look.change, under));
            mean.meet(&there, parts.sky, parts.clouds, under.open);
        }
        mean.shown
    }
}

/// The mean of what was met so far.
struct Mean {
    shown: Shown,
    /// How much was met of the sky, and of the clouds.
    met: (f32, f32),
}

impl Mean {
    /// Of nothing yet: `shown`, if nothing is met.
    fn of(shown: Shown) -> Self {
        Self {
            shown,
            met: (0.0, 0.0),
        }
    }

    fn meet(&mut self, there: &Shown, sky: f32, clouds: f32, open: &OpenFog) {
        let part = |met: &mut f32, share: f32| {
            *met += share;
            if *met > 0.0 { share / *met } else { 0.0 }
        };
        let sky = part(&mut self.met.0, sky);
        let clouds = part(&mut self.met.1, clouds);
        self.shown = self.shown.toward(there, sky, clouds, open);
    }
}

/// `share` of the way from a number to another, each to the last bit at its end.
fn number(from: f32, to: f32, share: f32) -> f32 {
    if share >= 1.0 {
        return to;
    }
    from + (to - from) * share
}

/// The same of a colour, as the eye judges it. One that does not change stays as it is to the last
/// bit: nothing is written again for it.
fn color(from: Color, to: Color, share: f32) -> Color {
    if share <= 0.0 || from == to {
        return from;
    }
    if share >= 1.0 {
        return to;
    }
    Oklaba::from(from).mix(&to.into(), share).into()
}

fn sky_toward(from: SkyNow, to: &SkyNow, share: f32, open: &OpenFog) -> SkyNow {
    let start = |fog: SkyFog| fog.start.unwrap_or(open.start);
    let fog = if share <= 0.0 || from.fog == to.fog {
        from.fog
    } else {
        SkyFog {
            start: Some(number(start(from.fog), start(to.fog), share)),
            end: number(from.fog.end, to.fog.end, share),
        }
    };
    SkyNow {
        level: number(from.level, to.level, share),
        tint: color(from.tint, to.tint, share),
        zenith: color(from.zenith, to.zenith, share),
        horizon: color(from.horizon, to.horizon, share),
        lit: color(from.lit, to.lit, share),
        clear: number(from.clear, to.clear, share),
        fog,
        ..from
    }
}

fn mixed(color: Color, mix: Mixed) -> Color {
    match mix {
        // The usual one: the colour itself.
        Mixed::Tint([255, 255, 255]) => color,
        Mixed::Tint(tint) => {
            let (color, tint) = (color.to_linear(), LinearRgba::from(srgb(tint)));
            Color::linear_rgb(
                color.red * tint.red,
                color.green * tint.green,
                color.blue * tint.blue,
            )
        }
        Mixed::Toward(to, share) => Oklaba::from(color).mix(&srgb(to), share).into(),
        Mixed::Gray { level, share } => {
            let color = Oklaba::from(color);
            let gray = Oklaba::lab(color.lightness * level, 0.0, 0.0);
            color.mix(&gray, share).into()
        }
    }
}

/// `fog` as `change` brings it nearer, where `open` is the fog of a sky that says nothing.
fn nearer(fog: SkyFog, change: &FogChange, open: &OpenFog) -> SkyFog {
    let start = fog.start.unwrap_or(open.start);
    SkyFog {
        start: Some(change.start.map_or(start, |near| near.min(start))),
        end: change.end.map_or(fog.end, |near| {
            near.max(change.end_least / open.end.max(1.0)).min(fog.end)
        }),
    }
}

#[cfg(test)]
mod tests;
