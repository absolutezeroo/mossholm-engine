//! The rules of a sky once its files are put together, in integers, as they travel in the snapshot;
//! and what holds for them, whoever wrote them: a pack or a server that may be hostile.

use game_voxel::registry::{MAX_BLOCK_NAME_LEN, is_valid_name, is_valid_name_part};
use serde::{Deserialize, Serialize};

use super::{MAX_PART_NAME_BYTES, MAX_SKIES, MAX_SKY_BIOMES, MAX_SKY_PARTS, MAX_WEATHERS};

/// The thousandths of an hour a clock has.
const CLOCK: u16 = 24_000;
/// How long a part may last, in seconds.
const PART_S: std::ops::RangeInclusive<u32> = 1..=86_400;
/// How long a whole day may last, in seconds: a minute to a week.
const DAY_S: std::ops::RangeInclusive<u32> = 60..=604_800;
/// The days after which the sky is what it was.
const CYCLE_DAYS: std::ops::RangeInclusive<u8> = 1..=64;
/// The heights a biome may change at.
const HEIGHTS: std::ops::RangeInclusive<i16> = -512..=512;
/// How long a weather may last, in seconds.
const LASTS_S: std::ops::RangeInclusive<u16> = 60..=7_200;
/// How long it may take to come, in seconds.
const COMES_S: std::ops::RangeInclusive<u16> = 1..=600;
/// All that may fall, in thousandths.
const WHOLE: u16 = 1_000;
/// The weights of what a weather comes after.
const WEIGHTS: std::ops::RangeInclusive<u16> = 1..=1_000;

/// The rules of a sky.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct SkyRules {
    /// The parts of the day, from its first; none: it is always noon.
    pub parts: Vec<NamedPart>,
    /// The hour a new world begins at, in thousandths.
    pub starts_at: u16,
    /// The days after which the sky is what it was.
    pub cycle_days: u8,
    /// The biomes that vary, by name. A chunk names its biomes by their place here, from 1.
    pub biomes: Vec<(String, BiomeSky)>,
    /// The weather of a new world, by its place in `weathers`.
    pub first_weather: Option<u8>,
    /// The weathers, by name.
    pub weathers: Vec<(String, WeatherRules)>,
}

impl Default for SkyRules {
    /// Always noon, no weather.
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            starts_at: CLOCK / 2,
            cycle_days: 1,
            biomes: Vec::new(),
            first_weather: None,
            weathers: Vec::new(),
        }
    }
}

/// A part of the day.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct NamedPart {
    pub name: String,
    /// The hour it begins at, in thousandths.
    pub from: u16,
    /// The real seconds it lasts, its hours spread evenly over them.
    pub lasts_s: u32,
}

/// How what falls from the sky is there.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Precipitation {
    /// What a weather's look draws as `warm`.
    #[default]
    Warm,
    /// What it draws as `cold`.
    Cold,
    /// Nothing falls, whatever the weather.
    Nothing,
}

/// What a sky says of a biome.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize)]
pub struct BiomeSky {
    pub precipitation: Precipitation,
    /// The height, in blocks, from which what falls warm falls cold.
    pub cold_above: Option<i16>,
}

/// The rules of a weather.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct WeatherRules {
    /// The seconds it lasts, the least and the most.
    pub lasts_s: (u16, u16),
    /// The seconds it takes to come.
    pub comes_s: u16,
    /// How much falls, in thousandths of the most there is.
    pub precipitation: u16,
    /// What it comes after, by their place in [`SkyRules::weathers`], and how often.
    pub after: Vec<(u8, u16)>,
}

