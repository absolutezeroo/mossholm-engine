//! `worldgen.ron`: the world generator's settings (noises, splines, density band, biomes) as
//! plain data. `game_worldgen` turns them into a generator; this module only parses and
//! validates them. Format rationale: ADR 0015, report "Voxel procedural generation design".

use std::collections::BTreeSet;

use game_voxel::{BlockRegistry, FluidState, is_valid_name};
use serde::Deserialize;

use crate::{ContentError, LoadError, ParseError, parse_ron};

mod caves;
mod features;
mod fragments;
mod programs;

pub use caves::{
    CaveBand, CaveBiome, CaveClimate, CaveColumn, CaveCover, CaveDepth, CaveEntrances,
    CaveFormation, CaveLength, CavePatches, CavePools, CaveRegion, CaveScatter, CaveSettings,
    CaveSurface, CaveTerm, ENTRANCE_CELLS, MAX_CAVE_BIOMES, MAX_CAVE_CLEARANCE, MAX_CAVE_COLUMNS,
    MAX_CAVE_DEPTH, MAX_CAVE_FORMATIONS, MAX_CAVE_SCATTERS, MAX_CAVE_TAPER, MAX_CAVE_TERMS,
    MAX_COLUMN_LENGTH, MAX_ENTRANCE_DEPTH, MAX_ENTRANCE_RADIUS, MAX_ENTRANCE_SEARCH,
    MAX_FORMATION_RADIUS, MAX_GLOW_CHANCE, MIN_CAVE_WAVELENGTH, PoolSurfaces, cave_floor,
    column_reach,
};
pub use features::{
    Bump, ClimateFit, FeatureCover, FeatureKind, FeaturePlacement, FeatureSettings, GRID_CELLS,
    Groves, KindBounds, KindWeight, MAX_DITHER, MAX_FEATURE_CELLS, MAX_FEATURE_HEIGHT,
    MAX_FEATURE_REACH, MAX_STEM_REACH, Span, cover_offsets, decoded_library, stem_states,
};
pub use fragments::{FragmentSource, WorldgenFragment, merge_worldgen};
pub use programs::grow::{GrowthKit, RootKit, grow_program};
pub use programs::{
    MAX_FORK_DEPTH, MAX_PROGRAM_CELLS, MAX_PROGRAM_LEN, ProgramCell, ProgramError, decode_program,
    decode_program_turned, encode_program, program_bounds,
};

/// At most this many biomes: the generator stores a biome as a `u8` index.
pub const MAX_BIOMES: usize = 256;
/// At most this many octaves per noise (cost grows linearly, detail vanishes beyond that).
pub const MAX_OCTAVES: u32 = 16;
/// At most this many surface blocks (top + filler) per column: the generator scans this far
/// above each chunk to find the air that decides the layers.
pub const MAX_SURFACE_DEPTH: i32 = 32;
/// At most this many floor layers: the floor stays inside the world's lowest chunk.
pub const MAX_FLOOR_LAYERS: i32 = 32;
// The validation messages spell these program_bounds out ("1 to 16", "1 to 32", "at most 256 biomes",
// `&'static str`): changing a constant must change its message too.
const _: () = assert!(
    MAX_BIOMES == 256 && MAX_OCTAVES == 16 && MAX_SURFACE_DEPTH == 32 && MAX_FLOOR_LAYERS == 32
);

