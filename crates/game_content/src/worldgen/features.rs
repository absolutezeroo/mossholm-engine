//! The `features` section of `worldgen.ron` (ADR 0015 amendments of 2026-12-20 and, for
//! programs, of 2026-12-21): feature kinds drawn from pre-grown programs,
//! and where each biome places them. This module parses and validates them; `game_worldgen`
//! places and draws them.
//!
//! A feature stands on its **anchor**, the air cell right above its column's terrain top. Its
//! kind names a program library (`programs`, size classes of program texts, written by
//! `cargo xtask grow` between its markers), a **stem** (a `branching` block type: each cell's
//! radius comes from the pipe model, `taper` plus the areas of its children), and an optional
//! **cover** stamped around its thin cells. Every offset below counts from the anchor
//! (0 = the anchor itself).
//!
//! A kind with a `lift` (ADR 0015) has its anchor raised above the ground, or above the
//! sea level when that is higher, and its programs may go below their origin: the stem stands on
//! roots, drawn down to the terrain and never into it.
//!
//! What is too small for a grid is strewn column by column: [`scatter`].

mod scatter;
mod validate;

use std::collections::BTreeMap;

use game_voxel::{BlockId, BlockRegistry, shape::MAX_BRANCH_RADIUS};
use serde::Deserialize;

use super::NoiseSettings;
use super::programs::{ProgramCell, decode_program};

pub use scatter::{FeatureScatter, MAX_SCATTERS, MAX_STACKS, ScatterBase, ScatterStack};
pub(super) use validate::validate_features;

/// How far a feature may reach sideways from its anchor, in blocks. A chunk draws the anchors
/// of the 3×3 chunk columns around its own, and each anchor lies in its own chunk column (grid
/// cells divide 32), so a reach of at most 32 is always seen.
pub const MAX_FEATURE_REACH: i32 = 32;
/// A feature's height above its anchor, at most: its highest offset is below this.
pub const MAX_FEATURE_HEIGHT: i32 = 32;
/// How far a feature's stem may reach sideways from its anchor. Features yield to each other
/// by priority (a lower one drops what would touch a higher one's stem); a chunk decides that
/// alike for every feature it draws when every stem that could touch one is among the 3×3
/// chunk columns' anchors (ADR 0015 amendment of 2026-12-21, [`MAX_DRAWN_REACH`]).
pub const MAX_STEM_REACH: i32 = 10;
/// Twice a kind's stem reach plus its cover's radius, at most. A feature may show in a chunk
/// column by the edge of its cover alone, its anchor `stem + cover` blocks away; its farthest
/// stem cell is then `stem` farther, and a stem touching that one has its anchor up to
/// `1 + MAX_STEM_REACH` farther still, which must be at most 32 for the chunk to see it.
pub const MAX_DRAWN_REACH: i32 = MAX_FEATURE_REACH - 1 - MAX_STEM_REACH;
/// At most this many kinds, placements, kinds per placement and ground blocks per placement:
/// the generator walks these lists for every candidate.
pub const MAX_KINDS: usize = 64;
pub const MAX_PLACEMENTS: usize = 64;
pub const MAX_PLACEMENT_KINDS: usize = 16;
pub const MAX_GROUND: usize = 16;
/// At most this many program libraries, size classes per library and programs per class.
pub const MAX_LIBRARIES: usize = 64;
pub const MAX_SIZE_CLASSES: usize = 8;
pub const MAX_CLASS_PROGRAMS: usize = 32;
/// A stem cell's area grows by its `taper`, 1 to this, on top of its children's.
pub const MAX_TAPER: u32 = 64;
/// A `widen` area is 1 to this.
pub const MAX_WIDEN: u32 = 4096;
/// A cover reaches 0 to this many cells sideways and up or down from a stem cell.
pub const MAX_COVER_RADIUS: i32 = 4;
pub const MAX_COVER_HEIGHT: i32 = 3;
/// A `lift` is 0 to this, a program goes at most [`MAX_ROOT_DEPTH`] below its origin, and a
/// placement's `above_sea` lies in these bounds.
pub const MAX_LIFT: i32 = 8;
pub const MAX_ROOT_DEPTH: i32 = 24;
pub const ABOVE_SEA: std::ops::RangeInclusive<i32> = -1024..=64;
/// A placement's slope limit, in blocks of height difference between the anchor's neighbours.
pub const MAX_SLOPE: i32 = 16;
/// A kind's weight in a placement is 1 to this.
pub const MAX_WEIGHT: u32 = 1000;
/// The grid cells a placement may use: each divides 32, so every cell lies in one chunk column.
pub const GRID_CELLS: [i32; 4] = [4, 8, 16, 32];
/// The most feature cells the placements of one biome may draw per chunk column, at their worst
/// (features per chunk column times each one's largest cell count): a chunk column's view reads
/// its 3×3 neighbours' features, so this bounds the generator's work and memory per chunk
/// column whatever a pack writes.
pub const MAX_FEATURE_CELLS: i64 = 65_536;
// The validation messages spell these bounds out (`&'static str`): changing a constant must
// change its message too.
const _: () = assert!(
    MAX_FEATURE_REACH == 32
        && MAX_FEATURE_HEIGHT == 32
        && MAX_STEM_REACH == 10
        && MAX_DRAWN_REACH == 21
        && MAX_KINDS == 64
        && MAX_PLACEMENTS == 64
        && MAX_PLACEMENT_KINDS == 16
        && MAX_GROUND == 16
        && MAX_LIBRARIES == 64
        && MAX_SIZE_CLASSES == 8
        && MAX_CLASS_PROGRAMS == 32
        && MAX_TAPER == 64
        && MAX_WIDEN == 4096
        && MAX_COVER_RADIUS == 4
        && MAX_COVER_HEIGHT == 3
        && MAX_LIFT == 8
        && MAX_ROOT_DEPTH == 24
        && *ABOVE_SEA.start() == -1024
        && *ABOVE_SEA.end() == 64
        && MAX_SLOPE == 16
        && MAX_WEIGHT == 1000
        && MAX_FEATURE_CELLS == 65_536
);

