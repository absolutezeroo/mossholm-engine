//! Reads what the skies of a set of packs look like (`assets/skies/<name>.ron`), every error
//! collected.

mod changes;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

use self::changes::{BiomeLookFile, WeatherLookFile};
use super::changes::{Blend, LookChange, WeatherLook};
use super::{
    ByHour, CloudLook, Disc, FogLook, IMAGES, MAX_DISCS, MAX_HOUR_KEYS, MAX_PHASES, OpenLight, Rgb,
    SkyColors, SkyLook, Stars,
};
use crate::named::unique_names;
use crate::skies::slots::{Extends, Files, SkyPack, Slot, Written, problem};
use crate::skies::{MAX_SKY_BIOMES, MAX_WEATHERS};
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
    /// The level no biome and no weather takes the light under, 0 to 1: only the hour does. 0.1 when left out.
    light_least: Option<f32>,
    /// The light left where neither the sky nor a block lights, 0 to 1.
    darkness: Option<f32>,
    /// Where the fog is.
    fog: Option<FogFile>,
    /// What goes round the sky once a day, by a name of the author's: at most 8. The fog never covers
    /// them, the land does.
    #[serde(deserialize_with = "unique_names")]
    discs: BTreeMap<String, DiscFile>,
    /// The stars; none when left out.
    stars: Option<StarsFile>,
    /// The clouds; none when left out.
    clouds: Option<CloudsFile>,
    /// What a biome changes, by its name, `pack:name`: one the rules of the sky list, if only as `()`,
    /// for the player to be told where it is.
    #[serde(deserialize_with = "unique_names")]
    biomes: BTreeMap<String, BiomeLookFile>,
    /// How one biome gives way to the next.
    blend: Option<BlendFile>,
    /// What a weather looks like, by its name, `pack:name`: one of the rules of the sky.
    #[serde(deserialize_with = "unique_names")]
    weathers: BTreeMap<String, WeatherLookFile>,
}

/// How what one biome changes gives way to what the next does.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlendFile {
    /// How far around the player the biomes count, in blocks, 0 to 64: the nearer the more.
    #[serde(default = "blend_blocks")]
    blocks: f32,
    /// How long two thirds of a change take, in seconds, 0 to 30, however fast the player goes.
    #[serde(default = "blend_seconds")]
    seconds: f32,
}

fn blend_blocks() -> f32 {
    24.0
}

fn blend_seconds() -> f32 {
    1.5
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

/// A picture that goes round the sky once a day: it rises in the east and sets in the west.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiscFile {
    /// Its picture, `assets/textures/sky/<name>.png` of this pack, or `pack:name` for one of a pack it
    /// depends on. A square of at most 256 pixels a side, or `phases` of them side by side.
    texture: String,
    /// How large it is seen, in degrees: 0.5 to 45.
    #[serde(default = "disc_size")]
    size_degrees: f32,
    /// The hour at which it is highest, 0 to 24.
    #[serde(default = "disc_noon")]
    noon: f32,
    /// How far its path leans to the south, in degrees: -60 to 60. At 0 it goes overhead.
    #[serde(default)]
    tilt_degrees: f32,
    /// How many images its picture holds, 1 to 64, shown one after the other over the rules'
    /// `cycle_days`: the first is full and the middle one new, which `at_new` of the light follows. It
    /// changes when the disc is lowest. More than 1 for one disc of a sky at most.
    #[serde(default = "disc_phases")]
    phases: u16,
    /// Whether the horizon takes its `lit` colour on the side of this disc: one of a sky at most.
    #[serde(default)]
    leads: bool,
}

fn disc_size() -> f32 {
    8.0
}

fn disc_noon() -> f32 {
    12.0
}

fn disc_phases() -> u16 {
    1
}

/// The stars, which turn with the disc that leads.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StarsFile {
    /// How many, over the whole sky: at most 4096, and fewer when they are large.
    count: u16,
    /// How large each is seen, in degrees: 0.05 to 2.
    #[serde(default = "star_size")]
    size_degrees: f32,
    /// Another number, other places.
    #[serde(default)]
    seed: u32,
    /// Their colour; left out, white.
    #[serde(default)]
    color: Option<String>,
    /// How much of them is seen, 0 to 1, by hour: `(hour, share)`. Left out, all, always.
    #[serde(default)]
    shown: Option<Vec<(f32, f32)>>,
}

fn star_size() -> f32 {
    0.35
}

