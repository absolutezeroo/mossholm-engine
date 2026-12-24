//! `worldgen.ron`: the world generator's settings (the land's fields, biomes, features, caves) as
//! plain data. `game_worldgen` turns them into a generator; this module only parses and
//! validates them. Format rationale: ADR 0015, report "Voxel procedural generation design".

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{ALL_FACES, BlockRegistry, FluidState, WORLD_MAX_Y, WORLD_MIN_Y, is_valid_name};
use serde::Deserialize;

use crate::{ContentError, LoadError, ParseError, parse_ron};

mod caves;
mod courses;
mod features;
mod fields;
mod fragments;
mod programs;
mod surface;

pub use caves::{
    CaveBand, CaveBiome, CaveClimate, CaveColumn, CaveCover, CaveDepth, CaveEntrances,
    CaveFormation, CaveLength, CavePatches, CavePools, CaveRegion, CaveScatter, CaveSettings,
    CaveSurface, CaveTerm, ENTRANCE_CELLS, MAX_CAVE_BIOMES, MAX_CAVE_CLEARANCE, MAX_CAVE_COLUMNS,
    MAX_CAVE_DEPTH, MAX_CAVE_FORMATIONS, MAX_CAVE_SCATTERS, MAX_CAVE_TAPER, MAX_CAVE_TERMS,
    MAX_COLUMN_LENGTH, MAX_ENTRANCE_DEPTH, MAX_ENTRANCE_RADIUS, MAX_ENTRANCE_SEARCH,
    MAX_FORMATION_RADIUS, MAX_FORMATION_SINK, MAX_FORMATION_TIERS, MAX_GLOW_CHANCE,
    MIN_CAVE_WAVELENGTH, PoolSurfaces, cave_floor, column_reach,
};
pub use courses::{
    COURSE_SHORE_FROM, CourseFluid, CourseHead, CourseSettings, CourseShore, MAX_COURSE_DEPTH,
    MAX_COURSE_HEADS, MAX_COURSE_WIDTH, MAX_HEAD_LOBES, MAX_HEAD_RADIUS, course_heads,
};
pub use features::{
    Bump, ClimateFit, FeatureCover, FeatureKind, FeaturePlacement, FeatureSettings, GRID_CELLS,
    Groves, KindBounds, KindWeight, MAX_DITHER, MAX_DRAWN_REACH, MAX_FEATURE_CELLS,
    MAX_FEATURE_HEIGHT, MAX_FEATURE_REACH, MAX_STEM_REACH, Span, cover_offsets, decoded_library,
    stem_states,
};
pub use fields::{
    ClimateFields, FIELD_COORDINATE_LIMIT, FieldGraph, FieldNode, Fractal, GraphNode,
    MAX_FIELD_DEPTH, MAX_FIELD_NODES, MAX_FIELD_OCTAVES, MAX_FIELD_VALUE, NoiseBasis,
    OverhangSettings, ShapeChange, ShapeName, ShapeOperation, ShapeRanges, ShapeSettings,
    ShapeSlot, Slots, Warp,
};
pub use fragments::{
    CaveChanges, CourseChanges, FragmentSource, LandPart, WorldgenFragment, fragment_file,
    merge_worldgen,
};
pub use programs::grow::{GrowthKit, RootKit, grow_program};
pub use programs::{
    MAX_FORK_DEPTH, MAX_PROGRAM_CELLS, MAX_PROGRAM_LEN, ProgramCell, ProgramError, decode_program,
    decode_program_turned, encode_program, program_bounds,
};
pub use surface::{MAX_SURFACE_RULES, SurfaceRule, surface_order};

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
///     // Named 2D functions of the block column (`FieldNode`), which the two sections below read.
///     fields: {
///         "ns:rough": spline(
///             of: noise(salt: Some("ns:rough"), period: 512, octaves: 3),
///             points: [(x: -1, y: 72), (x: 1, y: 3)],
///         ),
///     },
///     climate: (
///         temperature: noise(salt: Some("ns:temperature"), period: 1024, octaves: 2),
///         humidity: const(0),
///         erosion: const(0),
///     ),
///     shape: (
///         height: (value: field("ns:rough"), range: (-160, 160)),
///         amplitude: (value: const(4), range: (0, 32)),
///         overhang: (
///             noise: (salt: "ns:overhang", period: 48.0, octaves: 1, gain: 0.5, lacunarity: 2.0),
///             y_scale: 0.5,
///         ),
///     ),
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
    /// Named 2D functions of the block column; the climate, the shape and each other read them
    /// by name, in any order.
    #[serde(deserialize_with = "fields::named_fields")]
    pub fields: BTreeMap<String, FieldNode>,
    /// The values a biome is chosen from.
    pub climate: ClimateFields,
    /// The terrain's surface and its overhangs.
    pub shape: ShapeSettings,
    /// Nearest climate box wins; inside several, the smallest, then the first in this list.
    pub biomes: Vec<BiomeSettings>,
    /// What covers a column before its biome and the shore are asked; left out, nothing.
    #[serde(default)]
    pub surface: Vec<SurfaceRule>,
    /// Where fluid runs down to the sea; left out, no course.
    #[serde(default)]
    pub courses: Option<CourseSettings>,
    /// Features (ADR 0015 amendment of 2026-12-20, step W5); left out, none.
    #[serde(default)]
    pub features: FeatureSettings,
    /// Caves (ADR 0015 caves amendment, `docs/specs/caves.md`); left out, none: chunks are the
    /// terrain alone, as before caves existed.
    #[serde(default)]
    pub caves: Option<CaveSettings>,
}

