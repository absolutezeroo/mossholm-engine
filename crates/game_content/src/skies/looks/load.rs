//! Reads what the skies of a set of packs look like (`assets/skies/<name>.ron`), every error
//! collected.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::Deserialize;

use super::{ByHour, FogLook, MAX_HOUR_KEYS, OpenLight, Rgb, SkyColors, SkyLook};
use crate::skies::slots::{Extends, Files, SkyPack, Slot, Written, problem};
use crate::{ContentError, LoadError, parse_hex_color};

/// `assets/skies/<name>.ron`: what the sky of the same name looks like, or what a pack adds to one.
/// Everything may be left out, and is then the client's own. Colours are written `"#rrggbb"`,
/// lowercase. A list by hour has 1 to 32 entries, each later than the one before: what is shown goes
/// evenly from one to the next, and around midnight from the last to the first.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SkyLookFile {
    /// The sky this file adds to (`pack:name`), of this pack or of one it depends on; left out, this
    /// file is the look of the sky of its own name. Each entry it writes then takes the place of that
    /// sky's, whole.
    extends: Option<String>,
    /// The colours of the sky, by hour. What is far fades to them.
    sky: Option<Vec<SkyKeyFile>>,
    /// How high above the horizon the colour high up is reached, in degrees: 5 to 90. 35 when left
    /// out.
    horizon_degrees: Option<f32>,
    /// The light an open sky gives, by hour.
    light: Option<Vec<LightKeyFile>>,
    /// The level no weather takes the light under, 0 to 1. 0.1 when left out.
    light_least: Option<f32>,
    /// The light left where neither the sky nor a block lights, 0 to 1.
    darkness: Option<f32>,
    /// Where the fog is.
    fog: Option<FogFile>,
}

/// The colours of the sky at an hour.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SkyKeyFile {
    /// The hour, on a clock of 24.
    hour: f32,
    /// The colour high up.
    zenith: String,
    /// The colour at the horizon, and below.
    horizon: String,
    /// The colour at the horizon on the side the light comes from; left out, the horizon's.
    #[serde(default)]
    lit: Option<String>,
}

/// The light of an open sky at an hour.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LightKeyFile {
    /// The hour, on a clock of 24.
    hour: f32,
    /// What the light is worth, 0 to 1, in linear light: 1 is full day.
    level: f32,
    /// The same when the disc with phases shows none of itself; left out, `level`.
    #[serde(default)]
    at_new: Option<f32>,
    /// The colour of the light; left out, white.
    #[serde(default)]
    tint: Option<String>,
}

/// The fog, as shares of the distance drawn: a weather or a biome may only bring it nearer.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct FogFile {
    /// Where it starts, 0 to 1; left out, where the player's settings say.
    start: Option<f32>,
    /// Where it hides everything, 0.1 to 1; left out, 1.
    end: Option<f32>,
}

impl Extends for SkyLookFile {
    fn extends(&self) -> Option<&str> {
        self.extends.as_deref()
    }
}

type File = Written<SkyLookFile>;

/// Where an entry is, and the errors found so far.
struct Checks<'a> {
    at: &'a str,
    errors: &'a mut Vec<ContentError>,
}

impl Checks<'_> {
    fn refuse(&mut self, message: String) {
        self.errors.push(problem(self.at, message));
    }

    /// `value` if it is in `range`, else an error and the range's start.
    fn within(&mut self, name: &str, value: f32, range: RangeInclusive<f32>) -> f32 {
        // `contains` is false for NaN.
        if range.contains(&value) {
            return value;
        }
        let (least, most) = range.into_inner();
        self.refuse(format!("`{name}` is {value}, expected {least} to {most}"));
        least
    }

    fn color(&mut self, name: &str, text: &str) -> Rgb {
        parse_hex_color(text).unwrap_or_else(|| {
            self.refuse(format!(
                "`{name}` is `{text}`, expected a colour `#rrggbb` (lowercase)"
            ));
            Rgb::default()
        })
    }

    /// The list `name`, each value with its hour.
    fn by_hour<T>(&mut self, name: &str, keys: Vec<(f32, T)>) -> ByHour<T> {
        if !(1..=MAX_HOUR_KEYS).contains(&keys.len()) {
            let len = keys.len();
            self.refuse(format!(
                "`{name}`: {len} hours, expected 1 to {MAX_HOUR_KEYS}"
            ));
        }
        let mut before = f32::NEG_INFINITY;
        for (hour, _) in &keys {
            if !(0.0..24.0).contains(hour) {
                self.refuse(format!("`{name}`: hour {hour}, expected 0 to under 24"));
            } else if *hour <= before {
                self.refuse(format!("`{name}`: hour {hour} is not after {before}"));
            }
            before = *hour;
        }
        ByHour { keys }
    }
}