/// A layer of clouds: flat boxes on a grid that drifts with the world's clock, so everyone sees the same.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CloudsFile {
    /// The height of its underside, in blocks: -1024 to 4096.
    height: i16,
    /// How thick it is, in blocks: 0 (a sheet) to 32.
    #[serde(default = "cloud_thickness")]
    thickness: f32,
    /// The side of a cell of the grid, in blocks: 8 to 64.
    #[serde(default = "cloud_cell")]
    cell: u8,
    /// The share of the sky it covers, 0 to 1.
    #[serde(default = "cloud_cover")]
    cover: f32,
    /// How much it stands out from the sky behind it, 0 to 1.
    #[serde(default = "cloud_opacity")]
    opacity: f32,
    /// How fast it goes, in blocks a second: 0 to 20.
    #[serde(default = "cloud_speed")]
    speed: f32,
    /// Where it goes, in degrees: 0 north, 90 west, 180 south, 270 east.
    #[serde(default = "cloud_toward")]
    toward_degrees: f32,
    /// Another number, other clouds.
    #[serde(default)]
    seed: u32,
    /// Its colour seen from above, by hour: `(hour, "#rrggbb")`. Left out, white lit by the sky.
    #[serde(default)]
    color: Option<Vec<(f32, String)>>,
    /// How bright its underside is, 0 to 1 of that colour; its sides are between the two.
    #[serde(default = "cloud_underside")]
    underside: f32,
}

fn cloud_thickness() -> f32 {
    4.0
}

fn cloud_cell() -> u8 {
    16
}

fn cloud_cover() -> f32 {
    0.3
}

fn cloud_opacity() -> f32 {
    1.0
}

fn cloud_speed() -> f32 {
    0.8
}

fn cloud_toward() -> f32 {
    270.0
}

