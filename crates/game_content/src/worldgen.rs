//! `worldgen.ron`: the world generator's settings (the land's fields, biomes, features, caves) as
//! plain data. `game_worldgen` turns them into a generator; this module only parses and
//! validates them. Format rationale: ADR 0015, report "Voxel procedural generation design".

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::BlockRegistry;
use serde::Deserialize;

use crate::{ContentError, LoadError, ParseError, parse_ron};

mod biomes;
mod caves;
mod courses;
mod features;
mod fields;
mod fragments;
mod geology;
mod known_biomes;
mod programs;
mod rest;
mod surface;
mod validate;
mod veins;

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
    COURSE_SHORE_FROM, CourseFluid, CourseHead, CourseMeander, CourseMouth, CoursePool,
    CourseSettings, CourseShore, DEFAULT_NEAR, MAX_COURSE_DEPTH, MAX_COURSE_HEADS,
    MAX_COURSE_MOUTHS, MAX_COURSE_POOLS, MAX_COURSE_WIDTH, MAX_HEAD_LOBES, MAX_HEAD_RADIUS,
    course_heads, course_mouths, course_pools,
};
pub use features::{
    Bump, ClimateFit, FeatureCover, FeatureKind, FeaturePlacement, FeatureScatter, FeatureSettings,
    GRID_CELLS, Groves, KindBounds, KindWeight, MAX_DITHER, MAX_DRAWN_REACH, MAX_FEATURE_CELLS,
    MAX_FEATURE_HEIGHT, MAX_FEATURE_REACH, MAX_SCATTERS, MAX_STACKS, MAX_STEM_REACH, ScatterBase,
    ScatterStack, Span, cover_offsets, decoded_library, stem_states,
};
pub use fields::{
    AxesBox, ClimateFields, CourseValue, FIELD_COORDINATE_LIMIT, FieldGraph, FieldNode, Fractal,
    GraphNode, KnownCourses, MAX_FIELD_DEPTH, MAX_FIELD_NODES, MAX_FIELD_OCTAVES, MAX_FIELD_VALUE,
    MOUTH_FAR, NoiseBasis, OverhangSettings, ShapeChange, ShapeName, ShapeOperation, ShapeRanges,
    ShapeSettings, ShapeSlot, Slots, Warp,
};
pub use fragments::{
    CaveChanges, CourseChanges, FragmentSource, GeologyChanges, LandPart, MAIN_REALM,
    WorldgenFragment, fragment_file, merge_worldgen,
};
pub use geology::{
    GeologySettings, MAX_FOLD, MAX_PROVINCES, MAX_ROCK_LAYERS, MAX_ROCKS, ProvinceSettings, ROCK,
    RockLayer, RockSettings,
};
pub use known_biomes::{BiomeNumbers, WorldBiomes};
pub use programs::grow::{GrowthKit, RootKit, grow_program};
pub use programs::{
    MAX_FORK_DEPTH, MAX_PROGRAM_CELLS, MAX_PROGRAM_LEN, ProgramCell, ProgramError, decode_program,
    decode_program_turned, encode_program, program_bounds,
};
pub use rest::fluid_rest_hash;
pub use surface::{MAX_SURFACE_RULES, SurfaceRule, surface_order};
pub use validate::validate_worldgen;
use validate::{check_block, check_layers};
pub use veins::{
    MAX_VEIN_HEIGHTS, MAX_VEIN_REACH, MAX_VEIN_SHELLS, MAX_VEIN_WORK, MAX_VEINS, VEIN_CELLS,
    VeinFloor, VeinHeights, VeinHollow, VeinRadius, VeinRegion, VeinSettings, VeinShare, VeinShell,
};