/// What is wrong with the parts of a day, and with the hours beside them: where, then why.
pub(super) fn day_problems(
    parts: &[NamedPart],
    starts_at: u16,
    cycle_days: u8,
) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut problem = |at: &str, message: String| found.push((at.to_owned(), message));
    if parts.len() > MAX_SKY_PARTS {
        let message = format!("{} parts, at most {MAX_SKY_PARTS}", parts.len());
        problem("day.parts", message);
    }
    for (index, part) in parts.iter().enumerate() {
        let at = |field: &str| format!("day.parts[{index}].{field}");
        if part.name.len() > MAX_PART_NAME_BYTES || !is_valid_name_part(&part.name) {
            let message =
                format!("expected 1 to {MAX_PART_NAME_BYTES} characters of `a-z`, `0-9` and `_`");
            problem(&at("name"), message);
        }
        if parts
            .iter()
            .take(index)
            .any(|before| before.name == part.name)
        {
            problem(&at("name"), format!("`{}` is already a part", part.name));
        }
        if part.from >= CLOCK {
            problem(&at("from"), "expected an hour, 0 to under 24".to_owned());
        }
        let before = index.checked_sub(1).and_then(|before| parts.get(before));
        if before.is_some_and(|before| before.from >= part.from) {
            let message = "expected a later hour than the part before it".to_owned();
            problem(&at("from"), message);
        }
        if !PART_S.contains(&part.lasts_s) {
            let (least, most) = PART_S.into_inner();
            problem(&at("lasts_s"), format!("expected {least} to {most}"));
        }
    }
    let whole = parts
        .iter()
        .fold(0_u32, |whole, part| whole.saturating_add(part.lasts_s));
    if !parts.is_empty() && !DAY_S.contains(&whole) {
        let (least, most) = DAY_S.into_inner();
        let message = format!("a day of {whole} s, expected {least} to {most}");
        problem("day.parts", message);
    }
    if starts_at >= CLOCK {
        problem(
            "day.starts_at",
            "expected an hour, 0 to under 24".to_owned(),
        );
    }
    if !CYCLE_DAYS.contains(&cycle_days) {
        let (least, most) = CYCLE_DAYS.into_inner();
        problem("day.cycle_days", format!("expected {least} to {most}"));
    }
    found
}

/// What is wrong with what a sky says of the biome `name`.
pub(super) fn biome_problems(name: &str, biome: BiomeSky) -> Vec<String> {
    let mut found = Vec::new();
    if !is_valid_name(name) || name.len() > MAX_BLOCK_NAME_LEN {
        found.push("expected `namespace:name`".to_owned());
    }
    if let Some(height) = biome.cold_above {
        if !HEIGHTS.contains(&height) {
            let (least, most) = HEIGHTS.into_inner();
            found.push(format!(
                "a `cold_above` of {height}, expected {least} to {most}"
            ));
        }
        if biome.precipitation != Precipitation::Warm {
            found.push("`cold_above` is for a biome where `warm` falls".to_owned());
        }
    }
    found
}

/// What is wrong with the weather `name`, but for what it comes after ([`SkyRules::problem`]).
pub(super) fn weather_problems(name: &str, weather: &WeatherRules) -> Vec<String> {
    let mut found = Vec::new();
    if !is_valid_name(name) || name.len() > MAX_BLOCK_NAME_LEN {
        found.push("expected `namespace:name`".to_owned());
    }
    let (least, most) = weather.lasts_s;
    if !LASTS_S.contains(&least) || !LASTS_S.contains(&most) || least > most {
        let (low, high) = LASTS_S.into_inner();
        found.push(format!(
            "`lasts_s: ({least}, {most})`, expected the least then the most, {low} to {high}"
        ));
    }
    if !COMES_S.contains(&weather.comes_s) || weather.comes_s > least {
        let (low, high) = COMES_S.into_inner();
        found.push(format!(
            "a `comes_s` of {}, expected {low} to {high}, and no more than it lasts",
            weather.comes_s
        ));
    }
    if weather.precipitation > WHOLE {
        found.push("a `precipitation` past 1".to_owned());
    }
    if let Some((_, weight)) = (weather.after.iter()).find(|(_, weight)| !WEIGHTS.contains(weight))
    {
        let (low, high) = WEIGHTS.into_inner();
        found.push(format!("a weight of {weight}, expected {low} to {high}"));
    }
    found
}

impl SkyRules {
    /// The number of the biome `name` on the wire: its place in [`Self::biomes`], from 1; 0 for one
    /// that is not there.
    #[must_use]
    pub fn biome_number(&self, name: &str) -> u8 {
        (1..=u8::MAX)
            .zip(&self.biomes)
            .find(|(_, (biome, _))| biome == name)
            .map_or(0, |(number, _)| number)
    }