impl WorldgenSettings {
    /// The fields resolved and checked, or every rule they break ([`validate_worldgen`] lists
    /// them too).
    pub fn field_graph(&self) -> Result<FieldGraph, Vec<ContentError>> {
        FieldGraph::new(&self.fields, &self.climate, &self.shape, &self.biomes)
    }

    /// The fluid the courses hold, by name: `None` for dry beds, and without courses.
    #[must_use]
    pub fn course_fluid(&self) -> Option<&str> {
        match &self.courses.as_ref()?.fluid {
            CourseFluid::Sea => self.sea.as_ref().map(|sea| sea.fluid.as_str()),
            CourseFluid::Dry => None,
            CourseFluid::Block(fluid) => Some(fluid),
        }
    }

    /// `(lowest, highest)`: whatever the seed, in every column of the land of these settings
    /// (validated, their fields `graph`), blocks at or below `lowest` are solid and blocks above
    /// `highest` are air, but for features. From the bounds of the fields: the height is within
    /// its own, the overhangs move it by at most the largest amplitude, a course digs its bed
    /// and raises its banks.
    #[must_use]
    pub fn land_heights(&self, graph: &FieldGraph) -> (i32, i32) {
        // Float rounding is monotone, so bounds computed as the values are hold for each.
        let bounds = |slot| graph.bounds(slot).unwrap_or_default();
        let slots = graph.slots();
        let ((low, high), (_, amplitude)) = (bounds(slots.height), bounds(slots.amplitude));
        // Within the slots' ranges, so the casts are lossless; `floor` and `ceil` are exact.
        let reach = amplitude.ceil() as i32;
        let (lowest, highest) = (low.floor() as i32 - reach, high.floor() as i32 + reach);
        let Some(courses) = &self.courses else {
            return (lowest, highest);
        };
        let (low, high) = graph
            .field(&courses.level)
            .and_then(|level| graph.bounds(level))
            .unwrap_or_default();
        let heads = courses.heads.iter().map(|head| head.depth);
        let depths = courses.depth.iter().map(|point| point.y);
        let deepest = depths.chain(heads).fold(1.0, f32::max);
        // The land under a hollow is its bed, which strays from the field.
        let hollow = (low - courses.shore.uneven).floor() as i32;
        let bed = (self.sea_level - deepest.ceil() as i32 - 1).min(hollow);
        let bank = (high.max(self.sea_level as f32) + courses.bank).ceil() as i32;
        (lowest.min(bed), highest.max(bank))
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

/// A fractal (fBm) noise.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseSettings {
    /// Name hashed into the world seed (`mossholm:erosion`): renaming it changes the noise.
    pub salt: String,
    /// Wavelength of the first octave, in blocks (1 to 1,000,000): the frequency is `1 / period`. Written as
    /// a period because `1 / 48` has no short exact decimal form.
    pub period: f32,
    /// 1 to [`MAX_OCTAVES`].
    pub octaves: u32,
    /// Amplitude factor from one octave to the next, 0 to 2.
    pub gain: f32,
    /// Frequency factor from one octave to the next, 1 to 4.
    pub lacunarity: f32,
}

/// One point a spline passes through.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplinePoint {
    pub x: f32,
    pub y: f32,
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

/// Climate point of a biome.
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

/// A block the generator writes, by its full name: known, and of one cell, since generation
/// writes each cell alone and a part without the others goes (ADR 0056).
fn check_block(errors: &mut Vec<ContentError>, at: String, name: &str, registry: &BlockRegistry) {
    match registry.id_of(name) {
        None => errors.push(ContentError::UnknownBlock {
            at,
            name: name.to_owned(),
        }),
        Some(id) if registry.is_part(id) => errors.push(ContentError::OutOfRange {
            at,
            expected: "a block of one cell: generation writes no `multi_cell` one whole",
        }),
        Some(_) => {}
    }
}

/// Checks what serde cannot and returns **every** violation (empty = valid): positive
/// finite periods, octave counts, finite gains and lacunarities, unique salts and biome
/// names, fields that resolve and stay in bounds (`fields` module), surface
/// depth and floor layer ranges, blocks (terrain, floor, biomes, features) that exist in
/// `registry`, those of the land full solid cubes (`check_ground`), and the features' rules
/// (`features` module: each species' box within the reach
/// and height program_bounds, grid cells dividing 32, spreads keeping anchors in their cell and the
/// anchors of one grid apart, chances from 0 to 1, known biomes and species; salts unique
/// with the others), and, once all that holds, a land and features that fit in the world's
/// height.
#[must_use]
pub fn validate_worldgen(
    settings: &WorldgenSettings,
    registry: &BlockRegistry,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let out_of_range = |errors: &mut Vec<ContentError>, at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    let check_block = |errors: &mut Vec<ContentError>, at: String, name: &str| {
        check_block(errors, at, name, registry);
    };

    let graph = match settings.field_graph() {
        Ok(graph) => Some(graph),
        Err(broken) => {
            errors.extend(broken);
            None
        }
    };
    // What the land is made of: a block that is refused already is not reported twice.
    let check_ground = |errors: &mut Vec<ContentError>, at: String, name: &String| {
        let before = errors.len();
        check_block(errors, at.clone(), name);
        if errors.len() == before {
            check_ground(errors, at, name, registry);
        }
    };
    let overhang = &settings.shape.overhang;
    check_noise(
        &mut errors,
        |what| format!("shape.overhang.noise.{what}"),
        &overhang.noise,
    );
    // A cave term's bounds: beyond them the lattice cannot follow the noise, and far beyond a
    // height leaves the integers of the noise library's grid.
    if !(0.25..=4.0).contains(&overhang.y_scale) {
        out_of_range(
            &mut errors,
            "shape.overhang.y_scale".into(),
            "a number from 0.25 to 4",
        );
    }

    if !(WORLD_MIN_Y..=WORLD_MAX_Y).contains(&settings.sea_level) {
        out_of_range(&mut errors, "sea_level".into(), "-512 to 512");
    }
    if !(1..=MAX_SURFACE_DEPTH).contains(&settings.surface_depth) {
        out_of_range(&mut errors, "surface_depth".into(), "1 to 32");
    }
    check_ground(&mut errors, "default_block".into(), &settings.default_block);
    check_ground(&mut errors, "shore_block".into(), &settings.shore_block);
    if let Some(sea) = &settings.sea {
        check_source(&mut errors, "sea.fluid".into(), &sea.fluid, registry);
    }
    if let Some(floor) = &settings.floor {
        if !(1..=MAX_FLOOR_LAYERS).contains(&floor.max_layers) {
            out_of_range(&mut errors, "floor.max_layers".into(), "1 to 32");
        }
        check_ground(&mut errors, "floor.block".into(), &floor.block);
    }

    let mut salts = BTreeSet::new();
    let floor_salt = settings
        .floor
        .as_ref()
        .map(|b| ("floor.salt".to_owned(), &b.salt));
    let all_salts = fields::salts(&settings.fields, &settings.climate, &settings.shape)
        .into_iter()
        .chain(floor_salt)
        .chain(settings.features.salts())
        .chain(
            settings
                .courses
                .iter()
                .map(|c| ("courses.salt".to_owned(), &c.salt)),
        )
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
        check_ground(&mut errors, at("top"), &biome.top);
        check_ground(&mut errors, at("filler"), &biome.filler);
        if let Some(shore) = &biome.shore {
            check_ground(&mut errors, at("shore.block"), &shore.block);
            if !(0..=64).contains(&shore.depth) {
                errors.push(ContentError::OutOfRange {
                    at: at("shore.depth"),
                    expected: "0 to 64",
                });
            }
        }
    }
    if let Some(courses) = &settings.courses {
        courses::validate(courses, graph.as_ref(), registry, &mut errors);
    }
    surface::validate(
        &settings.surface,
        &settings.biomes,
        graph.as_ref(),
        registry,
        &mut errors,
    );
    let features =
        features::validate_features(&settings.features, &settings.biomes, registry, &mut errors);
    if let Some(caves) = &settings.caves {
        let floor = cave_floor(settings.floor.as_ref().map(|b| b.max_layers));
        caves::validate_caves(caves, floor, registry, &mut errors);
    }
    // Last, on settings that hold: their numbers are bounded, so these are exact.
    if errors.is_empty()
        && let Some(graph) = &graph
    {
        let (lowest, land) = settings.land_heights(graph);
        let highest = land + features;
        if lowest < WORLD_MIN_Y || highest >= WORLD_MAX_Y {
            errors.push(ContentError::LandOutOfWorld { lowest, highest });
        }
    }
    errors
}