/// Contents of `worldgen.ron`. Shortened example (the shipped file has every field):
///
/// ```ron
/// (
///     version: 1,
///     sea_level: 0,
///     default_block: "ns:base",
///     shore_block: "ns:shore",
///     surface_depth: 4,
///     floor: Some((block: "ns:floor", max_layers: 3, salt: "ns:floor")),
///     noises: (
///         continentalness: (salt: "core:continentalness", period: 1024.0, octaves: 3, gain: 0.5, lacunarity: 2.0),
///         // erosion, temperature, humidity, detail, density: same shape
///     ),
///     splines: (
///         base_height: (input: continentalness, points: [(x: -1.0, y: -48.0), (x: 1.0, y: 48.0)]),
///         roughness: (input: erosion, points: [(x: -1.0, y: 72.0), (x: 1.0, y: 3.0)]),
///     ),
///     density: (amplitude_scale: 0.005, y_scale: 0.5),
///     biomes: [
///         (name: "ns:biome", climate: (temperature: 0.0, humidity: 0.1, erosion: 0.2),
///          top: "ns:top", filler: "ns:filler"),
///     ],
///     // Optional (step W5): feature species and where they are placed (`FeatureSettings`).
///     features: (programs: {}, kinds: [], placements: []),
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldgenSettings {
    /// Version of this parameter set. Bump it on any change that alters generated chunks:
    /// chunks already generated (persisted) are never regenerated, so a world will record
    /// the version its terrain came from.
    pub version: u32,
    /// Columns whose top block is at most `sea_level + 1` get shore blocks (`shore_block`).
    pub sea_level: i32,
    /// The fluid lying in terrain air up to `sea_level` (ADR 0047); left out, none: the world is
    /// dry, exactly as before seas existed.
    #[serde(default)]
    pub sea: Option<SeaSettings>,
    /// Solid terrain below the surface layers, by name.
    pub default_block: String,
    /// Top and filler of columns whose top block is at most `sea_level + 1`, by name.
    pub shore_block: String,
    /// A solid block right under air is its biome's `top`, the next `surface_depth - 1`
    /// solid blocks its `filler`. 1 to [`MAX_SURFACE_DEPTH`].
    pub surface_depth: i32,
    /// World floor; `None` for none (the floor is then `default_block`). Its former key is
    /// still read: the `world.ron` of a world made before the rename keeps its settings.
    #[serde(alias = "bedrock")]
    pub floor: Option<FloorSettings>,
    pub noises: Noises,
    pub splines: Splines,
    pub density: DensitySettings,
    /// Nearest climate point wins; on a tie, the first in this list.
    pub biomes: Vec<BiomeSettings>,
    /// Features (ADR 0015 amendment of 2026-12-20, step W5); left out, none.
    #[serde(default)]
    pub features: FeatureSettings,
    /// Caves (ADR 0015 caves amendment, `docs/specs/caves.md`); left out, none: chunks are the
    /// terrain alone, as before caves existed.
    #[serde(default)]
    pub caves: Option<CaveSettings>,
}

impl WorldgenSettings {
    /// These settings with every block name replaced by the canonical key of the state it names
    /// in `registry` (step B1-4b): a world's snapshot written with a former pack id's
    /// `old:block` and a pack saying `ns:block` compare equal when the world resolves both to
    /// one state. A name the registry cannot place is kept as written (so a real change still
    /// differs).
    #[must_use]
    pub fn with_canonical_blocks(&self, registry: &BlockRegistry) -> Self {
        let canonical = |name: &str| {
            registry
                .resolve_name(name)
                .unwrap_or_else(|| name.to_owned())
        };
        let mut settings = self.clone();
        settings.default_block = canonical(&self.default_block);
        settings.shore_block = canonical(&self.shore_block);
        if let Some(sea) = &mut settings.sea {
            sea.fluid = canonical(&sea.fluid);
        }
        if let Some(floor) = &mut settings.floor {
            floor.block = canonical(&floor.block);
        }
        for biome in &mut settings.biomes {
            biome.top = canonical(&biome.top);
            biome.filler = canonical(&biome.filler);
            if let Some(shore) = &mut biome.shore {
                shore.block = canonical(&shore.block);
            }
        }
        if let Some(caves) = &mut settings.caves {
            caves.canonicalize(&canonical);
        }
        settings.features.canonicalize(canonical);
        settings
    }
}

/// The sea: a still fluid from the terrain up to `sea_level` (`game_worldgen`'s `sea` module).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeaSettings {
    /// A block with the `fluid` trait, by name: its source is what lies there.
    pub fluid: String,
}

/// The world floor: 1 to `max_layers` blocks of `block` from the world's lowest y, the count
/// chosen per column by a hash of the seed and `salt`.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorSettings {
    pub block: String,
    /// 1 to [`MAX_FLOOR_LAYERS`].
    pub max_layers: i32,
    /// Name hashed into the world seed: renaming it changes the floor. Must differ from every noise salt.
    pub salt: String,
}