/// `features: (programs: {..}, kinds: [..], placements: [..], scatters: [..])`; left out, no
/// feature is generated.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureSettings {
    /// Program libraries by name: size classes, smallest first, each a list of program texts
    /// (`decode_program`). Written by `cargo xtask grow` between its markers, never by hand.
    #[serde(default)]
    pub programs: BTreeMap<String, Vec<Vec<String>>>,
    /// The kinds of feature the placements may draw, by name.
    #[serde(default)]
    pub kinds: Vec<FeatureKind>,
    /// Where they grow: one entry per biome and grid (a biome may have several).
    #[serde(default)]
    pub placements: Vec<FeaturePlacement>,
    /// What is strewn over the ground and the sea, column by column.
    #[serde(default)]
    pub scatters: Vec<FeatureScatter>,
}

/// One kind of feature. Its random choices (size class, program, turn, skipped cover) come
/// from position hashes salted by its name, so renaming it changes every such feature.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureKind {
    /// `namespace:path`, unique among kinds and every salt of the file.
    pub name: String,
    /// A library of `programs`, by name.
    pub programs: String,
    /// The stem's block type, by name: a `branching` type (radius 1 to 8), or a full cube, the
    /// same at every radius.
    pub stem: String,
    /// The area a stem cell adds to its children's (the pipe model, in squared sixteenths):
    /// its radius is the rounded-up square root of the sum, at most 8.
    pub taper: u32,
    /// The thickest a cell reached by a sideways step may be (1 to 7: a full cube lying on
    /// its side would show its look upright).
    pub limb_radius: u8,
    /// The block stamped around thin stem cells, if any.
    pub cover: Option<FeatureCover>,
    /// A thick stem: a stem cell whose area is at least this (1 to 4096)
    /// takes the 2×2 column it starts, the cells east, south and south-east of it, at radius
    /// 8. Left out: one cell wide everywhere.
    #[serde(default)]
    pub widen: Option<u32>,
    /// Raised on roots: the anchor stands this many cells higher (0 to 8), above the ground or
    /// the sea level, whichever is higher, and the programs may go below their origin (24
    /// cells at most), drawn above each column's terrain only. Its placements need an
    /// `above_sea`. Left out, 0: the anchor on the ground, nothing below it.
    #[serde(default)]
    pub lift: i32,
}

/// What a kind stamps around its thin stem cells: a round disc of cells, a layer or more, written only into
/// air, below the stem in the merge.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureCover {
    /// The block, by full state key.
    pub block: String,
    /// Stem cells of this radius or thinner get a cover (1 to 8).
    pub around: u8,
    /// Its reach sideways (0 to 4: cells with `dx² + dz² <= r² + r`).
    pub radius: i32,
    /// Its reach up and down (0 to 3 layers each side).
    pub height: i32,
    /// An outer cover cell (on the disc's rim or its top or bottom layer) is skipped with this
    /// chance (0 to 1): a ragged edge.
    pub skip: f32,
    /// Around the stem cells below the origin too (a kind with a `lift`); left out, roots are
    /// bare.
    #[serde(default)]
    pub roots: bool,
}

