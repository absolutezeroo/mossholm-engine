//! Reads the rules of the skies of a set of packs (`world/skies/<name>.ron`), every error collected.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::rules::{biome_problems, day_problems, weather_problems};
use super::slots::{Extends, Files, SkyPack, Slot, Written, problem};
use super::{
    BiomeSky, MAX_SKY_BIOMES, MAX_WEATHERS, NamedPart, PackSkies, Precipitation, SkyRules,
    WeatherRules,
};
use crate::named::unique_names;
use crate::{ContentError, LoadError};

/// `world/skies/<name>.ron`: the rules of a sky, or what a pack adds to one. Every entry may be left out: a
/// sky without `day` is at noon for ever, one without `weathers` has none.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct SkyRulesFile {
    /// The sky this file adds to (`pack:name`), of this pack or of one it depends on; left out, this
    /// file is a sky of its own. What it writes then takes its place in that sky: a new weather, a
    /// new biome, or the whole entry of a pack this one depends on, replaced.
    extends: Option<String>,
    /// How long a day is, and how its hours pass.
    day: Option<DayFile>,
    /// The biomes that vary, by the name the land gives them. A look that varies a biome needs it
    /// here, if only as `()`.
    #[serde(deserialize_with = "unique_names")]
    biomes: BTreeMap<String, BiomeSkyFile>,
    /// The weather a world begins with (`pack:name`), needed if there are weathers.
    first_weather: Option<String>,
    /// The weathers, by name (`pack:name`).
    #[serde(deserialize_with = "unique_names")]
    weathers: BTreeMap<String, WeatherFile>,
    /// How much light falls from the open sky as the hours go by, for the creatures: those that ask for it (`lit`),
    /// that see less far in the dark, or that come in some light only. Left out, 4 of 15 at night, from 19.5 to 5, and
    /// all of it from 7.5 to 17. What is drawn is for the look of the sky to say.
    daylight: Option<DaylightFile>,
}

/// How much light falls from the open sky, from 0 to 15, as the hours go by.
///
/// ```ron
/// // A bright night, gone early
/// daylight: (night: 8, dawn: (3.5, 5), dusk: (19, 22))
/// ```
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DaylightFile {
    /// What falls at night, 0 to 15; by day, it is 15.
    #[serde(default = "a_dark_night")]
    night: u8,
    /// The hour from which it grows and the one from which it is whole, 0 to 24, the first before the second; 5 and 7.5
    /// when left out.
    #[serde(default)]
    dawn: Option<(f64, f64)>,
    /// The hour from which it fades and the one from which it is night, not before the end of `dawn`; 17 and 19.5 when
    /// left out.
    #[serde(default)]
    dusk: Option<(f64, f64)>,
}

const fn a_dark_night() -> u8 {
    4
}

/// How much light falls from the open sky as the hours go by, as the server counts it: the clients draw what the
/// sky's look says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Daylight {
    /// What falls at night, from 0 to 15; by day, all of it.
    pub night: u8,
    /// The hour from which it grows and the one from which it is whole, in thousandths.
    pub dawn: (u16, u16),
    /// The hour from which it fades and the one from which it is night, in thousandths.
    pub dusk: (u16, u16),
}

impl Daylight {
    /// That of a sky that says nothing of it, and of a world without a sky.
    pub const DEFAULT: Self = Self {
        night: a_dark_night(),
        dawn: (5_000, 7_500),
        dusk: (17_000, 19_500),
    };

    fn problems(self) -> Vec<&'static str> {
        let Self { night, dawn, dusk } = self;
        let mut found = Vec::new();
        if night > game_voxel::light::MAX_LIGHT_LEVEL {
            found.push("a `night` past 15");
        }
        if dawn.0 >= dawn.1 || dawn.1 > dusk.0 || dusk.0 >= dusk.1 || dusk.1 > 24_000 {
            found.push(
                "expected the two hours of `dawn` then the two of `dusk`, from 0 to 24, each after the one before it",
            );
        }
        found
    }
}

impl Default for Daylight {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl From<DaylightFile> for Daylight {
    fn from(file: DaylightFile) -> Self {
        let hours = |(from, to): (f64, f64)| (thousandths(from), thousandths(to));
        Self {
            night: file.night,
            dawn: file.dawn.map_or(Self::DEFAULT.dawn, hours),
            dusk: file.dusk.map_or(Self::DEFAULT.dusk, hours),
        }
    }
}

/// What `load_skies` reads.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LoadedSkies {
    pub skies: PackSkies,
    /// That of the sky worlds have, for the server alone.
    pub daylight: Daylight,
}

/// How the hours of a day pass.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DayFile {
    /// The parts of the day, 1 to 8, each from its hour to the next's: a minute to a week in all.
    parts: Vec<DayPartFile>,
    /// The hour a new world begins at; left out, the first part's.
    #[serde(default)]
    starts_at: Option<f64>,
    /// How many days until the sky is what it was, for a disc with phases: 1 to 64.
    #[serde(default = "one_day")]
    cycle_days: u8,
}