/// Every noise field of the generator. Two fields must never share a salt (they would be
/// the same noise).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Noises {
    /// Sea (low) to inland (high).
    pub continentalness: NoiseSettings,
    /// Rough (low) to flat (high).
    pub erosion: NoiseSettings,
    pub temperature: NoiseSettings,
    pub humidity: NoiseSettings,
    /// 2D detail relief, scaled by the roughness spline.
    pub detail: NoiseSettings,
    /// 3D noise of the density band (overhangs).
    pub density: NoiseSettings,
}

/// A fractal (fBm) noise.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseSettings {
    /// Name hashed into the world seed (`mossholm:erosion`): renaming it changes the noise.
    pub salt: String,
    /// Wavelength of the first octave, in blocks: the frequency is `1 / period`. Written as
    /// a period because `1 / 48` has no short exact decimal form.
    pub period: f32,
    /// 1 to [`MAX_OCTAVES`].
    pub octaves: u32,
    /// Amplitude factor from one octave to the next.
    pub gain: f32,
    /// Frequency factor from one octave to the next.
    pub lacunarity: f32,
}

/// Climate value → terrain parameter curves.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Splines {
    /// Base surface height, in blocks (sea level is 0).
    pub base_height: SplineSettings,
    /// Height of the detail relief above and below the base, in blocks, non-negative. Also
    /// scales the density band's amplitude.
    pub roughness: SplineSettings,
}

/// A monotone cubic spline of one climate value, Minecraft's `{coordinate, points}` shape.
/// Nesting later (a point's `y` being a spline of another input) only widens `y` to
/// "number or spline", so files written today stay valid.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplineSettings {
    pub input: ClimateInput,
    /// Strictly increasing `x`; the curve is flat beyond the first and last points.
    pub points: Vec<SplinePoint>,
}

#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplinePoint {
    pub x: f32,
    pub y: f32,
}

/// A climate value, as spline input.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClimateInput {
    Continentalness,
    Erosion,
    Temperature,
    Humidity,
}

/// The 3D density band around the surface (`game_worldgen` `density` module).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DensitySettings {
    /// `amplitude = roughness² × amplitude_scale`, in blocks. Non-negative.
    pub amplitude_scale: f32,
    /// y is multiplied by this before sampling the 3D noise (0.5 stretches it vertically).
    /// Positive; a power of two keeps the product exact.
    pub y_scale: f32,
}

/// One biome: a climate point and its surface layers.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeSettings {
    /// `namespace:path`, unique.
    pub name: String,
    pub climate: BiomeClimate,
    /// Block right under air, by name.
    pub top: String,
    /// The next solid blocks under the top one, by name.
    pub filler: String,
    /// This biome's own shore; left out, the file's `shore_block`.
    #[serde(default)]
    pub shore: Option<BiomeShore>,
}

/// A biome's own shore: top and filler of its columns whose top block is `depth` below the sea
/// level at most, up to `sea_level + 1` (the file's `shore_block` lies deeper).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeShore {
    /// By name.
    pub block: String,
    /// 0 to 64.
    pub depth: i32,
}

/// Climate point of a biome. Continentalness only shapes the height.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeClimate {
    pub temperature: f32,
    pub humidity: f32,
    pub erosion: f32,
    /// A box around the point (forests stage F7, Minecraft's climate intervals): its half
    /// width on each axis, 0 to 2; a climate inside the box is at distance 0 from the biome,
    /// one outside at its distance to the box. Left out: the point alone (what every biome
    /// was before), so a biome a mod adds with a box keeps its region without moving the
    /// others' borders inside it.
    #[serde(default)]
    pub spread: Option<BiomeSpread>,
}

/// A biome's half widths around its climate point (forests stage F7), each 0 to 2; an axis
/// left out is 0.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeSpread {
    #[serde(default)]
    pub temperature: f32,
    #[serde(default)]
    pub humidity: f32,
    #[serde(default)]
    pub erosion: f32,
}

/// Parses `worldgen.ron` (syntax, types, unknown fields). Rules: [`validate_worldgen`].
pub fn parse_worldgen(src: &str) -> Result<WorldgenSettings, ParseError> {
    parse_ron(src)
}

