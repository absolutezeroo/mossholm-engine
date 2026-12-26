//! Reads what a biome or a weather changes in the look of a sky.

use serde::Deserialize;

use super::{Checks, File, SkyKeyFile, sky_colors};
use crate::skies::looks::Rgb;
use crate::skies::looks::changes::{
    CloudChange, ColorChange, Comes, Falling, FogChange, LightChange, LookChange, Mix, Strikes,
    WeatherLook,
};

/// What a biome changes: over the sky's own look, and shared with the biomes around by how much of the
/// land near the player each is. What it leaves out stays the sky's.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct BiomeLookFile {
    /// The colours of the sky.
    pub sky: Option<SkyChangeFile>,
    /// The light of an open sky.
    pub light: Option<LightChangeFile>,
    /// The fog, only ever nearer.
    pub fog: Option<FogChangeFile>,
    /// The clouds.
    pub clouds: Option<CloudChangeFile>,
    /// How much is still seen of the discs and the stars, 0 to 1.
    pub clear: Option<f32>,
}

/// What a weather looks like: what it changes, over the sky's own look and the biomes', whatever they
/// are and at every hour. What it leaves out stays theirs.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct WeatherLookFile {
    /// When each part of it comes.
    pub comes: ComesFile,
    /// The colours of the sky.
    pub sky: Option<SkyChangeFile>,
    /// The light of an open sky, never taken under the look's `light_least`.
    pub light: Option<LightChangeFile>,
    /// The fog, only ever nearer: no weather clears the mist of a biome.
    pub fog: Option<FogChangeFile>,
    /// The clouds.
    pub clouds: Option<CloudChangeFile>,
    /// How much is still seen of the discs and the stars, 0 to 1.
    pub clear: Option<f32>,
    /// What is seen to fall, as much of it as the rules of the weather say. Nothing is drawn of a
    /// weather that leaves it out.
    pub precipitation: PrecipitationFile,
    /// The strikes seen in the sky while it is there. Nothing is hit.
    pub strikes: Option<StrikesFile>,
}

/// The strikes of a weather, at the same place at the same time for every player.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StrikesFile {
    /// How many are seen from one place in a minute, on average: 0 to 20.
    pub per_minute: f32,
    /// Their colour, `"#rrggbb"`.
    #[serde(default = "strikes_color")]
    pub color: String,
    /// The light each asks for over the whole sky, 0 to 1 of full day. The client never gives more than
    /// 0.06 nor more than one a second, and none unless the player's `sky.flashes` is "full".
    #[serde(default)]
    pub flash: f32,
    /// The sound each makes, `pack:name` of `assets/sounds/<name>.ron`: heard once it has come from there,
    /// the later the farther.
    #[serde(default)]
    pub sound: Option<String>,
}

fn strikes_color() -> String {
    "#ffffff".to_owned()
}

/// What falls, by what the rules say of the biome and of the height. Where the one it needs is left
/// out, nothing is seen to fall.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct PrecipitationFile {
    /// Where it falls warm.
    pub warm: Option<FallingFile>,
    /// Where it falls cold.
    pub cold: Option<FallingFile>,
}

/// How something falls, until the first cell a body stops at, or a fluid.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FallingFile {
    /// Its picture, `assets/textures/sky/<name>.png` of this pack, or `pack:name` for one of a pack it
    /// depends on: a square of at most 256 pixels a side, 4 blocks a side, repeated.
    pub texture: String,
    /// How fast it falls, in blocks a second: 0.1 to 40.
    pub speed: f32,
    /// How far it goes aside, the way the clouds go, in blocks for each it falls: 0 to 0.27.
    #[serde(default)]
    pub slant: f32,
    /// How far it sways to each side, in blocks: 0 to 2.
    #[serde(default)]
    pub sway: f32,
    /// Whether it is seen to land.
    #[serde(default)]
    pub splash: bool,
}

/// When each part of a weather takes the place of the one before: `(begins, there)`, shares from 0 to 1
/// of the `comes_s` its rules write.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ComesFile {
    /// The clouds.
    #[serde(default = "comes_whole")]
    pub clouds: (f32, f32),
    /// The colours of the sky, its light, its fog and how clear it is.
    #[serde(default = "comes_whole")]
    pub sky: (f32, f32),
    /// What falls.
    #[serde(default = "comes_whole")]
    pub precipitation: (f32, f32),
}

fn comes_whole() -> (f32, f32) {
    (0.0, 1.0)
}

impl Default for ComesFile {
    fn default() -> Self {
        Self {
            clouds: comes_whole(),
            sky: comes_whole(),
            precipitation: comes_whole(),
        }
    }
}

/// What becomes of the colours of the sky.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SkyChangeFile {
    /// Each multiplied by a colour.
    Tint(String),
    /// Each goes a share of the way to a colour, 0 to 1.
    Toward(String, f32),
    /// Each goes to its own grey: the light of that grey, 0 to 1 of the colour's, then the share of the
    /// way, 0 to 1.
    Gray(f32, f32),
    /// Other colours in their place, by hour: a biome with a night of its own.
    Keys(Vec<SkyKeyFile>),
}

/// What becomes of the colour of the clouds.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CloudColorChangeFile {
    /// Multiplied by a colour.
    Tint(String),
    /// A share of the way to a colour, 0 to 1.
    Toward(String, f32),
    /// To its own grey: the light of that grey, 0 to 1 of the colour's, then the share of the way, 0 to
    /// 1.
    Gray(f32, f32),
    /// Other colours, by hour: `(hour, "#rrggbb")`.
    Keys(Vec<(f32, String)>),
}

/// What becomes of the light of an open sky.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LightChangeFile {
    /// Its level is multiplied by it, 0 to 2; full day is never passed.
    #[serde(default = "light_times")]
    pub times: f32,
    /// Its colour is multiplied by it; left out, it stays.
    #[serde(default)]
    pub tint: Option<String>,
}

