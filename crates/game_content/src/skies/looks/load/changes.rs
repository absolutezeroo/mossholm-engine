//! Reads what a biome changes in the look of a sky.

use serde::Deserialize;

use super::{Checks, SkyKeyFile, sky_colors};
use crate::skies::looks::Rgb;
use crate::skies::looks::changes::{
    CloudChange, ColorChange, FogChange, LightChange, LookChange, Mix,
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

impl BiomeLookFile {
    pub(super) fn read(&self, checks: &mut Checks<'_>) -> LookChange {
        LookChange {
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