const fn one_day() -> u8 {
    1
}

/// A part of the day.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DayPartFile {
    /// What commands call it: `[a-z0-9_]+`, once in the day.
    name: String,
    /// The hour it begins at, on a clock of 24 hours, by thousandths; later than the part before it.
    from: f64,
    /// The real seconds it lasts, 1 to 86,400: its hours pass evenly over them.
    lasts_s: u32,
}

/// What a sky says of a biome.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct BiomeSkyFile {
    /// What falls there when something does: `warm`, `cold` or `nothing`.
    precipitation: Precipitation,
    /// The height, in blocks, from which it falls cold where it falls warm: -512 to 512.
    cold_above: Option<i16>,
}

/// The rules of a weather.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WeatherFile {
    /// How long it lasts, in seconds: the least and the most, 60 to 7,200.
    lasts_s: (u16, u16),
    /// How long it takes to come, in seconds: 1 to 600, and no more than the least it lasts.
    #[serde(default = "a_minute")]
    comes_s: u16,
    /// How much falls from the sky, 0 to 1.
    #[serde(default)]
    precipitation: f64,
    /// The weathers it may come after, each with a weight of 1 to 1,000: how often, beside the others
    /// that may. One that no other comes after gives way to the first weather.
    #[serde(default, deserialize_with = "unique_names")]
    after: BTreeMap<String, u16>,
}

const fn a_minute() -> u16 {
    60
}

impl Extends for SkyRulesFile {
    fn extends(&self) -> Option<&str> {
        self.extends.as_deref()
    }
}

/// `value` in thousandths. What is no number, or past what 16 bits hold, is their largest, which no
/// range allows.
fn thousandths(value: f64) -> u16 {
    let thousandths = (value * 1_000.0).round();
    if (0.0..f64::from(u16::MAX)).contains(&thousandths) {
        // A whole number, just compared to the range.
        thousandths as u16
    } else {
        u16::MAX
    }
}

struct Day {
    parts: Vec<NamedPart>,
    starts_at: u16,
    cycle_days: u8,
}

/// A weather, with what it comes after still by name.
struct NamedWeather {
    rules: WeatherRules,
    after: BTreeMap<String, u16>,
}

/// A sky being put together.
#[derive(Default)]
struct Pieces {
    day: Option<Slot<Day>>,
    biomes: BTreeMap<String, Slot<BiomeSky>>,
    first_weather: Option<Slot<String>>,
    weathers: BTreeMap<String, Slot<NamedWeather>>,
    daylight: Option<Slot<Daylight>>,
}

impl Pieces {
    /// Puts what `file` writes in its slots.
    fn add(&mut self, file: &Written<SkyRulesFile>, errors: &mut Vec<ContentError>) {
        let SkyRulesFile {
            extends: _,
            day,
            biomes,
            first_weather,
            weathers,
            daylight,
        } = &file.read;
        if let Some(day) = day {
            let parts: Vec<NamedPart> = (day.parts.iter())
                .map(|part| NamedPart {
                    name: part.name.clone(),
                    from: thousandths(part.from),
                    lasts_s: part.lasts_s,
                })
                .collect();
            let first = parts.first().map_or(0, |part| part.from);
            let day = Day {
                parts,
                starts_at: day.starts_at.map_or(first, thousandths),
                cycle_days: day.cycle_days,
            };
            if day.parts.is_empty() {
                errors.push(problem(&file.at("day.parts", None), "expected a part"));
            }
            for (at, message) in day_problems(&day.parts, day.starts_at, day.cycle_days) {
                errors.push(problem(&file.at(&at, None), message));
            }
            file.fill(&mut self.day, file.at("day", None), day, errors);
        }
        if let Some(daylight) = *daylight {
            let (at, daylight) = (file.at("daylight", None), Daylight::from(daylight));
            let found = daylight.problems();
            errors.extend(found.into_iter().map(|message| problem(&at, message)));
            file.fill(&mut self.daylight, at, daylight, errors);
        }
        for (name, biome) in biomes {
            let at = file.at("biome", Some(name));
            let biome = BiomeSky {
                precipitation: biome.precipitation,
                cold_above: biome.cold_above,
            };
            let found = biome_problems(name, biome);
            errors.extend(found.into_iter().map(|message| problem(&at, message)));
            file.fill_named(&mut self.biomes, name, at, biome, errors);
        }
        if let Some(name) = first_weather {
            let at = file.at("first_weather", None);
            file.fill(&mut self.first_weather, at, name.clone(), errors);
        }
        for (name, weather) in weathers {
            let at = file.at("weather", Some(name));
            // By name until every weather is known: the weights alone are judged here.
            let after = (0_u8..=u8::MAX).zip(weather.after.values().copied());
            let mut rules = WeatherRules {
                lasts_s: weather.lasts_s,
                comes_s: weather.comes_s,
                precipitation: thousandths(weather.precipitation),
                after: after.collect(),
            };
            let found = weather_problems(name, &rules);
            errors.extend(found.into_iter().map(|message| problem(&at, message)));
            rules.after.clear();
            let after = weather.after.clone();
            let weather = NamedWeather { rules, after };
            file.fill_named(&mut self.weathers, name, at, weather, errors);
        }
    }