/// A fluid the generator lays, by name: its source, the only state generation writes.
fn check_source(errors: &mut Vec<ContentError>, at: String, name: &str, registry: &BlockRegistry) {
    // A fluid's bare name is its default state, a source.
    let block = registry
        .resolve_name(name)
        .and_then(|key| registry.id_of(&key));
    match block {
        None => errors.push(ContentError::UnknownBlock {
            at,
            name: name.to_owned(),
        }),
        Some(id) if !registry.fluid(id).is_some_and(FluidState::is_source) => {
            errors.push(ContentError::OutOfRange {
                at,
                expected: "a block with the `fluid` trait, its source",
            });
        }
        Some(_) => {}
    }
}

/// Checks what serde cannot and returns **every** violation (empty = valid): positive
/// finite periods, octave counts, finite gains and lacunarities, unique salts and biome
/// names, splines with points in strictly increasing `x`, non-negative roughness, surface
/// depth and floor layer ranges, blocks (terrain, floor, biomes, features) that exist in
/// `registry`, and the features' rules (`features` module: each species' box within the reach
/// and height program_bounds, grid cells dividing 32, spreads keeping anchors in their cell and the
/// anchors of one grid apart, chances from 0 to 1, known biomes and species; salts unique
/// with the others).
#[must_use]
pub fn validate_worldgen(
    settings: &WorldgenSettings,
    registry: &BlockRegistry,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let out_of_range = |errors: &mut Vec<ContentError>, at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    let check_block = |errors: &mut Vec<ContentError>, at: String, name: &String| {
        if registry.id_of(name).is_none() {
            errors.push(ContentError::UnknownBlock {
                at,
                name: name.clone(),
            });
        }
    };

    let n = &settings.noises;
    let noises = [
        ("continentalness", &n.continentalness),
        ("erosion", &n.erosion),
        ("temperature", &n.temperature),
        ("humidity", &n.humidity),
        ("detail", &n.detail),
        ("density", &n.density),
    ];
    for (field, noise) in noises {
        check_noise(&mut errors, |what| format!("noises.{field}.{what}"), noise);
    }

    let s = &settings.splines;
    for (field, spline) in [("base_height", &s.base_height), ("roughness", &s.roughness)] {
        let at = format!("splines.{field}.points");
        if spline
            .points
            .iter()
            .any(|p| !(p.x.is_finite() && p.y.is_finite()))
        {
            out_of_range(&mut errors, at.clone(), "finite numbers");
        }
        if field == "roughness" && spline.points.iter().any(|p| p.y < 0.0) {
            out_of_range(&mut errors, at.clone(), "y >= 0");
        }
        if let Some(i) = spline.points.windows(2).position(|w| w[0].x >= w[1].x) {
            errors.push(ContentError::SplineNotIncreasing { at, index: i + 1 });
        } else if spline.points.is_empty() {
            errors.push(ContentError::EmptyTable(at));
        }
    }

    let d = &settings.density;
    if !(d.amplitude_scale.is_finite() && d.amplitude_scale >= 0.0) {
        errors.push(ContentError::OutOfRange {
            at: "density.amplitude_scale".into(),
            expected: "a finite number >= 0",
        });
    }
    if !(d.y_scale.is_finite() && d.y_scale > 0.0) {
        errors.push(ContentError::OutOfRange {
            at: "density.y_scale".into(),
            expected: "a finite number > 0",
        });
    }

    if !(1..=MAX_SURFACE_DEPTH).contains(&settings.surface_depth) {
        out_of_range(&mut errors, "surface_depth".into(), "1 to 32");
    }
    check_block(&mut errors, "default_block".into(), &settings.default_block);
    check_block(&mut errors, "shore_block".into(), &settings.shore_block);
    if let Some(sea) = &settings.sea {
        check_source(&mut errors, "sea.fluid".into(), &sea.fluid, registry);
    }
    if let Some(floor) = &settings.floor {
        if !(1..=MAX_FLOOR_LAYERS).contains(&floor.max_layers) {
            out_of_range(&mut errors, "floor.max_layers".into(), "1 to 32");
        }
        check_block(&mut errors, "floor.block".into(), &floor.block);
    }

    let mut salts = BTreeSet::new();
    let floor_salt = settings
        .floor
        .as_ref()
        .map(|b| ("floor.salt".to_owned(), &b.salt));
    let all_salts = noises
        .iter()
        .map(|(field, noise)| (format!("noises.{field}.salt"), &noise.salt))
        .chain(floor_salt)
        .chain(settings.features.salts())
        .chain(settings.caves.iter().flat_map(CaveSettings::salts));
    for (at, salt) in all_salts {
        if !is_valid_name(salt) {
            errors.push(ContentError::InvalidId {
                at,
                name: salt.clone(),
            });
        } else if !salts.insert(salt.as_str()) {
            errors.push(ContentError::DuplicateId {
                at,
                name: salt.clone(),
            });
        }
    }

    if settings.biomes.is_empty() {
        errors.push(ContentError::EmptyTable("biomes".into()));
    }
    if settings.biomes.len() > MAX_BIOMES {
        errors.push(ContentError::OutOfRange {
            at: "biomes".into(),
            expected: "at most 256 biomes",
        });
    }
    let mut names = BTreeSet::new();
    for (i, biome) in settings.biomes.iter().enumerate() {
        let at = |what: &str| format!("biomes[{i}].{what}");
        if !is_valid_name(&biome.name) {
            errors.push(ContentError::InvalidId {
                at: at("name"),
                name: biome.name.clone(),
            });
        } else if !names.insert(biome.name.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: at("name"),
                name: biome.name.clone(),
            });
        }
        let c = biome.climate;
        if ![c.temperature, c.humidity, c.erosion]
            .iter()
            .all(|v| v.is_finite())
        {
            errors.push(ContentError::OutOfRange {
                at: at("climate"),
                expected: "finite numbers",
            });
        }
        if let Some(spread) = c.spread
            && ![spread.temperature, spread.humidity, spread.erosion]
                .iter()
                .all(|v| v.is_finite() && (0.0..=2.0).contains(v))
        {
            errors.push(ContentError::OutOfRange {
                at: at("climate.spread"),
                expected: "half widths from 0 to 2",
            });
        }
        check_block(&mut errors, at("top"), &biome.top);
        check_block(&mut errors, at("filler"), &biome.filler);
        if let Some(shore) = &biome.shore {
            check_block(&mut errors, at("shore.block"), &shore.block);
            if !(0..=64).contains(&shore.depth) {
                errors.push(ContentError::OutOfRange {
                    at: at("shore.depth"),
                    expected: "0 to 64",
                });
            }
        }
    }
    features::validate_features(&settings.features, &settings.biomes, registry, &mut errors);
    if let Some(caves) = &settings.caves {
        let floor = cave_floor(settings.floor.as_ref().map(|b| b.max_layers));
        caves::validate_caves(caves, floor, registry, &mut errors);
    }
    errors
}