    /// What the biome of a number is; `None` for 0 and past the list.
    #[must_use]
    pub fn biome(&self, number: u8) -> Option<&(String, BiomeSky)> {
        self.biomes.get(usize::from(number.checked_sub(1)?))
    }

    /// What may come after the weather `of`, with how often: the first weather where none says it
    /// does, so that a pack may add one without changing those of others.
    #[must_use]
    pub fn successors(&self, of: u8) -> Vec<(u8, u16)> {
        let mut found: Vec<(u8, u16)> = (0..=u8::MAX)
            .zip(&self.weathers)
            .filter_map(|(index, (_, weather))| {
                let (_, weight) = weather.after.iter().find(|(after, _)| *after == of)?;
                Some((index, *weight))
            })
            .collect();
        if found.is_empty() {
            found.extend(self.first_weather.map(|first| (first, 1)));
        }
        found
    }

    /// The weathers that never come.
    pub(super) fn unreachable(&self) -> Vec<&str> {
        let mut seen = vec![false; self.weathers.len()];
        let mut left: Vec<u8> = self.first_weather.into_iter().collect();
        while let Some(weather) = left.pop() {
            match seen.get_mut(usize::from(weather)) {
                Some(seen) if !*seen => *seen = true,
                _ => continue,
            }
            left.extend(self.successors(weather).into_iter().map(|(next, _)| next));
        }
        (self.weathers.iter())
            .zip(seen)
            .filter(|(_, seen)| !seen)
            .map(|((name, _), _)| name.as_str())
            .collect()
    }

    /// The first thing wrong with these rules, if anything is: for those that no loader of ours put
    /// together.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        for (len, most, what) in [
            (self.biomes.len(), MAX_SKY_BIOMES, "biomes"),
            (self.weathers.len(), MAX_WEATHERS, "weathers"),
        ] {
            if len > most {
                return Some(format!("{len} {what}, at most {most}"));
            }
        }
        let days = day_problems(&self.parts, self.starts_at, self.cycle_days);
        if let Some((at, message)) = days.first() {
            return Some(format!("{at}: {message}"));
        }
        let biomes = self.biomes.iter();
        let found = biomes.flat_map(|(name, biome)| biome_problems(name, *biome));
        let weathers = self.weathers.iter();
        let mut found =
            found.chain(weathers.flat_map(|(name, weather)| weather_problems(name, weather)));
        if let Some(message) = found.next() {
            return Some(message);
        }
        // Each once, in their order.
        if !self.biomes.is_sorted_by(|(a, _), (b, _)| a < b)
            || !self.weathers.is_sorted_by(|(a, _), (b, _)| a < b)
        {
            return Some("names out of order, or written twice".to_owned());
        }
        let listed = |index: u8| usize::from(index) < self.weathers.len();
        let first = match self.first_weather {
            Some(first) => listed(first),
            None => self.weathers.is_empty(),
        };
        let after = (self.weathers.iter()).all(|(_, weather)| {
            weather.after.is_sorted_by(|(a, _), (b, _)| a < b)
                && weather.after.iter().all(|(index, _)| listed(*index))
        });
        if !first || !after {
            return Some("a weather that is not listed".to_owned());
        }
        let never = self.unreachable();
        never
            .first()
            .map(|name| format!("weather `{name}` never comes"))
    }

    /// What it says, value by value, for the content report.
    #[must_use]
    pub fn said(&self) -> Vec<(String, String)> {
        let hour = |thousandths: u16| f64::from(thousandths) / 1_000.0;
        let named = |index: u8| {
            let weather = self.weathers.get(usize::from(index));
            weather.map_or("?", |(name, _)| name.as_str())
        };
        let mut said = vec![
            ("starts_at".to_owned(), hour(self.starts_at).to_string()),
            ("cycle_days".to_owned(), self.cycle_days.to_string()),
        ];
        said.extend(self.parts.iter().map(|part| {
            let value = format!("from {}, {} s", hour(part.from), part.lasts_s);
            (format!("part {}", part.name), value)
        }));
        said.extend(self.biomes.iter().map(|(name, biome)| {
            let falls = match biome.precipitation {
                Precipitation::Warm => "warm",
                Precipitation::Cold => "cold",
                Precipitation::Nothing => "nothing",
            };
            let above = biome
                .cold_above
                .map(|height| format!(", cold above {height}"));
            let value = format!("{falls}{}", above.unwrap_or_default());
            (format!("biome {name}"), value)
        }));
        if let Some(first) = self.first_weather {
            said.push(("first_weather".to_owned(), named(first).to_owned()));
        }
        said.extend(self.weathers.iter().map(|(name, weather)| {
            let after: Vec<String> = (weather.after.iter())
                .map(|&(index, weight)| format!("{} {weight}", named(index)))
                .collect();
            let (least, most) = weather.lasts_s;
            let value = format!(
                "{least} to {most} s, comes in {} s, falls {}, after {}",
                weather.comes_s,
                f64::from(weather.precipitation) / f64::from(WHOLE),
                after.join(", ")
            );
            (format!("weather {name}"), value)
        }));
        said
    }
}