/// An inclusive range of whole numbers, `(min: 4, max: 6)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub min: i32,
    pub max: i32,
}

/// Where features grow: a jittered grid over a biome, one candidate anchor per cell.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeaturePlacement {
    /// A biome of the file's `biomes`, by name, or all those of a tag (`"#ns:tag"`), which are then
    /// all of the land or all of the sea.
    pub biome: String,
    /// Name hashed into the world seed for this grid's anchors and choices: renaming it moves
    /// every feature it places. Unique among every salt of the file.
    pub salt: String,
    /// The grid cell's side, in blocks: 4, 8, 16 or 32.
    pub cell: i32,
    /// How far an anchor may move from its cell's centre, 0 to `cell / 2 - 1`: an anchor lies
    /// `cell / 2 - spread` to `cell / 2 + spread - 1` from its cell's origin (`cell / 2` for
    /// 0), so at least one column from its cell's sides: its four neighbours, which the slope
    /// test reads, are in its own chunk column.
    pub spread: i32,
    /// The chance a cell grows a feature, 0 to 1 (before `groves`).
    pub chance: f32,
    /// Groves: the chance is multiplied by this noise mapped from `low` (0) to `high` (1),
    /// clamped; left out, the chance is even.
    /// Placements and scatters that write one noise alike, salt included, share its groves.
    pub groves: Option<Groves>,
    /// The largest height difference between the anchor's opposite neighbours, in blocks.
    pub max_slope: i32,
    /// The blocks a feature may stand on (the column's top block), by full state key; `"rock"` for every rock of the
    /// land.
    pub ground: Vec<String>,
    /// The heights of ground it grows on, counted from the sea level (-1024 to 64: below 0 under
    /// the sea); left out, any.
    #[serde(default)]
    pub above_sea: Option<Span>,
    /// The kinds drawn, each with its weight.
    pub kinds: Vec<KindWeight>,
    /// Density by climate: the chance is also multiplied by this fit of
    /// the anchor's climate; left out, the chance is the same in the whole biome.
    #[serde(default)]
    pub density: Option<ClimateFit>,
    /// Border dithering: each candidate reads its biome this many blocks
    /// at most from its anchor (a hashed offset on x and z, 0 to [`MAX_DITHER`]), so features
    /// of neighbouring biomes interleave along a border the surface keeps sharp; 0, the
    /// default: the anchor's own biome.
    #[serde(default)]
    pub dither: i32,
}

/// The farthest a candidate reads its biome from its anchor (`dither`), in blocks.
pub const MAX_DITHER: i32 = 16;

/// A bump over one climate value (Veloren's suitability): 1 at `center`,
/// falling smoothly to 0 at `center ± half_width` and beyond, `(1 − clamp((x − c) / w, −1,
/// 1)²)²`: multiplications and a comparison only (the crate's float rule).
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bump {
    /// Where it is 1 (-2 to 2: the climate noises lie in -1 to 1).
    pub center: f32,
    /// Where it reaches 0 from its centre, more than 0 and at most 4.
    pub half_width: f32,
}

impl Bump {
    /// Its value at `x`, 0 to 1.
    #[must_use]
    pub fn at(self, x: f32) -> f32 {
        let t = ((x - self.center) / self.half_width).clamp(-1.0, 1.0);
        let u = 1.0 - t * t;
        u * u
    }
}

/// Where on the climate something thrives: the product of the bumps given,
/// at least one.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClimateFit {
    #[serde(default)]
    pub temperature: Option<Bump>,
    #[serde(default)]
    pub humidity: Option<Bump>,
}

impl ClimateFit {
    /// Its value for a climate's temperature and humidity, 0 to 1.
    #[must_use]
    pub fn at(self, temperature: f32, humidity: f32) -> f32 {
        self.temperature.map_or(1.0, |bump| bump.at(temperature))
            * self.humidity.map_or(1.0, |bump| bump.at(humidity))
    }
}

/// A noise that gathers features into groves.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Groves {
    /// One value for each block column: features gather where it is high.
    pub noise: NoiseSettings,
    /// At or below this noise value, no feature.
    pub low: f32,
    /// At or above this noise value, the full chance.
    pub high: f32,
}

/// One kind of a placement and how often it is drawn.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindWeight {
    /// A kind of `features.kinds`, by name.
    pub kind: String,
    /// 1 to 1000, relative to the placement's other kinds.
    pub weight: u32,
    /// Per-kind climate weights: the weight is multiplied by this fit of
    /// the anchor's climate, so a kind fades toward the side of the biome it does not suit;
    /// left out, the same everywhere. A candidate where every weight is 0 grows nothing.
    #[serde(default)]
    pub climate: Option<ClimateFit>,
}