    /// The rules of the sky written in `file`, everything added.
    fn whole(self, file: &str, errors: &mut Vec<ContentError>) -> SkyRules {
        for (len, most, what) in [
            (self.biomes.len(), MAX_SKY_BIOMES, "biomes"),
            (self.weathers.len(), MAX_WEATHERS, "weathers"),
        ] {
            if len > most {
                let message = format!("{len} {what} with what other packs add, at most {most}");
                errors.push(problem(file, message));
            }
        }
        // Their numbers: past `MAX_WEATHERS` there is an error already.
        let numbers: BTreeMap<String, u8> =
            self.weathers.keys().cloned().zip(0..=u8::MAX).collect();
        let begins = self.first_weather.is_some();
        let mut number = |name: &str, at: &str| {
            let found = numbers.get(name).copied();
            if found.is_none() {
                errors.push(problem(at, format!("this sky has no weather `{name}`")));
            }
            found
        };
        let first_weather = (self.first_weather).and_then(|slot| number(&slot.value, &slot.at));
        let mut weathers = Vec::with_capacity(self.weathers.len());
        for (name, slot) in self.weathers {
            let NamedWeather { mut rules, after } = slot.value;
            rules.after = (after.iter())
                .filter_map(|(name, weight)| Some((number(name, &slot.at)?, *weight)))
                .collect();
            weathers.push((name, rules));
        }
        let clean = errors.is_empty();
        let mut rules = SkyRules {
            biomes: (self.biomes.into_iter())
                .map(|(name, slot)| (name, slot.value))
                .collect(),
            first_weather,
            weathers,
            ..SkyRules::default()
        };
        if let Some(Slot { value: day, .. }) = self.day {
            rules.parts = day.parts;
            rules.starts_at = day.starts_at;
            rules.cycle_days = day.cycle_days;
        }
        if !begins && !rules.weathers.is_empty() {
            let message = "a sky with weathers needs a `first_weather`";
            errors.push(problem(file, message));
        } else if clean {
            for name in rules.unreachable() {
                let message = format!("weather `{name}` never comes: nothing it is `after` does");
                errors.push(problem(file, message));
            }
        }
        rules
    }
}

/// Every sky of `packs`, each with what others add to it, and the one the game pack gives worlds
/// (`world_sky`), with its light.
pub fn load_skies<S: AsRef<str>>(packs: &[SkyPack<'_, S>]) -> Result<LoadedSkies, LoadError> {
    let mut errors = Vec::new();
    let files = Files::<SkyRulesFile>::read(packs, "world/skies", &mut errors);
    let mut pieces: BTreeMap<&str, Pieces> = BTreeMap::new();
    for (name, file) in &files.skies {
        let mut sky = Pieces::default();
        sky.add(file, &mut errors);
        pieces.insert(name, sky);
    }
    for file in &files.additions {
        match files.sky_of(file) {
            Ok(name) => {
                if let Some(sky) = pieces.get_mut(name.as_str()) {
                    sky.add(file, &mut errors);
                }
            }
            Err(error) => errors.extend(error),
        }
    }
    let lights: BTreeMap<String, Daylight> = (pieces.iter())
        .filter_map(|(name, pieces)| Some(((*name).to_owned(), pieces.daylight.as_ref()?.value)))
        .collect();
    let skies: Vec<(String, SkyRules)> = (pieces.into_iter())
        .map(|(name, pieces)| {
            let file = files
                .skies
                .get(name)
                .map_or(name, |file| file.file.as_str());
            (name.to_owned(), pieces.whole(file, &mut errors))
        })
        .collect();
    let mut world = None;
    // A game built on another comes after it, as packs are loaded: its own choice wins.
    for pack in packs {
        let Some(stem) = &pack.manifest.world_sky else {
            continue;
        };
        let name = format!("{}:{stem}", pack.manifest.id);
        let place = skies.iter().position(|(sky, _)| *sky == name);
        world = place.and_then(|index| u16::try_from(index).ok());
        if world.is_none() && !files.broken.contains(&name) {
            errors.push(problem(
                &format!("{}/pack.ron", pack.dir),
                format!("`world_sky: \"{stem}\"`: the pack has no sky `world/skies/{stem}.ron`"),
            ));
        }
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let skies = PackSkies::new(skies, world)
        .map_err(|error| LoadError::Invalid(vec![problem("skies", error.to_string())]))?;
    let daylight = (skies.world()).and_then(|(name, _)| lights.get(name).copied());
    Ok(LoadedSkies {
        daylight: daylight.unwrap_or_default(),
        skies,
    })
}