/// A look being put together: each entry, and who wrote it.
#[derive(Default)]
struct Pieces {
    sky: Option<Slot<ByHour<SkyColors>>>,
    horizon_degrees: Option<Slot<f32>>,
    light: Option<Slot<ByHour<OpenLight>>>,
    light_least: Option<Slot<f32>>,
    darkness: Option<Slot<f32>>,
    fog: Option<Slot<FogLook>>,
}

impl Pieces {
    /// Puts what `file` writes in its slots.
    fn add(&mut self, file: &File, errors: &mut Vec<ContentError>) {
        let SkyLookFile {
            extends: _,
            sky,
            horizon_degrees,
            light,
            light_least,
            darkness,
            fog,
        } = &file.read;
        if let Some(keys) = sky {
            let at = file.at("sky", None);
            let value = sky_colors("sky", keys, &mut Checks { at: &at, errors });
            file.fill(&mut self.sky, at, value, errors);
        }
        if let Some(keys) = light {
            let at = file.at("light", None);
            let value = open_light(keys, &mut Checks { at: &at, errors });
            file.fill(&mut self.light, at, value, errors);
        }
        if let Some(fog) = fog {
            let at = file.at("fog", None);
            let mut checks = Checks { at: &at, errors };
            let value = FogLook {
                start: (fog.start).map(|start| checks.within("start", start, 0.0..=1.0)),
                end: checks.within("end", fog.end.unwrap_or(1.0), 0.1..=1.0),
            };
            file.fill(&mut self.fog, at, value, errors);
        }
        for (name, value, range, slot) in [
            (
                "horizon_degrees",
                horizon_degrees,
                5.0..=90.0,
                &mut self.horizon_degrees,
            ),
            ("light_least", light_least, 0.0..=1.0, &mut self.light_least),
            ("darkness", darkness, 0.0..=1.0, &mut self.darkness),
        ] {
            if let Some(value) = *value {
                let at = file.at(name, None);
                let value = Checks { at: &at, errors }.within(name, value, range);
                file.fill(slot, at, value, errors);
            }
        }
    }

    fn whole(self) -> SkyLook {
        let own = SkyLook::default();
        SkyLook {
            colors: said(self.sky).unwrap_or_default(),
            horizon_degrees: said(self.horizon_degrees).unwrap_or(own.horizon_degrees),
            light: said(self.light).unwrap_or_default(),
            light_least: said(self.light_least).unwrap_or(own.light_least),
            darkness: said(self.darkness),
            fog: said(self.fog).unwrap_or(own.fog),
        }
    }
}

fn said<T>(slot: Option<Slot<T>>) -> Option<T> {
    slot.map(|slot| slot.value)
}

fn sky_colors(name: &str, keys: &[SkyKeyFile], checks: &mut Checks<'_>) -> ByHour<SkyColors> {
    let keys = (keys.iter())
        .map(|key| {
            let horizon = checks.color("horizon", &key.horizon);
            let lit = key.lit.as_ref();
            let colors = SkyColors {
                zenith: checks.color("zenith", &key.zenith),
                horizon,
                lit: lit.map_or(horizon, |lit| checks.color("lit", lit)),
            };
            (key.hour, colors)
        })
        .collect();
    checks.by_hour(name, keys)
}

fn open_light(keys: &[LightKeyFile], checks: &mut Checks<'_>) -> ByHour<OpenLight> {
    let keys = (keys.iter())
        .map(|key| {
            let level = checks.within("level", key.level, 0.0..=1.0);
            let at_new = key.at_new;
            let tint = key.tint.as_ref();
            let light = OpenLight {
                level,
                at_new: at_new.map_or(level, |least| checks.within("at_new", least, 0.0..=1.0)),
                tint: tint.map_or([255; 3], |tint| checks.color("tint", tint)),
            };
            (key.hour, light)
        })
        .collect();
    checks.by_hour("light", keys)
}

/// What every sky of `packs` looks like, by its name (`pack:stem`), each with what others add to it.
pub fn load_sky_looks<S: AsRef<str>>(
    packs: &[SkyPack<'_, S>],
) -> Result<BTreeMap<String, SkyLook>, LoadError> {
    let mut errors = Vec::new();
    let files = Files::<SkyLookFile>::read(packs, "assets/skies", &mut errors);
    let mut pieces: BTreeMap<&str, Pieces> = BTreeMap::new();
    for (name, file) in &files.skies {
        pieces.entry(name).or_default().add(file, &mut errors);
    }
    for file in &files.additions {
        match files.sky_of(file) {
            Ok(name) => {
                if let Some(look) = pieces.get_mut(name.as_str()) {
                    look.add(file, &mut errors);
                }
            }
            Err(error) => errors.extend(error),
        }
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    Ok((pieces.into_iter())
        .map(|(name, pieces)| (name.to_owned(), pieces.whole()))
        .collect())
}