/// At most this many biomes: the generator stores a biome as a `u8` index.
pub const MAX_BIOMES: usize = 256;
/// At most this many local places ([`BiomePlace`]).
pub const MAX_PLACES: usize = 32;
/// At most this many changes of the shape beside the courses.
pub const MAX_COURSE_RELIEF: usize = 64;
/// At most this many tags on one biome.
pub const MAX_BIOME_TAGS: usize = 16;
/// The deepest a biome may lie under the sea, in blocks: the world's own height.
pub const MAX_BIOME_DEPTH: i32 = 1024;
/// At most this many octaves per noise (cost grows linearly, detail vanishes beyond that).
pub const MAX_OCTAVES: u32 = 16;
/// At most this many surface blocks (top + filler) per column: the generator scans this far
/// above each chunk to find the air that decides the layers.
pub const MAX_SURFACE_DEPTH: i32 = 32;
/// At most this many layers under one top block.
pub const MAX_GROUND_LAYERS: usize = 8;
/// At most this many floor layers: the floor stays inside the world's lowest chunk.
pub const MAX_FLOOR_LAYERS: i32 = 32;
// The validation messages spell these program_bounds out ("1 to 16", "1 to 32", "at most 256 biomes",
// `&'static str`): changing a constant must change its message too.
const _: () = assert!(
    MAX_BIOMES == 256
        && MAX_PLACES == 32
        && MAX_COURSE_RELIEF == 64
        && MAX_BIOME_TAGS == 16
        && MAX_BIOME_DEPTH == 1024
        && MAX_OCTAVES == 16
        && MAX_SURFACE_DEPTH == 32
        && MAX_GROUND_LAYERS == 8
        && MAX_FLOOR_LAYERS == 32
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
///     // Optional: feature species and where they are placed (`FeatureSettings`).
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
    /// Solid terrain below the surface layers, by name; where there is a `geology`, its rocks are there.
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
    /// What changes the `shape` once the courses are found, by fields that may read them
    /// (`course(distance)`): a valley, a bank. Applied as the packs' changes of the shape are, in no order
    /// but its own, before a course digs its bed; where the courses go does not depend on it. At most 64.
    /// A `raise` beside a course raises the floor of the sea beyond its mouth too, and may shut it in: give it a
    /// `mask` that is 0 where the land is low.
    #[serde(default)]
    pub course_relief: Vec<ShapeChange>,
    /// Features (ADR 0015 amendment of 2026-12-20); left out, none.
    #[serde(default)]
    pub features: FeatureSettings,
    /// Caves (ADR 0015 caves amendment, `docs/specs/caves.md`); left out, none: chunks are the
    /// terrain alone, as before caves existed.
    #[serde(default)]
    pub caves: Option<CaveSettings>,
    /// The rocks under the land, by provinces and layers; left out, the `default_block` alone.
    #[serde(default)]
    pub geology: Option<GeologySettings>,
    /// Lodes of blocks laid in the rock (`docs/specs/veins.md`), in this order; left out, none:
    /// the rock is the `default_block` alone.
    #[serde(default)]
    pub veins: Vec<VeinSettings>,
}

impl WorldgenSettings {
    /// The fields resolved and checked, or every rule they break ([`validate_worldgen`] lists
    /// them too).
    pub fn field_graph(&self) -> Result<FieldGraph, Vec<ContentError>> {
        let fluid = KnownCourses {
            courses: self.courses.as_ref(),
            sea_level: self.sea_level,
            relief: &self.course_relief,
        };
        FieldGraph::new(
            &self.fields,
            &self.climate,
            &self.shape,
            &self.biomes,
            fluid,
            self.geology.as_ref(),
        )
    }