fn light_times() -> f32 {
    1.0
}

/// Fog brought nearer: where the sky's own already is nearer, it stays.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct FogChangeFile {
    /// Where it starts, 0 to 1 of the distance drawn.
    pub start: Option<f32>,
    /// Where it hides everything, 0.1 to 1 of the distance drawn.
    pub end: Option<f32>,
    /// The blocks `end` leaves in sight however short the distance drawn, 0 to 4096.
    pub end_least: Option<f32>,
}

/// What becomes of the clouds; nothing where the sky has none.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct CloudChangeFile {
    /// The share of the sky they cover instead, 0 to 1.
    pub cover: Option<f32>,
    /// Their colour.
    pub color: Option<CloudColorChangeFile>,
}

impl FallingFile {
    fn read(&self, file: &File, checks: &mut Checks<'_>) -> Falling {
        Falling {
            texture: checks.image(&self.texture, file),
            speed: checks.within("speed", self.speed, 0.1..=40.0),
            slant: checks.within("slant", self.slant, 0.0..=0.27),
            sway: checks.within("sway", self.sway, 0.0..=2.0),
            splash: self.splash,
        }
    }
}

impl WeatherLookFile {
    pub(super) fn read(&self, file: &File, checks: &mut Checks<'_>) -> WeatherLook {
        // The same changes as a biome's.
        let change = BiomeLookFile {
            sky: self.sky.clone(),
            light: self.light.clone(),
            fog: self.fog,
            clouds: self.clouds.clone(),
            clear: self.clear,
        };
        WeatherLook {
            change: change.read(checks),
            sky_comes: comes("sky", self.comes.sky, checks),
            clouds_come: comes("clouds", self.comes.clouds, checks),
            falling_comes: comes("precipitation", self.comes.precipitation, checks),
            warm: (self.precipitation.warm.as_ref()).map(|warm| warm.read(file, checks)),
            cold: (self.precipitation.cold.as_ref()).map(|cold| cold.read(file, checks)),
            strikes: self.strikes.as_ref().map(|strikes| Strikes {
                per_minute: checks.within("per_minute", strikes.per_minute, 0.0..=20.0),
                color: checks.color("color", &strikes.color),
                flash: checks.within("flash", strikes.flash, 0.0..=1.0),
                sound: strikes.sound.clone().and_then(|sound| checks.sound(sound)),
            }),
        }
    }
}

fn comes(name: &str, (begins, there): (f32, f32), checks: &mut Checks<'_>) -> Comes {
    // Not so for a NaN either.
    let fits = begins >= 0.0 && begins < there && there <= 1.0;
    if !fits {
        checks.refuse(format!(
            "`comes`: `{name}` is ({begins}, {there}), expected two shares from 0 to 1, the first less"
        ));
    }
    Comes(begins, there)
}

impl BiomeLookFile {
    pub(super) fn read(&self, checks: &mut Checks<'_>) -> LookChange {
        LookChange {
            clear: (self.clear).map(|clear| checks.within("clear", clear, 0.0..=1.0)),
            sky: self.sky.as_ref().map(|change| match change {
                SkyChangeFile::Tint(color) => tint(color, checks),
                SkyChangeFile::Toward(color, share) => toward(color, *share, checks),
                SkyChangeFile::Gray(level, share) => gray(*level, *share, checks),
                SkyChangeFile::Keys(keys) => ColorChange::Keys(sky_colors("sky", keys, checks)),
            }),
            light: self.light.as_ref().map(|light| LightChange {
                times: checks.within("times", light.times, 0.0..=2.0),
                tint: match &light.tint {
                    Some(tint) => checks.color("tint", tint),
                    None => [255; 3],
                },
            }),
            fog: self.fog.map(|fog| FogChange {
                start: (fog.start).map(|start| checks.within("start", start, 0.0..=1.0)),
                end: fog.end.map(|end| checks.within("end", end, 0.1..=1.0)),
                end_least: checks.within(
                    "end_least",
                    fog.end_least.unwrap_or_default(),
                    0.0..=4096.0,
                ),
            }),
            clouds: self.clouds.as_ref().map(|clouds| CloudChange {
                cover: (clouds.cover).map(|cover| checks.within("cover", cover, 0.0..=1.0)),
                color: clouds
                    .color
                    .as_ref()
                    .map(|change| cloud_color(change, checks)),
            }),
        }
    }
}

fn cloud_color(change: &CloudColorChangeFile, checks: &mut Checks<'_>) -> ColorChange<Rgb> {
    match change {
        CloudColorChangeFile::Tint(color) => tint(color, checks),
        CloudColorChangeFile::Toward(color, share) => toward(color, *share, checks),
        CloudColorChangeFile::Gray(level, share) => gray(*level, *share, checks),
        CloudColorChangeFile::Keys(keys) => ColorChange::Keys(checks.colors_by_hour("color", keys)),
    }
}

fn tint<T>(color: &str, checks: &mut Checks<'_>) -> ColorChange<T> {
    ColorChange::Mixed(Mix::Tint(checks.color("tint", color)))
}

fn toward<T>(color: &str, share: f32, checks: &mut Checks<'_>) -> ColorChange<T> {
    let color = checks.color("toward", color);
    ColorChange::Mixed(Mix::Toward(
        color,
        checks.within("toward", share, 0.0..=1.0),
    ))
}

fn gray<T>(level: f32, share: f32, checks: &mut Checks<'_>) -> ColorChange<T> {
    ColorChange::Mixed(Mix::Gray {
        level: checks.within("gray", level, 0.0..=1.0),
        share: checks.within("gray", share, 0.0..=1.0),
    })
}