/// What a kind's programs measure, from their decoded cells (validated, so the measures are
/// exact): the farthest stem and cover cell sideways, the highest cell, the most cells one
/// feature draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct KindBounds {
    pub stem_reach: i32,
    pub reach: i32,
    pub top: i32,
    /// The lowest stem cell, 0 or below.
    pub bottom: i32,
    pub cells: i64,
}

/// How many distinct cells `stems` and their `cover` stamps (`reach`: the cover's farthest
/// offset sideways and up or down) make: a bit per cell of their box (a feature's box is small:
/// its stem within its reach, a few thousand cells), each stamp an index, never a set's insert
/// (validation runs at every server start); a box past a million cells (a program the
/// validation refuses anyway) is counted by a sort instead.
fn covered_cells(stems: &[[i32; 3]], cover: &[([i32; 3], bool)], reach: [i32; 2]) -> i64 {
    let (Some(lo), Some(hi)) = (
        stems
            .iter()
            .copied()
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])]),
        stems
            .iter()
            .copied()
            .reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]),
    ) else {
        return 0;
    };
    let [side, up] = reach;
    let lo = [lo[0] - side, lo[1] - up, lo[2] - side];
    let size = [
        (hi[0] + side - lo[0] + 1) as usize,
        (hi[1] + up - lo[1] + 1) as usize,
        (hi[2] + side - lo[2] + 1) as usize,
    ];
    let stamps = || {
        stems.iter().flat_map(move |at| {
            std::iter::once(*at).chain(
                cover
                    .iter()
                    .map(move |(o, _)| [at[0] + o[0], at[1] + o[1], at[2] + o[2]]),
            )
        })
    };
    let volume = size[0].saturating_mul(size[1]).saturating_mul(size[2]);
    if volume > 1 << 20 {
        let mut all: Vec<[i32; 3]> = stamps().collect();
        all.sort_unstable();
        all.dedup();
        return all.len() as i64;
    }
    let mut bits = vec![0_u64; volume.div_ceil(64)];
    for at in stamps() {
        let index = (at[0] - lo[0]) as usize
            + size[0] * ((at[2] - lo[2]) as usize + size[2] * (at[1] - lo[1]) as usize);
        if let Some(word) = bits.get_mut(index / 64) {
            *word |= 1 << (index % 64);
        }
    }
    bits.iter().map(|word| i64::from(word.count_ones())).sum()
}

/// The offsets a cover stamps around a stem cell (`dx² + dz² <= r² + r`, `|dy| <= h`) and
/// whether each is on its rim (skippable): the one definition, shared with `game_worldgen`.
#[must_use]
pub fn cover_offsets(radius: i32, height: i32) -> Vec<([i32; 3], bool)> {
    let mut offsets = Vec::new();
    let inner = (radius - 1) * radius;
    for dy in -height..=height {
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                let d = dx * dx + dz * dz;
                if d > radius * radius + radius {
                    continue;
                }
                let rim = d > inner || (height > 0 && dy.abs() == height);
                offsets.push(([dx, dy, dz], rim));
            }
        }
    }
    offsets
}

impl FeatureKind {
    /// The bounds of this kind's programs in `programs` (decoded; a program that does not
    /// decode counts for nothing: `validate_features` reports it).
    #[must_use]
    pub fn bounds(&self, programs: &BTreeMap<String, Vec<Vec<String>>>) -> KindBounds {
        let cover = self
            .cover
            .as_ref()
            .map(|cover| cover_offsets(cover.radius, cover.height))
            .unwrap_or_default();
        let (cover_reach, cover_height) = self
            .cover
            .as_ref()
            .map_or((0, 0), |cover| (cover.radius.max(0), cover.height.max(0)));
        let mut bounds = KindBounds::default();
        for text in programs.get(&self.programs).into_iter().flatten().flatten() {
            let Ok(cells) = decode_program(text) else {
                continue;
            };
            // A widened cell's 2×2 column, counted wherever it could be (a bound).
            let footprint: &[[i32; 3]] = if self.widen.is_some() {
                &[[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1]]
            } else {
                &[[0, 0, 0]]
            };
            let mut stems: Vec<[i32; 3]> = Vec::with_capacity(cells.len() * footprint.len());
            for at in cells.iter().flat_map(|cell| {
                footprint.iter().map(move |d| {
                    [
                        cell.pos[0] as i32 + d[0],
                        cell.pos[1] as i32 + d[1],
                        cell.pos[2] as i32 + d[2],
                    ]
                })
            }) {
                bounds.stem_reach = bounds.stem_reach.max(at[0].abs()).max(at[2].abs());
                // A 2×2 column turned with its program may reach one further on either side.
                if self.widen.is_some() {
                    bounds.stem_reach = bounds.stem_reach.max(at[0].abs() + 1).max(at[2].abs() + 1);
                }
                bounds.top = bounds.top.max(at[1] + cover_height);
                bounds.bottom = bounds.bottom.min(at[1]);
                stems.push(at);
            }
            bounds.cells =
                bounds
                    .cells
                    .max(covered_cells(&stems, &cover, [cover_reach, cover_height]));
            bounds.reach = bounds.reach.max(bounds.stem_reach + cover_reach);
        }
        bounds
    }
}