fn cloud_underside() -> f32 {
    0.8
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

    /// The name of a sound, `pack:name`: whether a pack has it is seen where sounds are played.
    fn sound(&mut self, name: String) -> Option<String> {
        if is_valid_name(&name) {
            return Some(name);
        }
        self.refuse(format!("`sound` is `{name}`, expected `pack:name`"));
        None
    }

    fn color(&mut self, name: &str, text: &str) -> Rgb {
        parse_hex_color(text).unwrap_or_else(|| {
            self.refuse(format!(
                "`{name}` is `{text}`, expected a colour `#rrggbb` (lowercase)"
            ));
            Rgb::default()
        })
    }

    /// The image `text` names in `file`, as `pack:name`.
    fn image(&mut self, text: &str, file: &File) -> String {
        let (pack, name) = match text.split_once(':') {
            Some((pack, _)) => (pack, text.to_owned()),
            None => (file.pack.as_str(), format!("{}:{text}", file.pack)),
        };
        if !is_valid_name(&name) {
            self.refuse(format!(
                "`{text}`: expected `name` or `pack:name`, a file of the pack's {IMAGES}"
            ));
        } else if !file.needs.contains(pack) {
            self.refuse(format!(
                "`{text}`: pack `{}` does not depend on `{pack}`",
                file.pack
            ));
        }
        name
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

    fn colors_by_hour(&mut self, name: &str, keys: &[(f32, String)]) -> ByHour<Rgb> {
        let keys = (keys.iter())
            .map(|(hour, color)| (*hour, self.color(name, color)))
            .collect();
        self.by_hour(name, keys)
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
    discs: BTreeMap<String, Slot<Disc>>,
    stars: Option<Slot<Stars>>,
    clouds: Option<Slot<CloudLook>>,
    biomes: BTreeMap<String, Slot<LookChange>>,
    blend: Option<Slot<Blend>>,
    weathers: BTreeMap<String, Slot<WeatherLook>>,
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
            discs,
            stars,
            clouds,
            biomes,
            blend,
            weathers,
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
        for (name, written) in discs {
            let at = file.at("disc", Some(name));
            let value = disc(written, file, &mut Checks { at: &at, errors });
            file.fill_named(&mut self.discs, name, at, value, errors);
        }
        if let Some(stars) = stars {
            let at = file.at("stars", None);
            let value = the_stars(stars, &mut Checks { at: &at, errors });
            file.fill(&mut self.stars, at, value, errors);
        }
        if let Some(clouds) = clouds {
            let at = file.at("clouds", None);
            let value = the_clouds(clouds, &mut Checks { at: &at, errors });
            file.fill(&mut self.clouds, at, value, errors);
        }
        for (name, written) in biomes {
            let at = file.at("biome", Some(name));
            let mut checks = Checks { at: &at, errors };
            if !is_valid_name(name) {
                checks.refuse("expected the name of a biome, `pack:name`".to_owned());
            }
            let value = written.read(&mut checks);
            file.fill_named(&mut self.biomes, name, at, value, errors);
        }
        for (name, written) in weathers {
            let at = file.at("weather", Some(name));
            let mut checks = Checks { at: &at, errors };
            if !is_valid_name(name) {
                checks.refuse("expected the name of a weather, `pack:name`".to_owned());
            }
            let value = written.read(file, &mut checks);
            file.fill_named(&mut self.weathers, name, at, value, errors);
        }
        if let Some(blend) = blend {
            let at = file.at("blend", None);
            let mut checks = Checks { at: &at, errors };
            let value = Blend {
                blocks: checks.within("blocks", blend.blocks, 0.0..=64.0),
                seconds: checks.within("seconds", blend.seconds, 0.0..=30.0),
            };
            file.fill(&mut self.blend, at, value, errors);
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

    /// What only the whole look can say wrong.
    fn check(&self, name: &str, errors: &mut Vec<ContentError>) {
        if self.discs.len() > MAX_DISCS {
            let discs = self.discs.len();
            errors.push(problem(name, format!("{discs} discs, at most {MAX_DISCS}")));
        }
        for (len, most, what) in [
            (self.biomes.len(), MAX_SKY_BIOMES, "biomes"),
            (self.weathers.len(), MAX_WEATHERS, "weathers"),
        ] {
            if len > most {
                errors.push(problem(name, format!("{len} {what}, at most {most}")));
            }
        }
        self.only_one("has phases", |disc| disc.phases > 1, errors);
        self.only_one("leads", |disc| disc.leads, errors);
    }

    fn only_one(&self, what: &str, does: fn(&Disc) -> bool, errors: &mut Vec<ContentError>) {
        let mut found = self.discs.values().filter(|slot| does(&slot.value));
        if let (Some(first), Some(second)) = (found.next(), found.next()) {
            let message = format!("{what}, as {} does: one disc of a sky at most", first.at);
            errors.push(problem(&second.at, message));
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
            discs: by_name(self.discs),
            stars: said(self.stars),
            clouds: said(self.clouds),
            biomes: by_name(self.biomes),
            blend: said(self.blend).unwrap_or(own.blend),
            weathers: by_name(self.weathers),
        }
    }
}

fn said<T>(slot: Option<Slot<T>>) -> Option<T> {
    slot.map(|slot| slot.value)
}

fn by_name<T>(slots: BTreeMap<String, Slot<T>>) -> Vec<(String, T)> {
    (slots.into_iter())
        .map(|(name, slot)| (name, slot.value))
        .collect()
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

fn disc(written: &DiscFile, file: &File, checks: &mut Checks<'_>) -> Disc {
    if !(1..=MAX_PHASES).contains(&written.phases) {
        let phases = written.phases;
        checks.refuse(format!("`phases` is {phases}, expected 1 to {MAX_PHASES}"));
    }
    Disc {
        texture: checks.image(&written.texture, file),
        size_degrees: checks.within("size_degrees", written.size_degrees, 0.5..=45.0),
        noon: checks.within("noon", written.noon, 0.0..=24.0),
        tilt_degrees: checks.within("tilt_degrees", written.tilt_degrees, -60.0..=60.0),
        phases: written.phases,
        leads: written.leads,
    }
}

fn the_stars(written: &StarsFile, checks: &mut Checks<'_>) -> Stars {
    let size_degrees = checks.within("size_degrees", written.size_degrees, 0.05..=2.0);
    let room = Stars::room(size_degrees);
    if written.count > room {
        let count = written.count;
        checks.refuse(format!(
            "{count} stars, at most {room} of {size_degrees} degrees"
        ));
    }
    let color = written.color.as_ref();
    let shown = written.shown.as_ref().map_or_else(
        || ByHour::constant(1.0),
        |keys| {
            let keys = (keys.iter())
                .map(|&(hour, share)| (hour, checks.within("shown", share, 0.0..=1.0)))
                .collect();
            checks.by_hour("shown", keys)
        },
    );
    Stars {
        count: written.count,
        size_degrees,
        seed: written.seed,
        color: color.map_or([255; 3], |color| checks.color("color", color)),
        shown,
    }
}

fn the_clouds(written: &CloudsFile, checks: &mut Checks<'_>) -> CloudLook {
    if !(-1024..=4096).contains(&written.height) {
        let height = written.height;
        checks.refuse(format!("`height` is {height}, expected -1024 to 4096"));
    }
    if !(8..=64).contains(&written.cell) {
        let cell = written.cell;
        checks.refuse(format!("`cell` is {cell}, expected 8 to 64"));
    }
    let color = (written.color.as_ref())
        .map(|keys| checks.colors_by_hour("color", keys))
        .unwrap_or_default();
    CloudLook {
        height: written.height,
        thickness: checks.within("thickness", written.thickness, 0.0..=32.0),
        cell: written.cell,
        cover: checks.within("cover", written.cover, 0.0..=1.0),
        opacity: checks.within("opacity", written.opacity, 0.0..=1.0),
        speed: checks.within("speed", written.speed, 0.0..=20.0),
        toward_degrees: checks.within("toward_degrees", written.toward_degrees, 0.0..=360.0),
        seed: written.seed,
        color,
        underside: checks.within("underside", written.underside, 0.0..=1.0),
    }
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
    for (name, pieces) in &pieces {
        pieces.check(name, &mut errors);
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    Ok((pieces.into_iter())
        .map(|(name, pieces)| (name.to_owned(), pieces.whole()))
        .collect())
}