    /// This land, each of its biomes being also in the groups that the one of its name is in in `today`. For what
    /// names biomes from outside a land made before they had groups (creatures, loot): a land is generated from
    /// what it was made with.
    #[must_use]
    pub fn with_tags_of(&self, today: &Self) -> Self {
        let mut land = self.clone();
        for biome in &mut land.biomes {
            for now in today.biomes.iter().filter(|now| now.name == biome.name) {
                for tag in &now.tags {
                    if !biome.tags.contains(tag) {
                        biome.tags.push(tag.clone());
                    }
                }
            }
        }
        land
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

    /// The most solid blocks under air that are not the `default_block` in a column of this land, the top one
    /// included: `surface_depth`, or deeper `layers`.
    #[must_use]
    pub fn deepest_layers(&self) -> i32 {
        let all = self.biomes.iter().map(|biome| &biome.layers);
        all.chain(self.surface.iter().map(|rule| &rule.layers))
            .map(|layers| {
                let thick = layers.iter().map(|layer| layer.thick);
                thick.fold(1, i32::saturating_add)
            })
            .fold(self.surface_depth, i32::max)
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
        let (low, high) = bounds(slots.land_height);
        let (_, amplitude) = bounds(slots.land_amplitude);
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
        let own = courses.heights();
        // The land under a hollow is its bed, which strays from the field.
        let hollow = (low - own.strays).floor() as i32;
        let bed = (self.sea_level - own.deepest.ceil() as i32 - 1).min(hollow);
        let bank = (high.max(self.sea_level as f32) + own.raised).ceil() as i32;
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
    /// The block of the floor, by name.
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

/// One biome: a climate point and its surface layers. Those of the land share its climates among
/// themselves, those with a `depth` the sea's. Those with a `place` have no climate: a field says where
/// they are.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeSettings {
    /// `namespace:path`, unique.
    pub name: String,
    /// The groups it is in, of any pack: `tags: ["ns:cold"]`. Whatever lists biomes takes `"#ns:cold"`
    /// for all those of the group; one that no biome is in is refused there. At most 16.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Where it is: each column takes the biome whose climate is nearest to its own. Needed, but by a
    /// `place`, which has none.
    #[serde(default = "nowhere")]
    pub climate: BiomeClimate,
    /// A local place: what this biome takes over, and where. Left out, its climate says where it is.
    #[serde(default)]
    pub place: Option<BiomePlace>,
    /// Block right under air, by name, or `"rock"`: the rock of the place.
    pub top: String,
    /// The next solid blocks under the top one, by name, or `"rock"`.
    pub filler: String,
    /// What lies under the top block, from the top down, in place of the filler and of its depth: after it comes
    /// the file's `default_block`. At most 8 layers and 31 blocks. Left out: the filler, as deep as the file's
    /// `surface_depth`.
    #[serde(default)]
    pub layers: Vec<GroundLayer>,
    /// This biome's own shore; left out, the file's `shore_block`.
    #[serde(default)]
    pub shore: Option<BiomeShore>,
    /// How deep the ground lies under the sea where this biome is, in blocks of fluid (1 to
    /// [`MAX_BIOME_DEPTH`]); left out, it is one of the land. Where no biome's depth holds a column, and down to the land biome's own `shore`,
    /// the land biome of that climate goes on under the sea, over shore blocks.
    #[serde(default)]
    pub depth: Option<Span>,
}

impl BiomeSettings {
    /// Whether the climate of a column chooses it, on the land: neither of the sea nor a place.
    #[must_use]
    pub fn is_of_the_land(&self) -> bool {
        self.depth.is_none() && self.place.is_none()
    }

    /// Whether `wanted`, a name or `#` and a tag, is this biome or a group it is in.
    #[must_use]
    pub fn is_named(&self, wanted: &str) -> bool {
        match wanted.strip_prefix('#') {
            Some(tag) => self.tags.iter().any(|own| own == tag),
            None => self.name == wanted,
        }
    }
}

/// A local place: a biome that takes over some regions of the land where a field says so, whatever the
/// climate. It has all that a biome has, and ends where the field does.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomePlace {
    /// The biomes of the land it may take the place of, by name or by tag (`"#ns:tag"`); places and biomes of
    /// the sea in a tag are left alone.
    pub within: Vec<String>,
    /// A field: there where it is above 0. It may read what fluid is near (`course(distance)`).
    #[serde(rename = "where")]
    pub mask: String,
    /// -1000 to 1000: of two places that hold a column, the one of higher priority has it, then the first
    /// name.
    #[serde(default)]
    pub priority: i32,
}

/// The things of the packs that may want one place, in the order they are asked. `of` gives the priority
/// and the name of one: the highest priority first, then the first name, so that the packs' load order
/// never decides.
fn by_priority<T>(all: &[T], of: impl Fn(&T) -> (i32, &str)) -> Vec<&T> {
    let mut order: Vec<&T> = all.iter().collect();
    order.sort_by(|a, b| {
        let ((a, a_name), (b, b_name)) = (of(a), of(b));
        b.cmp(&a).then_with(|| a_name.cmp(b_name))
    });
    order
}

/// The local places in the order they are asked, each with its index in `biomes`: the first that holds a
/// column has it.
#[must_use]
pub fn biome_places(biomes: &[BiomeSettings]) -> Vec<(usize, &BiomePlace)> {
    let places: Vec<(usize, &BiomeSettings, &BiomePlace)> = biomes
        .iter()
        .enumerate()
        .filter_map(|(i, biome)| Some((i, biome, biome.place.as_ref()?)))
        .collect();
    by_priority(&places, |(_, biome, place)| (place.priority, &biome.name))
        .into_iter()
        .map(|&(i, _, place)| (i, place))
        .collect()
}

/// One layer of the ground, under the top block.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundLayer {
    /// By name, or `"rock"`.
    pub block: String,
    /// How many blocks of it, 1 to 31.
    pub thick: i32,
}

/// A biome's own shore: top and filler of its columns whose top block is `depth` below the sea
/// level at most, up to `sea_level + 1` (the file's `shore_block` lies deeper).
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeShore {
    /// By name, or `"rock"`.
    pub block: String,
    /// 0 to 64.
    pub depth: i32,
}

/// Climate point of a biome.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeClimate {
    /// Compared to the climate's `temperature` field.
    pub temperature: f32,
    /// Compared to the climate's `humidity` field.
    pub humidity: f32,
    /// Compared to the climate's `erosion` field.
    pub erosion: f32,
    /// A box around the point (Minecraft's climate intervals): its half
    /// width on each axis, 0 to 2; a climate inside the box is at distance 0 from the biome,
    /// one outside at its distance to the box. Left out: the point alone (what every biome
    /// was before), so a biome a mod adds with a box keeps its region without moving the
    /// others' borders inside it.
    #[serde(default)]
    pub spread: Option<BiomeSpread>,
}

impl BiomeClimate {
    /// The climate of a biome that gives none: no column has it.
    pub const NOWHERE: Self = Self {
        temperature: f32::INFINITY,
        humidity: f32::INFINITY,
        erosion: f32::INFINITY,
        spread: None,
    };
}

fn nowhere() -> BiomeClimate {
    BiomeClimate::NOWHERE
}

/// A biome's half widths around its climate point, each 0 to 2; an axis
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

/// What names the biomes of `lands`: their names, those of the caves too, and `#` with each of their tags.
pub(crate) fn biomes_of(lands: &[&WorldgenSettings]) -> BTreeSet<String> {
    let mut known = BTreeSet::new();
    for land in lands {
        for biome in &land.biomes {
            known.insert(biome.name.clone());
            known.extend(biome.tags.iter().map(|tag| format!("#{tag}")));
        }
        let caves = land.caves.iter().flat_map(|caves| &caves.biomes);
        known.extend(caves.map(|biome| biome.name.clone()));
    }
    known
}

#[cfg(test)]
mod tests;