/// The skies of a set of packs.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackSkies {
    /// Each with its name (`pack:stem`), sorted by it.
    skies: Vec<(String, SkyRules)>,
    /// The one worlds have, by its place in `skies`; a fixed sky without.
    world: Option<u16>,
}

/// Why a list of skies is none (a snapshot's, from a server that may be hostile).
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum PackSkiesError {
    #[error("{0} skies, at most {MAX_SKIES}")]
    TooMany(usize),
    #[error("`{0}` is no name of a sky, or is not after the one before it")]
    Name(String),
    #[error("sky `{name}`: {problem}")]
    Rules { name: String, problem: String },
    #[error("worlds have sky {0}, which is not listed")]
    World(u16),
}

impl PackSkies {
    /// These skies if they are sorted, each named once and what its rules say possible, and the
    /// worlds' is one of them.
    pub fn new(skies: Vec<(String, SkyRules)>, world: Option<u16>) -> Result<Self, PackSkiesError> {
        if skies.len() > MAX_SKIES {
            return Err(PackSkiesError::TooMany(skies.len()));
        }
        let mut before: Option<&str> = None;
        for (name, rules) in &skies {
            if !is_valid_name(name)
                || name.len() > MAX_BLOCK_NAME_LEN
                || before.is_some_and(|before| before >= name.as_str())
            {
                return Err(PackSkiesError::Name(name.clone()));
            }
            if let Some(problem) = rules.problem() {
                let name = name.clone();
                return Err(PackSkiesError::Rules { name, problem });
            }
            before = Some(name);
        }
        match world {
            Some(index) if usize::from(index) >= skies.len() => Err(PackSkiesError::World(index)),
            _ => Ok(Self { skies, world }),
        }
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &SkyRules)> {
        (self.skies.iter()).map(|(name, rules)| (name.as_str(), rules))
    }

    /// The place among [`Self::iter`] of the sky of a world.
    #[must_use]
    pub const fn world_index(&self) -> Option<u16> {
        self.world
    }

    /// The sky at `place` among [`Self::iter`] is over the world from now on, or none: for a client that is shown one
    /// land after another. A place that is none of theirs is none.
    pub fn show(&mut self, place: Option<u16>) {
        self.world = place.filter(|&place| usize::from(place) < self.skies.len());
    }

    /// The sky of a world, with its name; `None`: no pack gives one.
    #[must_use]
    pub fn world(&self) -> Option<(&str, &SkyRules)> {
        self.at(self.world?)
    }

    /// The sky at `place` among [`Self::iter`], with its name.
    #[must_use]
    pub fn at(&self, place: u16) -> Option<(&str, &SkyRules)> {
        self.iter().nth(usize::from(place))
    }

    /// The place among [`Self::iter`] of the sky `name`.
    #[must_use]
    pub fn place_of(&self, name: &str) -> Option<u16> {
        let place = (self.skies).binary_search_by(|(other, _)| other.as_str().cmp(name));
        place.ok().and_then(|place| u16::try_from(place).ok())
    }
}