/// A block the land is made of, by its full name (an unknown one is another check's): solid, a
/// full opaque cube, that needs no support. The generator counts on it without looking at the
/// block: the sky stops at a column's highest ground, supports, light and sight take the land
/// for full, and each cell is written without asking what is under it.
fn check_ground(errors: &mut Vec<ContentError>, at: String, name: &str, registry: &BlockRegistry) {
    let Some(id) = registry.id_of(name) else {
        return;
    };
    let fits = registry.collision(id).is_full()
        && registry.occluded_faces(id) == ALL_FACES
        && registry.required_support(id).is_none();
    if !fits {
        errors.push(ContentError::NotGround {
            at,
            name: name.to_owned(),
        });
    }
}

/// Pushes the violations of one noise's settings, each at `at(field)`.
fn check_noise(errors: &mut Vec<ContentError>, at: impl Fn(&str) -> String, noise: &NoiseSettings) {
    let mut out_of_range = |at: String, expected: &'static str| {
        errors.push(ContentError::OutOfRange { at, expected });
    };
    // Beyond these a noise is a constant or static, and its sums could leave the finite numbers.
    if !(1.0..=1_000_000.0).contains(&noise.period) {
        out_of_range(at("period"), "blocks, from 1 to 1,000,000");
    }
    if !(1..=MAX_OCTAVES).contains(&noise.octaves) {
        out_of_range(at("octaves"), "1 to 16");
    }
    if !(0.0..=2.0).contains(&noise.gain) {
        out_of_range(at("gain"), "a number from 0 to 2");
    }
    if !(1.0..=4.0).contains(&noise.lacunarity) {
        out_of_range(at("lacunarity"), "a number from 1 to 4");
    }
    // Finer than a block is static, and far finer overflows the noise library's grid.
    let finest =
        (1..noise.octaves.min(MAX_OCTAVES)).fold(noise.period, |p, _| p / noise.lacunarity);
    if noise.period >= 1.0 && finest < 1.0 {
        out_of_range(
            at("octaves"),
            "a last octave of at least 1 block (each divides the period by `lacunarity`)",
        );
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

    /// Changes a noise's period, octaves and gain.
    type NoiseChange = fn(&mut f32, &mut u32, &mut f32);

    /// A field that names a block.
    type BlockField = fn(&mut WorldgenSettings) -> &mut String;

    /// Writes a number of the settings.
    type SetNumber = fn(&mut WorldgenSettings, f32);

    /// The points of the field `name`, a spline.
    fn spline<'a>(s: &'a mut WorldgenSettings, name: &str) -> &'a mut Vec<SplinePoint> {
        match s.fields.get_mut(name) {
            Some(FieldNode::Spline { points, .. }) => points,
            other => panic!("{name}: {other:?}"),
        }
    }

    fn core() -> WorldgenSettings {
        load_worldgen(SHIPPED_WORLDGEN, &registry()).unwrap()
    }

    #[test]
    fn shipped_worldgen_loads() {
        let s = core();
        assert_eq!(s.biomes.len(), 11);
        let graph = s.field_graph().unwrap();
        // The land's declared ranges leave the shipped relief untouched.
        assert_eq!(graph.bounds(graph.slots().height), Some((-132.0, 142.0)));
        assert_eq!(
            graph.octaves(),
            15,
            "a dearer land needs `perf gate` run by hand"
        );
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

    /// ADR 0056: generation writes each cell alone, so a part of a block of several cells is
    /// refused wherever a block is named.
    #[test]
    fn a_block_of_several_cells_is_not_generated() {
        let part = "mossholm_survival:oak_door[facing=north,open=false,part=0,powered=false]";
        let refused = |at: &str| {
            [ContentError::OutOfRange {
                at: at.into(),
                expected: "a block of one cell: generation writes no `multi_cell` one whole",
            }]
        };
        let mut s = core();
        s.biomes[1].filler = part.into();
        assert_eq!(
            validate_worldgen(&s, &registry()),
            refused("biomes[1].filler")
        );
        let mut s = core();
        s.default_block = part.into();
        assert_eq!(validate_worldgen(&s, &registry()), refused("default_block"));
    }

    /// Audit A77. Failed before: any known block was taken, so a land of air (a hollow world,
    /// found on the first visit) or of a block with holes, whose columns' sky is wrong, loaded
    /// without a word.
    #[test]
    fn the_land_is_made_of_full_solid_cubes() {
        let mut files = crate::test_support::GAME_BLOCK_FILES.to_vec();
        files.push(("ghost.ron", "(color: (1, 1, 1), solid: false)"));
        files.push((
            "propped.ron",
            "(color: (1, 1, 1), components: [requires_support(side: below)])",
        ));
        let registry = crate::test_support::shipped_with(&files).unwrap().registry;
        let fields: [(&str, BlockField); 6] = [
            ("default_block", |s| &mut s.default_block),
            ("shore_block", |s| &mut s.shore_block),
            ("floor.block", |s| &mut s.floor.as_mut().unwrap().block),
            ("biomes[1].top", |s| &mut s.biomes[1].top),
            ("biomes[1].filler", |s| &mut s.biomes[1].filler),
            ("biomes[1].shore.block", |s| {
                &mut s.biomes[1].shore.as_mut().unwrap().block
            }),
        ];
        let with = |field: BlockField, name: &str| {
            let mut s = core();
            s.biomes[1].shore = Some(BiomeShore {
                block: "mossholm_survival:sand".into(),
                depth: 4,
            });
            *field(&mut s) = registry.resolve_name(name).unwrap();
            s
        };
        for (at, field) in fields {
            for name in [
                "mossholm:air",
                "mossholm_survival:water",
                "mossholm_survival:glass",
                "mossholm_survival:stone_slab",
                "mossholm_survival:ghost",
                "mossholm_survival:propped",
            ] {
                let s = with(field, name);
                assert_eq!(
                    validate_worldgen(&s, &registry),
                    [ContentError::NotGround {
                        at: at.into(),
                        name: registry.resolve_name(name).unwrap(),
                    }]
                );
            }
            let cube = with(field, "mossholm_survival:cobblestone");
            assert_eq!(validate_worldgen(&cube, &registry), [], "{at}");
        }
        let error = ContentError::NotGround {
            at: "default_block".into(),
            name: "mossholm:air".into(),
        };
        assert_eq!(
            error.to_string(),
            "default_block: the land cannot be made of `mossholm:air`: expected a solid, full, \
             opaque cube that needs no support"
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
    fn a_field_written_twice_does_not_parse() {
        let twice = SHIPPED_WORLDGEN.replacen(
            "    fields: {",
            "    fields: {\n\"mossholm_survival:detail\": const(0),",
            1,
        );
        let error = parse_worldgen(&twice).unwrap_err().to_string();
        assert!(error.contains("mossholm_survival:detail"), "{error}");
    }

    #[test]
    fn non_increasing_spline_is_rejected() {
        let mut s = core();
        let points = spline(&mut s, "mossholm_survival:calm");
        points[2].x = points[1].x;
        assert_eq!(
            validate_worldgen(&s, &registry()),
            [ContentError::SplineNotIncreasing {
                at: "fields.\"mossholm_survival:calm\".points".into(),
                index: 2
            }]
        );
    }

    #[test]
    fn reports_every_error_at_once() {
        let mut s = core();
        for (field, change) in [
            ("erosion", (|p, _, _| *p = 0.0) as NoiseChange),
            ("detail", |_, o, _| *o = 0),
            ("humidity", |_, _, g| *g = f32::NAN),
        ] {
            let field = format!("mossholm_survival:{field}");
            let Some(FieldNode::Noise {
                period,
                octaves,
                gain,
                ..
            }) = s.fields.get_mut(&field)
            else {
                panic!("{field} is no noise");
            };
            change(period, octaves, gain);
        }
        s.shape.overhang.noise.salt = "core:erosion".into();
        spline(&mut s, "mossholm_survival:base_height").clear();
        s.shape.amplitude.range.0 = -1.0;
        s.shape.overhang.y_scale = -0.5;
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
                "fields.\"mossholm_survival:humidity\".gain",
                "fields.\"mossholm_survival:erosion\".period",
                "fields.\"mossholm_survival:base_height\".points",
                "fields.\"mossholm_survival:detail\".octaves",
                "shape.amplitude.range",
                "shape.overhang.y_scale",
                "shape.overhang.noise.salt",
                "biomes[0].top",
                "biomes[3].name",
            ]
        );
        assert!(matches!(errors[6], ContentError::DuplicateId { .. }));
        assert!(matches!(errors[2], ContentError::EmptyTable(_)));
    }

    /// Audit A76: the land and what stands on it fit in the world's height, or the file is
    /// refused. Failed before: only the generator looked, so `content-report` passed a pack whose
    /// world then failed to start.
    #[test]
    fn a_land_taller_than_the_world_is_refused() {
        let with = |bare: bool, height: f32| {
            let mut s = core();
            if bare {
                s.features = FeatureSettings::default();
            }
            s.courses = None;
            s.shape.height.value = FieldNode::Const(height);
            s.shape.height.range = (-512.0, 512.0);
            s.shape.amplitude.value = FieldNode::Const(2.5);
            validate_worldgen(&s, &registry())
        };
        let refused =
            |lowest: i32, highest: i32| [ContentError::LandOutOfWorld { lowest, highest }];
        // Overhangs of 2.5 blocks count for 3 on both sides.
        assert_eq!(with(true, 508.0), []);
        assert_eq!(with(true, 509.0), refused(506, 512));
        assert_eq!(with(true, -509.0), []);
        assert_eq!(with(true, -509.5), refused(-513, -507));
        // The shipped features stand on the land.
        assert_eq!(with(false, 400.0), []);
        let errors = with(false, 508.0);
        let [ContentError::LandOutOfWorld { lowest, highest }] = errors.as_slice() else {
            panic!("features past the ceiling were taken: {errors:?}");
        };
        assert_eq!(*lowest, 505);
        assert!(*highest > 512, "{highest}");
    }

    /// Audit A78: every number the terrain's heights are computed from is taken up to its bound
    /// and refused past it (`game_worldgen`'s `the_widest_relief_*` tests generate at the
    /// bounds). Failed before for `y_scale`: any finite positive number passed, and a height
    /// multiplied by a huge one left the integers of the noise's grid.
    #[test]
    fn the_relief_is_bounded_at_both_ends() {
        let (height, amplitude) = ("from -512 to 512", "from 0 to 128");
        let y_scale = "a number from 0.25 to 4";
        let table: [(&str, &str, SetNumber, f32, f32); 6] = [
            (
                "shape.height.range",
                height,
                |s, v| s.shape.height.range.0 = v,
                -512.0,
                -512.5,
            ),
            (
                "shape.height.range",
                height,
                |s, v| s.shape.height.range.1 = v,
                512.0,
                512.5,
            ),
            (
                "shape.amplitude.range",
                amplitude,
                |s, v| s.shape.amplitude.range.0 = v,
                0.0,
                -0.5,
            ),
            (
                "shape.amplitude.range",
                amplitude,
                |s, v| s.shape.amplitude.range.1 = v,
                128.0,
                128.5,
            ),
            (
                "shape.overhang.y_scale",
                y_scale,
                |s, v| s.shape.overhang.y_scale = v,
                0.25,
                0.2,
            ),
            (
                "shape.overhang.y_scale",
                y_scale,
                |s, v| s.shape.overhang.y_scale = v,
                4.0,
                4.1,
            ),
        ];
        let registry = registry();
        for (at, expected, set, bound, past) in table {
            let errors = |value: f32| {
                let mut s = core();
                set(&mut s, value);
                validate_worldgen(&s, &registry)
            };
            assert_eq!(errors(bound), [], "{at} {bound}");
            let refused = [ContentError::OutOfRange {
                at: at.into(),
                expected,
            }];
            let beyond = f32::MAX.copysign(past - bound);
            for value in [past, beyond, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                assert_eq!(errors(value), refused, "{at} {value}");
            }
        }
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
        // A watercourse's bed follows the sea: under the lowest sea it leaves the world.
        s.sea_level = WORLD_MIN_Y;
        let errors = validate_worldgen(&s, &registry());
        assert!(
            matches!(errors[..], [ContentError::LandOutOfWorld { lowest, .. }] if lowest < WORLD_MIN_Y),
            "{errors:?}"
        );
        s.courses = None;
        for (level, inside) in [
            (-512, true),
            (512, true),
            (i32::MIN, false),
            (i32::MAX, false),
        ] {
            s.sea_level = level;
            let outside = ContentError::OutOfRange {
                at: "sea_level".into(),
                expected: "-512 to 512",
            };
            let expected = if inside { vec![] } else { vec![outside] };
            assert_eq!(validate_worldgen(&s, &registry()), expected, "{level}");
        }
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