/// Pushes the violations of one noise's settings, each at `at(field)`.
fn check_noise(errors: &mut Vec<ContentError>, at: impl Fn(&str) -> String, noise: &NoiseSettings) {
    let mut out_of_range = |at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    if !(noise.period.is_finite() && noise.period > 0.0) {
        out_of_range(at("period"), "a finite number > 0");
    }
    if !(1..=MAX_OCTAVES).contains(&noise.octaves) {
        out_of_range(at("octaves"), "1 to 16");
    }
    if !noise.gain.is_finite() {
        out_of_range(at("gain"), "a finite number");
    }
    if !noise.lacunarity.is_finite() {
        out_of_range(at("lacunarity"), "a finite number");
    }
}

/// Parses and validates `worldgen.ron` against the blocks of `registry`.
pub fn load_worldgen(src: &str, registry: &BlockRegistry) -> Result<WorldgenSettings, LoadError> {
    let settings = parse_worldgen(src).map_err(LoadError::Worldgen)?;
    let errors = validate_worldgen(&settings, registry);
    if errors.is_empty() {
        Ok(settings)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIPPED_WORLDGEN: &str = include_str!("../../../content/mossholm_survival/worldgen.ron");

    fn registry() -> BlockRegistry {
        crate::test_support::shipped_registry()
    }

    fn core() -> WorldgenSettings {
        load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap()
    }

    #[test]
    fn shipped_worldgen_loads() {
        let s = core();
        assert_eq!(s.biomes.len(), 11);
        assert_eq!(s.splines.base_height.input, ClimateInput::Continentalness);
        assert_eq!(s.noises.erosion.salt, "core:erosion");
    }

    #[test]
    fn unknown_field_is_rejected_with_position() {
        let src = SHIPPED_WORLDGEN.replacen("sea_level: 0", "sea_levle: 0", 1);
        let err = parse_worldgen(&src).unwrap_err();
        assert!(err.message.contains("sea_levle"), "{err}");
        let line = SHIPPED_WORLDGEN
            .lines()
            .position(|l| l.contains("sea_level: 0"))
            .unwrap();
        assert_eq!(err.line, line + 1, "{err}");
        let shown = LoadError::Worldgen(err).to_string();
        assert!(shown.starts_with("worldgen.ron:"), "{shown}");
    }

    #[test]
    fn unknown_block_is_reported() {
        let mut s = core();
        s.biomes[1].filler = "mossholm:sandd".into();
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [ContentError::UnknownBlock {
                at: "biomes[1].filler".into(),
                name: "mossholm:sandd".into()
            }]
        );
    }

    /// Step W4 (ADR 0047): a sea names a fluid's source; anything else is refused at its field.
    #[test]
    fn a_sea_names_a_fluid() {
        let errors = |name: &str| {
            let mut s = core();
            s.sea = Some(SeaSettings { fluid: name.into() });
            validate_worldgen(&s, &registry())
        };
        assert_eq!(errors("mossholm_survival:water"), []);
        assert_eq!(
            errors("mossholm_survival:sea"),
            [ContentError::UnknownBlock {
                at: "sea.fluid".into(),
                name: "mossholm_survival:sea".into()
            }]
        );
        let refused = [ContentError::OutOfRange {
            at: "sea.fluid".into(),
            expected: "a block with the `fluid` trait, its source",
        }];
        assert_eq!(errors("mossholm_survival:stone"), refused);
        assert_eq!(
            errors("mossholm_survival:water[fluid_falling=false,fluid_level=3]"),
            refused
        );
        let source = "(fluid: \"mossholm_survival:water\", depth: 3)";
        let src = SHIPPED_WORLDGEN.replacen(
            "sea_level: 0,",
            &format!("sea_level: 0, sea: Some({source}),"),
            1,
        );
        assert!(parse_worldgen(&src).unwrap_err().message.contains("depth"));
    }

    /// Forests stage F7: a biome's box is read when given and its half widths bounded.
    #[test]
    fn a_biome_box_is_bounded() {
        let mut s = core();
        s.biomes[1].climate.spread = Some(BiomeSpread {
            temperature: 2.0,
            humidity: 0.0,
            erosion: 0.5,
        });
        assert!(validate_worldgen(&s, &registry()).is_empty());
        s.biomes[1].climate.spread = Some(BiomeSpread {
            temperature: 2.5,
            ..BiomeSpread::default()
        });
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [ContentError::OutOfRange {
                at: "biomes[1].climate.spread".into(),
                expected: "half widths from 0 to 2",
            }]
        );
        // The shipped packs reads its boxes (the plains: any erosion from -0.5 up).
        assert_eq!(
            core().biomes[0].climate.spread,
            Some(BiomeSpread {
                erosion: 0.75,
                ..BiomeSpread::default()
            })
        );
    }

    #[test]
    fn non_increasing_spline_is_rejected() {
        let mut s = core();
        s.splines.roughness.points[2].x = s.splines.roughness.points[1].x;
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [ContentError::SplineNotIncreasing {
                at: "splines.roughness.points".into(),
                index: 2
            }]
        );
    }

    #[test]
    fn reports_every_error_at_once() {
        let mut s = core();
        s.noises.erosion.period = 0.0;
        s.noises.detail.octaves = 0;
        s.noises.humidity.gain = f32::NAN;
        s.noises.density.salt = "core:erosion".into();
        s.splines.base_height.points.clear();
        s.splines.roughness.points[0].y = -1.0;
        s.density.y_scale = -0.5;
        // The mountains: no placement names them, so the rename is the only error.
        assert_eq!(s.biomes[3].name, "core:mountains");
        s.biomes[3].name = s.biomes[0].name.clone();
        s.biomes[0].top = "nope".into();
        let errors = validate_worldgen(&s, &registry());
        let at = |e: &ContentError| match e {
            ContentError::OutOfRange { at, .. }
            | ContentError::InvalidId { at, .. }
            | ContentError::DuplicateId { at, .. }
            | ContentError::UnknownBlock { at, .. }
            | ContentError::SplineNotIncreasing { at, .. }
            | ContentError::EmptyTable(at) => at.clone(),
            other => format!("{other:?}"),
        };
        assert_eq!(
            errors.iter().map(at).collect::<Vec<_>>(),
            [
                "noises.erosion.period",
                "noises.humidity.gain",
                "noises.detail.octaves",
                "splines.base_height.points",
                "splines.roughness.points",
                "density.y_scale",
                "noises.density.salt",
                "biomes[0].top",
                "biomes[3].name",
            ]
        );
        assert!(matches!(errors[6], ContentError::DuplicateId { .. }));
        assert!(matches!(errors[3], ContentError::EmptyTable(_)));
    }

    #[test]
    fn terrain_fields_are_validated() {
        let range = |at: &str| ContentError::OutOfRange {
            at: at.into(),
            expected: "1 to 32",
        };
        let unknown = |at: &str, name: &str| ContentError::UnknownBlock {
            at: at.into(),
            name: name.into(),
        };
        let mut s = core();
        s.default_block = "mossholm:stonee".into();
        s.shore_block = "mossholm:sandd".into();
        s.surface_depth = 0;
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [
                range("surface_depth"),
                unknown("default_block", "mossholm:stonee"),
                unknown("shore_block", "mossholm:sandd"),
            ]
        );
        s = core();
        s.surface_depth = MAX_SURFACE_DEPTH + 1;
        assert_eq!(validate_worldgen(&s, &registry()), [range("surface_depth")]);
        s.surface_depth = MAX_SURFACE_DEPTH;
        assert_eq!(validate_worldgen(&s, &registry()), []);
    }

    #[test]
    fn the_floor_is_validated() {
        let mut s = core();
        let floor = s.floor.as_mut().unwrap();
        floor.block = "mossholm_survival:bedrok".into();
        floor.max_layers = 0;
        floor.salt = "core:height".into();
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [
                ContentError::OutOfRange {
                    at: "floor.max_layers".into(),
                    expected: "1 to 32",
                },
                ContentError::UnknownBlock {
                    at: "floor.block".into(),
                    name: "mossholm_survival:bedrok".into(),
                },
                ContentError::DuplicateId {
                    at: "floor.salt".into(),
                    name: "core:height".into(),
                },
            ]
        );
        let floor = s.floor.as_mut().unwrap();
        floor.block = "mossholm_survival:bedrock".into();
        floor.max_layers = MAX_FLOOR_LAYERS + 1;
        floor.salt = "Bedrock".into();
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [
                ContentError::OutOfRange {
                    at: "floor.max_layers".into(),
                    expected: "1 to 32",
                },
                ContentError::InvalidId {
                    at: "floor.salt".into(),
                    name: "Bedrock".into(),
                },
            ]
        );
        // No floor at all is valid.
        s.floor = None;
        assert_eq!(validate_worldgen(&s, &registry()), []);
    }

    #[test]
    fn a_world_written_with_the_former_floor_key_reads_the_same_settings() {
        let old = SHIPPED_WORLDGEN.replacen("    floor: Some((", "    bedrock: Some((", 1);
        assert_ne!(old, SHIPPED_WORLDGEN);
        assert_eq!(load_worldgen(&old, &registry()).unwrap(), core());
    }

    #[test]
    fn an_unknown_floor_field_is_rejected_with_position() {
        let src = SHIPPED_WORLDGEN.replacen("max_layers: 3", "max_layer: 3", 1);
        let err = parse_worldgen(&src).unwrap_err();
        assert!(err.message.contains("max_layer"), "{err}");
        let line = SHIPPED_WORLDGEN
            .lines()
            .position(|l| l.contains("max_layers: 3"))
            .unwrap();
        assert_eq!(err.line, line + 1, "{err}");
    }

    #[test]
    fn empty_biome_table_is_rejected() {
        let mut s = core();
        s.biomes.clear();
        // The shipped oaks' placement names a biome: without biomes it is reported too.
        s.features = FeatureSettings::default();
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [ContentError::EmptyTable("biomes".into())]
        );
    }
}
