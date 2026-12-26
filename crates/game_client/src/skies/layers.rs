//! What a sky shows at a moment, layer over layer (ADR 0080): the world's own look, then what the
//! biomes around the player change in it, shared by how much of the land near them each is
//! ([`BiomeShares`]). Every layer may follow the hour, so a biome may have a night of its own.

use bevy::prelude::*;
use game_content::skies::SkyRules;
use game_content::skies::looks::changes::{ColorChange, FogChange, LookChange, Mix as Mixed};
use game_content::skies::looks::{Rgb, SkyLook};

use super::biomes::BiomeShares;
use crate::shading::fog::OpenFog;
use crate::shading::sky::{SkyFog, SkyNow};

pub(super) fn srgb([red, green, blue]: Rgb) -> Oklaba {
    Srgba::rgb_u8(red, green, blue).into()
}

/// The colour `share` of the way between two, as the eye judges it.
pub(super) fn between(from: Rgb, to: Rgb, share: f32) -> Color {
    srgb(from).mix(&srgb(to), share).into()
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

    /// The same, as `change` makes it at `hour`.
    pub fn changed(mut self, change: &LookChange, hour: f32, open: &OpenFog) -> Self {
        let sky = &mut self.sky;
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
            sky.level = (sky.level * light.times).min(1.0);
            sky.tint = mixed(sky.tint, Mixed::Tint(light.tint));
        }
        if let Some(fog) = &change.fog {
            sky.fog = nearer(sky.fog, fog, open);
        }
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

    /// `share` of the way from this to `other`.
    pub fn toward(mut self, other: &Self, share: f32, open: &OpenFog) -> Self {
        // As they are, to the last bit: nothing is written again for a change that is not one.
        if share <= 0.0 || self == *other {
            return self;
        }
        if share >= 1.0 {
            return *other;
        }
        let color = |from: Color, to: Color| Color::from(Oklaba::from(from).mix(&to.into(), share));
        let number = |from: f32, to: f32| from + (to - from) * share;
        let (sky, to) = (&mut self.sky, &other.sky);
        sky.level = number(sky.level, to.level);
        sky.tint = color(sky.tint, to.tint);
        sky.zenith = color(sky.zenith, to.zenith);
        sky.horizon = color(sky.horizon, to.horizon);
        sky.lit = color(sky.lit, to.lit);
        if sky.fog != to.fog {
            let start = |fog: SkyFog| fog.start.unwrap_or(open.start);
            sky.fog = SkyFog {
                start: Some(number(start(sky.fog), start(to.fog))),
                end: number(sky.fog.end, to.fog.end),
            };
        }
        self.cover = number(self.cover, other.cover);
        self.cloud = color(self.cloud, other.cloud);
        self
    }

    /// This, the world's, shared between what each biome of `shares` makes of it at `hour`.
    pub fn over_biomes(
        self,
        look: &SkyLook,
        rules: &SkyRules,
        shares: &BiomeShares,
        hour: f32,
        open: &OpenFog,
    ) -> Self {
        let mut mean = (self, 0.0);
        for (biome, share) in shares.iter() {
            let name = rules.biome(biome).map(|(name, _)| name);
            let change = name.and_then(|name| look.biomes.iter().find(|(other, _)| other == name));
            let there = change.map_or(self, |(_, change)| self.changed(change, hour, open));
            // The mean of what was met so far and of this one.
            let met = mean.1 + share;
            if met > 0.0 {
                mean = (mean.0.toward(&there, share / met, open), met);
            }
        }
        mean.0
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