impl FeatureSettings {
    /// How many cells anything here may take over the ground it stands on, or over the sea where
    /// that is higher; 0 when nothing is placed. `bounds`: what each of `kinds` measures.
    #[must_use]
    pub fn reach_up<'a>(
        &self,
        bounds: impl IntoIterator<Item = (&'a FeatureKind, KindBounds)>,
    ) -> i32 {
        // Saturating: a refused number is measured too.
        let kinds = bounds
            .into_iter()
            .filter(|_| !self.placements.is_empty())
            .map(|(kind, bounds)| bounds.top.saturating_add(kind.lift).saturating_add(1));
        let stacks = self.scatters.iter().flat_map(|scatter| &scatter.stacks);
        kinds
            .chain(stacks.map(|stack| stack.height.max))
            .fold(0, i32::max)
    }

    /// Every salt the features hash into the seed, with its path: kind names, the salts of the
    /// placements and scatters, grove noises (one that several share, once). `validate_worldgen`
    /// checks them with the other salts.
    pub(super) fn salts(&self) -> impl Iterator<Item = (String, &String)> {
        let kinds = self
            .kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| (format!("features.kinds[{i}].name"), &kind.name));
        let placements = self
            .placements
            .iter()
            .map(|placement| (&placement.salt, &placement.groves));
        let scatters = self
            .scatters
            .iter()
            .map(|scatter| (&scatter.salt, &scatter.groves));
        let sown = placements
            .enumerate()
            .map(|(i, own)| (format!("features.placements[{i}]"), own))
            .chain(
                scatters
                    .enumerate()
                    .map(|(i, own)| (format!("features.scatters[{i}]"), own)),
            );
        let mut noises: Vec<&NoiseSettings> = Vec::new();
        kinds.chain(sown.flat_map(move |(at, (salt, groves))| {
            let groves = groves.as_ref().filter(|groves| {
                let shared = noises.contains(&&groves.noise);
                noises.push(&groves.noise);
                !shared
            });
            let groves =
                groves.map(|groves| (format!("{at}.groves.noise.salt"), &groves.noise.salt));
            std::iter::once((format!("{at}.salt"), salt)).chain(groves)
        }))
    }
}

/// The ids of `stem`'s states of radius 1 to 8, in order, when it is a `branching` block type
/// whose states `[radius=1]` to `[radius=8]` are exactly those radii; a full cube that needs no
/// support, by full state key, is the same at each. On an untyped registry
/// (the generator tests' synthetic ones), the eight names alone: content registries are always
/// typed, as the cave columns' `tapered` rule reads them.
#[must_use]
pub fn stem_states(registry: &BlockRegistry, stem: &str) -> Option<[BlockId; 8]> {
    if let Some(id) = registry.id_of(stem)
        && id != BlockId::AIR
        && registry.collision(id).is_full()
        && registry.required_support(id).is_none()
        && !registry.is_part(id)
    {
        return Some([id; 8]);
    }
    let mut ids = [BlockId::AIR; 8];
    for (slot, radius) in ids.iter_mut().zip(1..=MAX_BRANCH_RADIUS) {
        let id = registry.id_of(&format!("{stem}[radius={radius}]"))?;
        let typed = registry.block_type(id).is_some();
        if typed && registry.branch(id).map(|(r, _)| r) != Some(radius) {
            return None;
        }
        *slot = id;
    }
    Some(ids)
}

/// The decoded programs of `library`: classes of programs, each a list of cells (validated
/// settings; a program that does not decode is left out).
#[must_use]
pub fn decoded_library(
    programs: &BTreeMap<String, Vec<Vec<String>>>,
    library: &str,
) -> Vec<Vec<Vec<ProgramCell>>> {
    programs
        .get(library)
        .map(|classes| {
            classes
                .iter()
                .map(|class| {
                    class
                        .iter()
                        .filter_map(|text| decode_program(text).ok())
                        .collect()
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
