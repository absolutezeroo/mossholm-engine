//! Grass blade generation (step G5 of `reports/Stylized grass.md`, refined after the owner's
//! first look): dense, thin, tapered geometric blades on the same sites as the cards
//! ([`super::cards`]), no texture.
//!
//! A pure function of the chunk, the chunk above it, the looks and the density of each 8×8
//! column **section** of the chunk ([`Lod`]), run in a grass build task off the main thread
//! (`super::field`). Each blade is a strip of [`BladeParams`]'s segments narrowing to a point,
//! built from an integer hash of its block's world position and its **rank** in the block,
//! and from slow value noises of its world position (no RNG, no world seed, ADR 0022's rule
//! for looks): the same blade in every build, session and client. Roots follow a
//! low-discrepancy sequence by rank (R2, shifted, turned or mirrored per block, then each
//! root jittered a little so the sequence's lattice does not repeat block after block), so
//! the first `n` blades of a block cover its face evenly for any `n`: the shader thins blades
//! by rank with distance (`blade_offset` in `grass.wesl`) and a section's mesh holds only the
//! ranks it can show.
//!
//! # Variety
//!
//! - **Kinds** ([`BladeKind`]): every blade picks one of the configured kinds by weight, the
//!   weights swayed by a slow noise per kind, so kinds gather in patches (thin tall blades
//!   here, short wide ones there); each kind has its size, curve and lean ranges and a factor
//!   on the block's tint.
//! - **Height**: the kind's height range, times a patch factor from a slow two-octave noise
//!   sharpened toward its extremes (clearly taller and clearly shorter patches), times
//!   `tall_blade_factor` for a few blades.
//! - **Shape**: a random yaw (the side the blade faces and curves toward), a straight lean in
//!   a direction of its own, a quadratic curve, and a twist along its length (each vertex
//!   carries its own yaw: the faces turn).
//!
//! # Edges: blades never hang over a step
//!
//! A root always stands on its block's top face. Each side of the face is **open** when the
//! three columns across it (the neighbour and its two diagonals) are sites at the same level
//! (grass with air above): grass continues there, and a blade may lean over it (the region it
//! may reach ends one block past an open side). Otherwise the side is **closed** (a step down,
//! a cliff, a wall, a path): the blade's still shape, width widened by the farthest thinning
//! (`max_widen`) included, stays within the face on that side: roots of a closed side keep
//! half a widened width from it, and the lean and curve of a blade are scaled down until
//! every vertex fits (checked at `CHECK_LEVELS` heights, which hold every level of every
//! segment count; the region is a box, convex, so vertices inside keep the triangles inside).
//! The shader then bends a blade (wind, characters, view lean) by at most what keeps it within
//! `blade_edge_slack` of a closed side, per direction ([`BendRoom`]): a blade at a cliff edge
//! still bends inward and along the edge, only less outward. The columns across a **chunk
//! border** are read in the chunk beside ([`Sides`]: the 8 chunks around at the same level,
//! each with the chunk above it for its top layer), so a step lying exactly on a chunk
//! border closes like any other. A side chunk not loaded yet counts as open (terrain running
//! on, the common case): the field rebuilds the grass when it loads (`super::field`).
//!
//! # Why baked meshes (not vertex pulling)
//!
//! Estimated with the defaults (20 blades per block, 3 segments near, 2 far, every blade
//! within 16 blocks, 25 % from 36 blocks, 8 density steps, 48-block radius, 8×8-column
//! sections, nothing in sections past the radius): about 0.62 to 0.68 M vertices on a flat
//! meadow (about 2200 blocks at 140 vertices each near the camera, about 25 to 50 per block
//! farther), against about 0.8 to 1 M for the terrain; 143 k for the densest chunk (1024
//! blocks × 20 blades × 7 vertices). At 32 bytes per vertex, about 22 MB of GPU memory. The
//! radius follows the view distance up to 80 blocks (`super::reach`): there the meadow
//! estimate grows to about 1.3 M, near `max_total_vertices`. Vertex pulling (a few bytes per
//! blade in a storage buffer, the blade rebuilt in the shader from `vertex_index`) would cut
//! the memory about four times but draws the same number of vertices, needs the geometry
//! written a second time in WGSL (untestable here, unlike this module) and leaves Bevy's mesh
//! path. Per-section meshes (8×8 columns, `super::field`) keep everything the cards already
//! have: async builds, edits in their frame, one batch, bounds, the radius and its hysteresis.

use std::f32::consts::TAU;

use bevy::{
    asset::RenderAssetUsages,
    camera::primitives::Aabb,
    mesh::{AttributeQuantization, Indices, MeshVertexAttribute},
    prelude::*,
    render::render_resource::{PrimitiveTopology, VertexFormat},
};
use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos, ChunkStorage, ColumnMask, LocalPos};

use super::cards::{Above, CoverLooks, clamp_or_min, for_each_site, grass_seed, site_tint, unit};
use super::field::{MAX_RADIUS, sane_radius};
use super::reach::GrassReach;
use super::{BladeKind, GrassSettings, MAX_BEND};

/// Per vertex of a blade: its still offset from the blade's root (xyz, in blocks, lean, curve
/// and width included) and the yaw of the blade at that height (w, radians: the root's yaw
/// plus the twist so far). Built as `Float32x4`, stored as `Float16x4` (offsets within ±2
/// blocks keep about a thousandth of a block). Bound at `material::GRASS_DATA_LOCATION`,
/// where cards bind their root ([`super::cards`]).
pub const ATTRIBUTE_BLADE: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassBlade", 2_614_970_014, VertexFormat::Float32x4);

/// Most blades per block. A hard bound, not a tunable (ranks are exact in a half float).
pub const MAX_BLADES_PER_BLOCK: u8 = 64;
/// Most segments per blade.
pub const MAX_SEGMENTS: u8 = 4;
/// Most density steps ([`GrassSettings::lod_levels`]).
pub const MAX_LOD_LEVELS: u8 = 8;
/// Widest a thinned blade gets, as a factor of its width.
pub const MAX_WIDEN: f32 = 3.0;
/// Most kinds of blades ([`GrassSettings::blade_kinds`]): a fixed array keeps
/// [`BladeParams`] `Copy` for the build tasks.
pub const MAX_BLADE_KINDS: usize = 8;
/// Largest twist of a blade from root to tip, in radians: each segment turns by less than a
/// quarter turn, so its triangles keep facing the side the yaw says.
pub const MAX_TWIST: f32 = 1.0;
/// Largest height factor of the blades that stand out.
pub const MAX_TALL_FACTOR: f32 = 2.0;
/// Farthest a bent blade may pass a closed edge, in blocks.
pub const MAX_EDGE_SLACK: f32 = 0.25;

/// Columns per side of a section: the density is chosen per 8×8 columns of a chunk (all its
/// height), so the chunk under the camera is not dense in its far corners.
pub const SECTION_SIZE: u16 = 8;
const SECTIONS_PER_SIDE: usize = (CHUNK_SIZE as usize) / SECTION_SIZE as usize;
/// Sections per chunk.
pub const SECTIONS: usize = SECTIONS_PER_SIDE * SECTIONS_PER_SIDE;

/// Blades per block of each section of a chunk, indexed by [`section_of`]. Cards ignore it.
pub type Lod = [u8; SECTIONS];

/// A set of the sections of a chunk (bit `s` for section `s`, [`section_of`]): the grass of
/// each section is its own mesh, so an edit rebuilds only the sections it touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SectionMask(u16);

impl SectionMask {
    /// Every section of the chunk.
    pub const ALL: Self = Self(u16::MAX);

    /// Section `section` alone; nothing past [`SECTIONS`].
    pub fn one(section: usize) -> Self {
        Self(
            u32::try_from(section)
                .ok()
                .and_then(|s| 1_u16.checked_shl(s))
                .unwrap_or(0),
        )
    }

    pub fn contains(self, section: usize) -> bool {
        !(self & Self::one(section)).is_empty()
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    /// The sections, in increasing order.
    pub fn iter(self) -> impl Iterator<Item = usize> {
        (0..SECTIONS).filter(move |&s| self.contains(s))
    }

    /// The sections holding any of `columns`.
    pub fn of_columns(columns: &ColumnMask) -> Self {
        (0..SECTIONS)
            .filter(|&s| {
                let (x, z) = section_columns(s);
                columns.any_in(x, z)
            })
            .fold(Self::default(), |mask, s| mask | Self::one(s))
    }

    /// The columns `(x0..x1, z0..z1)` of the box holding these sections, `None` without any.
    pub(super) fn bounds(self) -> Option<((u16, u16), (u16, u16))> {
        self.iter()
            .map(section_columns)
            .reduce(|(ax, az), (bx, bz)| {
                (
                    (ax.0.min(bx.0), ax.1.max(bx.1)),
                    (az.0.min(bz.0), az.1.max(bz.1)),
                )
            })
    }
}

impl std::ops::BitOr for SectionMask {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitAnd for SectionMask {
    type Output = Self;
    fn bitand(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

impl FromIterator<usize> for SectionMask {
    fn from_iter<I: IntoIterator<Item = usize>>(sections: I) -> Self {
        sections
            .into_iter()
            .fold(Self::default(), |mask, s| mask | Self::one(s))
    }
}

/// The columns `(x0..x1, z0..z1)` of section `section` (the last one past [`SECTIONS`]).
pub fn section_columns(section: usize) -> ((u16, u16), (u16, u16)) {
    let side = SECTIONS_PER_SIDE.max(1);
    let section = section.min(SECTIONS - 1);
    // At most `SECTIONS_PER_SIDE` (4): fits a `u16`.
    let (sx, sz) = ((section % side) as u16, (section / side) as u16);
    let span = |s: u16| (s * SECTION_SIZE, (s + 1) * SECTION_SIZE);
    (span(sx), span(sz))
}

/// Sanity bounds of the blade sizes, in blocks (a bad setting is clamped, never a panic).
const MIN_BLADE_SIZE: f32 = 0.01;
const MAX_BLADE_HEIGHT: f32 = 2.0;
const MAX_BLADE_WIDTH: f32 = 0.5;
const MAX_CURVE: f32 = 1.0;
const MAX_LEAN: f32 = 1.0;
/// Largest weight of a kind (any finite value would do; it keeps the sum finite).
const MAX_KIND_WEIGHT: f32 = 1e6;
/// Largest factor on the tint of a kind (the result is clamped to 1 anyway).
const MAX_KIND_TINT: f32 = 4.0;
/// Bounds of the height patch factors.
const MIN_PATCH_FACTOR: f32 = 0.1;
const MAX_PATCH_FACTOR: f32 = 2.0;
/// Bounds of a noise cell, in blocks: the noises divide by it.
const MIN_NOISE_CELL: f32 = 0.5;
const MAX_NOISE_CELL: f32 = 4096.0;
/// Thinnest density, so the shader's `1 / sqrt(density)` stays finite.
const MIN_DENSITY: f32 = 0.05;
/// Narrowest density band, in blocks: the slope divides by it.
const MIN_DENSITY_BAND: f32 = 0.01;
/// Fewest vertices allowed per section: one blade of one segment (a triangle).
const MIN_CHUNK_VERTICES: usize = 3;
/// Levels of a blade's check table ([`Blade::directions`]): `CHECK_LEVELS + 1` heights.
const LEVELS: usize = CHECK_LEVELS as usize + 1;
/// Heights at which a blade is checked against its region: `t = i / CHECK_LEVELS` holds every
/// vertex level `k / n` of every segment count `n` up to [`MAX_SEGMENTS`] (12 is a multiple
/// of 1, 2, 3 and 4: checked by a test), so a blade fits the same at every density step.
const CHECK_LEVELS: u8 = 12;

/// The R2 sequence's steps (Roberts, "The unreasonable effectiveness of quasirandom
/// sequences", 2018): 1/φ₂ and 1/φ₂², φ₂ the plastic number. Point `n` is
/// `fract(shift + n × step)`: any run of consecutive points spreads evenly over the square.
const R2_STEP: [f32; 2] = [0.754_877_7, 0.569_840_3];

/// `hash` index of a site's own values (its sequence shift and symmetry), apart from its
/// blades' ranks.
const SITE_INDEX: u32 = u32::MAX;
/// `hash` indices of the noise lattices (cells hashed like blocks at y = 0), far from the
/// ranks; the kind noise uses one lattice per kind, from `KIND_NOISE`.
const HEIGHT_NOISE: u32 = 0x4000_0000;
const HEIGHT_DETAIL_NOISE: u32 = 0x4000_0001;
const KIND_NOISE: u32 = 0x4100_0000;
/// The height noise's second octave: cells this many times smaller (not a power of two, so
/// the two lattices never line up).
const DETAIL_FREQUENCY: f64 = 2.7;
/// Share of the second octave in the height noise.
const DETAIL_SHARE: f32 = 0.3;
/// The height noise is sharpened by a smoothstep between these values: below the first, the
/// shortest patches; above the second, the tallest; few places in between.
const PATCH_EDGES: [f32; 2] = [0.3, 0.7];

/// Properties of a blade drawn from its seed (`unit(seed, salt)`), one salt each.
mod salt {
    pub const JITTER_U: u32 = 1;
    pub const JITTER_V: u32 = 2;
    pub const YAW: u32 = 3;
    pub const HEIGHT: u32 = 4;
    pub const WIDTH: u32 = 5;
    pub const CURVE: u32 = 6;
    pub const TAG: u32 = 7;
    pub const KIND: u32 = 8;
    pub const TALL: u32 = 9;
    pub const LEAN: u32 = 10;
    pub const LEAN_DIRECTION: u32 = 11;
    pub const TWIST: u32 = 12;
    // A site's own values.
    pub const SHIFT_U: u32 = 1;
    pub const SHIFT_V: u32 = 2;
    pub const SYMMETRY: u32 = 3;
}

/// The section of the column (`x`, `z`) of a chunk, in `0..SECTIONS`.
pub fn section_of(x: u16, z: u16) -> usize {
    let side = |v: u16| usize::from(v / SECTION_SIZE).min(SECTIONS_PER_SIDE - 1);
    side(z) * SECTIONS_PER_SIDE + side(x)
}

/// Share of the blades shown at a distance from the camera: 1 up to `full_radius`, then
/// linearly down to `min` where the fade starts ([`GrassReach::fade_start`]), which it keeps
/// beyond. The shader's `blade_density` computes the same from `GrassShape` (checked by a
/// test on the shader text).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Density {
    pub full_radius: f32,
    /// Density lost per block past `full_radius`.
    pub slope: f32,
    pub min: f32,
}

impl Density {
    /// Every blade within `full_radius` blocks, `min` of them from `reach`'s fade start; every
    /// value clamped.
    pub fn new(full_radius: f32, min: f32, reach: GrassReach) -> Self {
        let radius = sane_radius(reach.radius);
        let full_radius = clamp_or_min(full_radius, 0.0, radius);
        let min = clamp_or_min(min, MIN_DENSITY, 1.0);
        let end = clamp_or_min(reach.fade_start, 0.0, radius).max(full_radius + MIN_DENSITY_BAND);
        Self {
            full_radius,
            slope: (1.0 - min) / (end - full_radius),
            min,
        }
    }

    /// The share of blades shown at `distance` blocks from the camera.
    pub fn at(&self, distance: f32) -> f32 {
        clamp_or_min(
            1.0 - (distance - self.full_radius) * self.slope,
            self.min,
            1.0,
        )
    }
}

/// A [`BladeKind`] with every value clamped to a sane range.
#[derive(Clone, Copy, Debug, PartialEq)]
struct KindParams {
    weight: f32,
    min_height: f32,
    max_height: f32,
    min_width: f32,
    max_width: f32,
    min_curve: f32,
    max_curve: f32,
    max_lean: f32,
    tint: [f32; 3],
}

impl KindParams {
    fn new(kind: &BladeKind) -> Self {
        let (min_height, max_height) = range(
            kind.min_height,
            kind.max_height,
            MIN_BLADE_SIZE,
            MAX_BLADE_HEIGHT,
        );
        let (min_width, max_width) = range(
            kind.min_width,
            kind.max_width,
            MIN_BLADE_SIZE,
            MAX_BLADE_WIDTH,
        );
        let (min_curve, max_curve) = range(kind.min_curve, kind.max_curve, 0.0, MAX_CURVE);
        Self {
            weight: clamp_or_min(kind.weight, 0.0, MAX_KIND_WEIGHT),
            min_height,
            max_height,
            min_width,
            max_width,
            min_curve,
            max_curve,
            max_lean: clamp_or_min(kind.max_lean, 0.0, MAX_LEAN),
            tint: kind
                .tint
                .map(|factor| clamp_or_min(factor, 0.0, MAX_KIND_TINT)),
        }
    }
}

/// Blade shape, variety and density steps, from [`GrassSettings`] with every value clamped
/// to a sane range. A change rebuilds every mesh (`super::field`); the reach
/// ([`GrassReach`]) is not part of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BladeParams {
    blades: u8,
    segments: u8,
    far_segments: u8,
    /// The kinds in use are `kinds[..kind_count]`, at least one, at least one with a weight.
    kinds: [KindParams; MAX_BLADE_KINDS],
    kind_count: usize,
    kind_inv_scale: f32,
    kind_patchiness: f32,
    height_inv_scale: f32,
    height_patch_min: f32,
    height_patch_max: f32,
    tall_share: f32,
    tall_factor: f32,
    root_jitter: f32,
    max_twist: f32,
    edge_slack: f32,
    /// Tallest and widest blade any kind can grow.
    max_height: f32,
    max_width: f32,
    full_density_radius: f32,
    min_density: f32,
    max_widen: f32,
    levels: u8,
    margin: f32,
    hysteresis: f32,
    max_chunk_vertices: usize,
}

/// `(a, b)` clamped to `min..=max`, in order.
fn range(a: f32, b: f32, min: f32, max: f32) -> (f32, f32) {
    let (a, b) = (clamp_or_min(a, min, max), clamp_or_min(b, min, max));
    (a.min(b), a.max(b))
}

/// Noise cells per block for a cell of `cell` blocks.
fn inverse_cell(cell: f32) -> f32 {
    1.0 / clamp_or_min(cell, MIN_NOISE_CELL, MAX_NOISE_CELL)
}

fn lerp(min: f32, max: f32, t: f32) -> f32 {
    min + (max - min) * t
}

/// Smooth value noise in `[0, 1)` at (`x`, `z`), in noise cells: the lattice values blended
/// with a smoothstep curve. A lattice cell is hashed like a block (at y = 0) with `lattice` as
/// its index ([`grass_seed`]), so each `lattice` is an independent noise. `f64` input: world
/// positions far from the origin keep their fraction.
fn value_noise(x: f64, z: f64, lattice: u32) -> f32 {
    let (cell_x, cell_z) = (x.floor(), z.floor());
    let smooth = |f: f64| {
        let f = f as f32;
        f * f * (3.0 - 2.0 * f)
    };
    let (sx, sz) = (smooth(x - cell_x), smooth(z - cell_z));
    // `as` saturates: a far point gives far cells, never a panic.
    let (cx, cz) = (cell_x as i32, cell_z as i32);
    let at = |dx: i32, dz: i32| {
        let cell = BlockPos::new(cx.wrapping_add(dx), 0, cz.wrapping_add(dz));
        unit(grass_seed(cell, lattice), 0)
    };
    lerp(
        lerp(at(0, 0), at(1, 0), sx),
        lerp(at(0, 1), at(1, 1), sx),
        sz,
    )
}

impl BladeParams {
    pub fn new(settings: &GrassSettings) -> Self {
        let segments = settings.blade_segments.clamp(1, MAX_SEGMENTS);
        let mut kinds = [KindParams::new(&BladeKind::default()); MAX_BLADE_KINDS];
        let mut kind_count = 0;
        for (slot, kind) in kinds.iter_mut().zip(&settings.blade_kinds) {
            *slot = KindParams::new(kind);
            kind_count += 1;
        }
        // No kind (the default one), or no weight: every kind in use evenly.
        kind_count = kind_count.max(1);
        let in_use = &mut kinds[..kind_count];
        if in_use.iter().all(|kind| kind.weight <= 0.0) {
            for kind in in_use.iter_mut() {
                kind.weight = 1.0;
            }
        }
        let (height_patch_min, height_patch_max) = range(
            settings.height_patch_min,
            settings.height_patch_max,
            MIN_PATCH_FACTOR,
            MAX_PATCH_FACTOR,
        );
        let tall_factor = clamp_or_min(settings.tall_blade_factor, 1.0, MAX_TALL_FACTOR);
        let in_use = &kinds[..kind_count];
        let tallest = in_use
            .iter()
            .map(|kind| kind.max_height)
            .fold(MIN_BLADE_SIZE, f32::max);
        let widest = in_use
            .iter()
            .map(|kind| kind.max_width)
            .fold(MIN_BLADE_SIZE, f32::max);
        Self {
            blades: settings.blades_per_block.clamp(1, MAX_BLADES_PER_BLOCK),
            segments,
            far_segments: settings.far_blade_segments.clamp(1, segments),
            kinds,
            kind_count,
            kind_inv_scale: inverse_cell(settings.kind_patch_scale),
            kind_patchiness: clamp_or_min(settings.kind_patchiness, 0.0, 1.0),
            height_inv_scale: inverse_cell(settings.height_patch_scale),
            height_patch_min,
            height_patch_max,
            tall_share: clamp_or_min(settings.tall_blade_share, 0.0, 1.0),
            tall_factor,
            root_jitter: clamp_or_min(settings.blade_root_jitter, 0.0, 1.0),
            max_twist: clamp_or_min(settings.blade_max_twist, 0.0, MAX_TWIST),
            edge_slack: clamp_or_min(settings.blade_edge_slack, 0.0, MAX_EDGE_SLACK),
            max_height: (tallest * height_patch_max * tall_factor).min(MAX_BLADE_HEIGHT),
            max_width: widest,
            full_density_radius: clamp_or_min(settings.full_density_radius, 0.0, MAX_RADIUS),
            min_density: clamp_or_min(settings.min_density, MIN_DENSITY, 1.0),
            max_widen: clamp_or_min(settings.max_widen, 1.0, MAX_WIDEN),
            levels: settings.lod_levels.clamp(1, MAX_LOD_LEVELS),
            margin: clamp_or_min(settings.lod_margin, 0.0, MAX_RADIUS),
            hysteresis: clamp_or_min(settings.lod_hysteresis, 0.0, MAX_RADIUS),
            max_chunk_vertices: settings.max_chunk_vertices.max(MIN_CHUNK_VERTICES),
        }
    }

    /// Most vertices of one section's mesh: `max_chunk_vertices` shared evenly by the
    /// sections, so a section never depends on another. A section may hold more only for the
    /// one blade per block a cut always keeps (`build_blades`).
    pub fn section_budget(&self) -> usize {
        (self.max_chunk_vertices / SECTIONS).max(MIN_CHUNK_VERTICES)
    }

    /// Blades per block at full density.
    pub fn blades(&self) -> u8 {
        self.blades
    }

    /// The density of the blades with `reach`.
    pub fn density(&self, reach: GrassReach) -> Density {
        Density::new(self.full_density_radius, self.min_density, reach)
    }

    pub fn max_widen(&self) -> f32 {
        self.max_widen
    }

    /// How far a blade can reach out of the box of its still vertices once bent by the
    /// wind, the view lean and the characters ([`MAX_BEND`] per block of its height) and
    /// widened by the thinning (half its width times `max_widen - 1`).
    pub fn bend_margin(&self) -> f32 {
        MAX_BEND * self.max_height + self.max_width / 2.0 * (self.max_widen - 1.0)
    }

    /// Segments of the blades of a section holding `count` blades per block: the full count
    /// gets the smooth blades, thinned sections the cheaper ones.
    pub fn segments_for(&self, count: u8) -> u8 {
        if count >= self.blades {
            self.segments
        } else {
            self.far_segments
        }
    }

    /// Vertices of one blade of a section holding `count` blades per block.
    pub fn vertices_per_blade(&self, count: u8) -> usize {
        2 * usize::from(self.segments_for(count)) + 1
    }

    /// Blades per block the shader shows at `distance` with `density` (the last one maybe
    /// only partly grown), at least one.
    fn needed(&self, density: &Density, distance: f32) -> u8 {
        let shown = (f32::from(self.blades) * density.at(distance)).ceil();
        // `as` saturates (and maps NaN to 0): then clamped.
        (shown as u8).clamp(1, self.blades)
    }

    /// The fewest blades of a density step that holds `needed`: `ceil(blades × k / levels)`
    /// for the smallest `k`.
    fn level(&self, needed: u8) -> u8 {
        let (blades, levels) = (u16::from(self.blades), u16::from(self.levels));
        (1..=levels)
            .map(|k| (blades * k).div_ceil(levels))
            .find(|&count| count >= u16::from(needed))
            .and_then(|count| u8::try_from(count).ok())
            .unwrap_or(self.blades)
    }

    /// The thinnest density step: what the far sections hold.
    pub fn thinnest(&self) -> u8 {
        let shown = (f32::from(self.blades) * self.min_density).ceil() as u8;
        self.level(shown.clamp(1, self.blades))
    }

    /// The density step for a section whose nearest point is `distance` blocks away: none
    /// past the `radius` (every blade there has faded out), else the fewest blades that
    /// hold what the shader shows with `density`.
    fn step(&self, density: &Density, radius: f32, distance: f32) -> u8 {
        if distance > radius {
            0
        } else {
            self.level(self.needed(density, distance))
        }
    }

    /// Blades per block for a section `distance` blocks from the camera that holds `current`
    /// (if built), with `reach`: the step covering what the shader shows `lod_margin` blocks
    /// closer, kept while it is not finer than what it shows `lod_hysteresis` blocks closer
    /// still. 0 for a section past the radius.
    #[cfg(test)]
    pub fn section_level(&self, reach: GrassReach, distance: f32, current: Option<u8>) -> u8 {
        self.section_level_with(
            &self.density(reach),
            sane_radius(reach.radius),
            distance,
            current,
        )
    }

    fn section_level_with(
        &self,
        density: &Density,
        radius: f32,
        distance: f32,
        current: Option<u8>,
    ) -> u8 {
        let finer = self.step(density, radius, distance - self.margin);
        let densest_kept = self.step(density, radius, distance - self.margin - self.hysteresis);
        match current {
            Some(count) if (finer..=densest_kept).contains(&count) => count,
            _ => finer,
        }
    }

    /// Blades per block of every section of chunk `pos`, seen from `camera` with `reach`,
    /// `current` being what its mesh holds (if built).
    pub fn lod(
        &self,
        reach: GrassReach,
        camera: Vec3,
        pos: ChunkPos,
        current: Option<&Lod>,
    ) -> Lod {
        let density = self.density(reach);
        let radius = sane_radius(reach.radius);
        let origin = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
        let side = f32::from(SECTION_SIZE);
        std::array::from_fn(|section| {
            let (sx, sz) = (section % SECTIONS_PER_SIDE, section / SECTIONS_PER_SIDE);
            let min = origin + Vec3::new(sx as f32 * side, 0.0, sz as f32 * side);
            let max = min + Vec3::new(side, CHUNK_SIZE as f32, side);
            let distance = camera.distance(camera.clamp(min, max));
            let current = current.and_then(|lod| lod.get(section).copied());
            self.section_level_with(&density, radius, distance, current)
        })
    }

    /// `lod` held back while the grass is over its total vertex budget: no section gets
    /// denser than it is (`current`), a chunk not built yet gets the thinnest step.
    pub fn capped(&self, lod: Lod, current: Option<&Lod>) -> Lod {
        let thinnest = self.thinnest();
        std::array::from_fn(|section| {
            let held = current.map_or(thinnest, |current| current[section]);
            lod[section].min(held)
        })
    }

    /// The kinds in use.
    fn kinds(&self) -> &[KindParams] {
        self.kinds.get(..self.kind_count).unwrap_or(&self.kinds)
    }

    /// The index of the kind of a blade rooted at world (`x`, `z`), `pick` its value in
    /// `[0, 1)`: by weight, each weight times `1 ± kind_patchiness` from its kind's noise. A
    /// kind without weight is never picked.
    fn kind_index(&self, world: [f64; 2], pick: f32) -> usize {
        let scale = f64::from(self.kind_inv_scale);
        let mut weights = [0.0_f32; MAX_BLADE_KINDS];
        let mut total = 0.0;
        for ((index, kind), weight) in self.kinds().iter().enumerate().zip(&mut weights) {
            let lattice = KIND_NOISE + index as u32;
            let noise = value_noise(world[0] * scale, world[1] * scale, lattice);
            *weight = kind.weight * (1.0 + self.kind_patchiness * (2.0 * noise - 1.0));
            total += *weight;
        }
        let mut left = pick * total;
        for (index, &weight) in weights.iter().enumerate().take(self.kind_count) {
            if left < weight {
                return index;
            }
            left -= weight;
        }
        // Rounding (or every weight swayed to zero here): the last kind with a weight.
        self.kinds()
            .iter()
            .rposition(|kind| kind.weight > 0.0)
            .unwrap_or(0)
    }

    /// The height factor of the place at world (`x`, `z`): from `height_patch_min` in the
    /// short patches to `height_patch_max` in the tall ones (a two-octave value noise
    /// sharpened toward its extremes).
    fn height_patch(&self, world: [f64; 2]) -> f32 {
        let scale = f64::from(self.height_inv_scale);
        let (x, z) = (world[0] * scale, world[1] * scale);
        let broad = value_noise(x, z, HEIGHT_NOISE);
        let detail = value_noise(
            x * DETAIL_FREQUENCY,
            z * DETAIL_FREQUENCY,
            HEIGHT_DETAIL_NOISE,
        );
        let noise = lerp(broad, detail, DETAIL_SHARE);
        let [low, high] = PATCH_EDGES;
        let t = ((noise - low) / (high - low)).clamp(0.0, 1.0);
        lerp(
            self.height_patch_min,
            self.height_patch_max,
            t * t * (3.0 - 2.0 * t),
        )
    }
}

/// The blades of one chunk, positions relative to the chunk's minimum corner. A blade of `n`
/// segments is `2n + 1` vertices (a left and a right one per level, one at the tip) and
/// `3 (2n - 1)` indices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blades {
    /// `POSITION`: the blade's root, the same for all its vertices.
    pub roots: Vec<[f32; 3]>,
    /// [`ATTRIBUTE_BLADE`]: offset from the root (xyz) and the blade's yaw at that height (w).
    pub shapes: Vec<[f32; 4]>,
    /// `UV_0`: (how far up the blade: 0 at the root, 1 at the tip; signed half width of the
    /// blade at that height, in blocks: negative on the left vertex, positive on the right,
    /// 0 at the tip; the shader widens the blade along it).
    pub spans: Vec<[f32; 2]>,
    /// `UV_1`: (rank of the blade in its block; a value in `[0, 1)` of the blade, for its
    /// colour jitter and its flutter phase).
    pub tags: Vec<[f32; 2]>,
    /// `COLOR`: rgb = linear tint of the block under the blade times its kind's tint (at most
    /// 1); a = its [`BendRoom`], packed.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Whether the vertex budget of a section cut its blades.
    pub clamped: bool,
}

impl Blades {
    pub fn vertex_count(&self) -> usize {
        self.roots.len()
    }

    /// A vertex's still position: its root plus its offset.
    pub fn position(&self, vertex: usize) -> Option<Vec3> {
        let root = Vec3::from(*self.roots.get(vertex)?);
        let [x, y, z, _] = *self.shapes.get(vertex)?;
        Some(root + Vec3::new(x, y, z))
    }

    /// The box that holds every blade however the shader moves it, relative to the chunk:
    /// the box of the still vertices widened by `margin` horizontally
    /// ([`BladeParams::bend_margin`]); the shader never raises a point nor moves a root.
    /// `None` without blades.
    pub fn aabb(&self, margin: f32) -> Option<Aabb> {
        let mut points = (0..self.vertex_count()).filter_map(|vertex| self.position(vertex));
        let first = points.next()?;
        let (min, max) = points.fold((first, first), |(min, max), p| (min.min(p), max.max(p)));
        let widen = Vec3::new(margin, 0.0, margin);
        Some(Aabb::from_min_max(min - widen, max + widen))
    }

    /// The blade vertex layout of `grass.wesl` (`GRASS_BLADES`), 32 bytes per vertex, `None`
    /// without blades: `POSITION` `Float32x3` root, [`ATTRIBUTE_BLADE`] `Float16x4`, `UV_0`
    /// and `UV_1` `Float16x2`, `COLOR` `Unorm8x4` (a linear tint in 8 bits: a flat colour per
    /// blade, no gradient to band; the alpha byte holds the packed [`BendRoom`] exactly),
    /// `u32` indices. No normal: the shader derives the blade's facing from its yaw.
    /// `RENDER_WORLD` only, like the terrain chunks.
    pub fn into_mesh(self) -> Option<Mesh> {
        if self.indices.is_empty() {
            return None;
        }
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.roots)
        .with_inserted_attribute(ATTRIBUTE_BLADE, self.shapes)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.spans)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.tags)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32(self.indices));
        // Bevy's own quantization (`half` is not a dependency of this crate): the formats
        // change in place, and the pipelines read the mesh's formats.
        for (attribute, quantization) in [
            (ATTRIBUTE_BLADE, AttributeQuantization::Float16),
            (Mesh::ATTRIBUTE_UV_0, AttributeQuantization::Float16),
            (Mesh::ATTRIBUTE_UV_1, AttributeQuantization::Float16),
            (Mesh::ATTRIBUTE_COLOR, AttributeQuantization::Unorm8),
        ] {
            mesh.quantize_float32_attribute(attribute, quantization)
                .ok()?;
        }
        Some(mesh)
    }
}

/// The 8 chunks around a chunk at the same level, as `(dx, dz)` chunk offsets: the index of
/// each in [`Sides::chunks`].
pub const SIDE_OFFSETS: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// The chunks beside a chunk at the same level, each with what lies above its top layer,
/// for the openings of the sites on the chunk's border (see the module docs). `None`: not
/// loaded (or outside the world), whose columns count as open.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sides<'a> {
    /// By [`SIDE_OFFSETS`] index.
    pub chunks: [Option<(&'a ChunkStorage, Above<'a>)>; 8],
}

impl<'a> Sides<'a> {
    /// No chunk beside: every border side open.
    #[cfg(test)]
    pub const OPEN: Self = Self { chunks: [None; 8] };

    /// The chunk at chunk offset (`dx`, `dz`) and what lies above it, if loaded.
    fn get(&self, dx: i32, dz: i32) -> Option<(&'a ChunkStorage, Above<'a>)> {
        let index = SIDE_OFFSETS.iter().position(|&offset| offset == (dx, dz))?;
        self.chunks.get(index).copied().flatten()
    }
}

/// Which sides of a site's top face a blade may lean past (see the module docs): a side is
/// open when the three columns across it are sites at the same level, or lie in a chunk
/// beside that is not loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Openings {
    /// Toward -x, +x, -z, +z.
    pub low_x: bool,
    pub high_x: bool,
    pub low_z: bool,
    pub high_z: bool,
}

impl Openings {
    /// The openings of the site on top of the block at `local` in `chunk`, `above` being what
    /// lies over the chunk's top layer and `sides` the chunks beside it.
    pub fn of(
        chunk: &ChunkStorage,
        above: Above<'_>,
        sides: &Sides<'_>,
        looks: &CoverLooks,
        local: LocalPos,
    ) -> Self {
        let grows = |dx: i32, dz: i32| {
            // Relative to the chunk's corner: `split` gives the chunk offset (-1, 0 or 1) and
            // the position in that chunk.
            let (offset, neighbour) = BlockPos::new(
                i32::from(local.x()) + dx,
                i32::from(local.y()),
                i32::from(local.z()) + dz,
            )
            .split();
            match (offset.x, offset.z) {
                (0, 0) => site_tint(chunk, above, looks, neighbour).is_some(),
                (dx, dz) => match sides.get(dx, dz) {
                    Some((beside, over)) => site_tint(beside, over, looks, neighbour).is_some(),
                    // Not loaded: open until it loads.
                    None => true,
                },
            }
        };
        let across_x = |dx: i32| (-1..=1).all(|dz| grows(dx, dz));
        let across_z = |dz: i32| (-1..=1).all(|dx| grows(dx, dz));
        Self {
            low_x: across_x(-1),
            high_x: across_x(1),
            low_z: across_z(-1),
            high_z: across_z(1),
        }
    }

    /// Whether the low and the high side of `axis` (0: x, 1: z) are open.
    fn axis(self, axis: usize) -> (bool, bool) {
        if axis == 0 {
            (self.low_x, self.high_x)
        } else {
            (self.low_z, self.high_z)
        }
    }

    /// The region a blade may reach on `axis`, relative to its block's corner: the face,
    /// plus one block past each open side.
    fn bounds(self, axis: usize) -> (f32, f32) {
        let (low, high) = self.axis(axis);
        (if low { -1.0 } else { 0.0 }, if high { 2.0 } else { 1.0 })
    }
}

/// How far the shader may bend a blade toward -x, +x, -z and +z, each in thirds of
/// [`MAX_BEND`] (0 to 3), so its bent vertices stay within the edge slack of every
/// closed side (3 toward an open side). Packed in the alpha byte of the blade's colour, two
/// bits each from -x up (`bend_room` in `grass.wesl` unpacks it); all 3 (alpha 1) for cards
/// and open blades. Quantized down, so the shader never bends more than computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BendRoom(pub [u8; 4]);

impl BendRoom {
    /// The largest room of a direction.
    pub const FULL: u8 = 3;

    /// The alpha value carrying it: `bits / 255`, exact in a `Unorm8`.
    pub fn packed(self) -> f32 {
        let bits = self
            .0
            .iter()
            .enumerate()
            .fold(0_u8, |bits, (index, &room)| {
                bits | (room.min(Self::FULL) << (2 * index))
            });
        f32::from(bits) / 255.0
    }

    /// The room unpacked from an alpha value, as the shader does.
    #[cfg(test)]
    pub fn unpack(alpha: f32) -> Self {
        let bits = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        Self(std::array::from_fn(|index| {
            (bits >> (2 * index)) & Self::FULL
        }))
    }

    /// The largest bend, per block of height, toward each direction.
    #[cfg(test)]
    pub fn bends(self) -> [f32; 4] {
        self.0
            .map(|room| f32::from(room) / f32::from(Self::FULL) * MAX_BEND)
    }
}

/// One blade before it becomes vertices: everything but its root.
#[derive(Clone, Copy, Debug)]
struct Blade {
    height: f32,
    /// Half its width at the root; it tapers to 0 at the tip.
    half_width: f32,
    /// The yaw at the root, and the twist added from root to tip.
    yaw: f32,
    twist: f32,
    /// The side the root faces (across × up at the root): `(-sin yaw, cos yaw)`, computed
    /// once (the curve reads it at every height).
    facing: Vec2,
    /// Straight lean, per block of height (x, z).
    lean: Vec2,
    /// Reach of the tip toward the side it faces per block of height (quadratic).
    curve: f32,
    /// Share of the lean and the curve kept so the blade fits its region (0 to 1).
    reach: f32,
}

impl Blade {
    /// The yaw at a share `t` of the way up.
    fn yaw_at(&self, t: f32) -> f32 {
        self.yaw + self.twist * t
    }

    /// The direction across the blade at each check level `t = i / CHECK_LEVELS` (the levels
    /// of every vertex, whatever its segment count): computed once per blade (a sine and a
    /// cosine each), read by [`Blade::fit`] and by the vertices, so the fit checks exactly
    /// the directions drawn.
    fn directions(&self) -> [Vec2; LEVELS] {
        // The yaw grows linearly with `t` (the twist): each level is the one below turned
        // by the same angle, so two sines and two cosines for the 13 levels. Rounding drifts
        // by about 1e-7 over the 12 turns, far below anything visible.
        let (sin, cos) = self.yaw.sin_cos();
        let (step_sin, step_cos) = (self.twist / f32::from(CHECK_LEVELS)).sin_cos();
        let mut direction = Vec2::new(cos, sin);
        std::array::from_fn(|_| {
            let here = direction;
            direction = Vec2::new(
                direction.x * step_cos - direction.y * step_sin,
                direction.x * step_sin + direction.y * step_cos,
            );
            here
        })
    }

    /// The direction across the blade at `t` (x, z): from its left vertex to its right one.
    fn across(&self, t: f32) -> Vec2 {
        let yaw = self.yaw_at(t);
        Vec2::new(yaw.cos(), yaw.sin())
    }

    /// The half width at `t`: full low down, narrowing to the tip.
    fn half_width_at(&self, t: f32) -> f32 {
        self.half_width * (1.0 - t * t)
    }

    /// The spine's horizontal drift at `t` (x, z) before `reach`: the lean, straight, and the
    /// curve toward the side the root faces (across × up), upright at the root.
    fn drift(&self, t: f32) -> Vec2 {
        (self.lean * t + self.facing * (self.curve * t * t)) * self.height
    }

    /// The spine at `t`, from the root.
    fn spine(&self, t: f32) -> Vec3 {
        let drift = self.drift(t) * self.reach;
        Vec3::new(drift.x, self.height * t, drift.y)
    }

    /// Scales the lean and the curve down until every vertex, its half width widened by
    /// `widen`, stays within `openings`' region, the root at `root` (x, z, from the block's
    /// corner), and returns how far the shader may bend it toward each closed side: its bent
    /// vertices stay within `slack` of the side. A vertex at `t` moves by at most `bend × h t²`
    /// across (`grass.wesl`: its share `t` of the bend times its height `h t`).
    fn fit(
        &mut self,
        root: [f32; 2],
        openings: Openings,
        widen: f32,
        slack: f32,
        directions: &[Vec2; LEVELS],
    ) -> BendRoom {
        // Each level's drift, computed once for both passes.
        let levels: [f32; LEVELS] =
            std::array::from_fn(|level| level as f32 / f32::from(CHECK_LEVELS));
        let drifts = levels.map(|t| self.drift(t));
        let acrosses = directions.map(|direction| direction.to_array());
        let mut reach = 1.0_f32;
        for ((&t, drift), across) in levels.iter().zip(&drifts).zip(&acrosses) {
            let drift = drift.to_array();
            for axis in 0..2 {
                let (low, high) = openings.bounds(axis);
                let side = across[axis].abs() * self.half_width_at(t) * widen;
                let toward = drift[axis];
                if toward < 0.0 {
                    reach = reach.min((root[axis] - side - low) / -toward);
                } else if toward > 0.0 {
                    reach = reach.min((high - root[axis] - side) / toward);
                }
            }
        }
        // Not `clamp`, which keeps a NaN (none expected: every divisor is non-zero).
        self.reach = if reach > 0.0 { reach.min(1.0) } else { 0.0 };

        let mut bend = [MAX_BEND; 4];
        for ((&t, &drift), across) in levels.iter().zip(&drifts).zip(&acrosses).skip(1) {
            let travel = self.height * t * t;
            let drift = (drift * self.reach).to_array();
            for axis in 0..2 {
                let (low_open, high_open) = openings.axis(axis);
                let point = root[axis] + drift[axis];
                let side = across[axis].abs() * self.half_width_at(t) * widen;
                if !low_open {
                    let room = (point - side).max(0.0);
                    bend[2 * axis] = bend[2 * axis].min((room + slack) / travel);
                }
                if !high_open {
                    let room = (1.0 - point - side).max(0.0);
                    bend[2 * axis + 1] = bend[2 * axis + 1].min((room + slack) / travel);
                }
            }
        }
        // Down to a third of `MAX_BEND`: never more than computed. `as` saturates.
        BendRoom(bend.map(|bend| {
            ((bend / MAX_BEND * f32::from(BendRoom::FULL)).floor() as u8).min(BendRoom::FULL)
        }))
    }
}

/// The blades of the `sections` of chunk `pos` (`chunk`), `above` being what lies over its
/// top layer, `sides` the chunks beside it (for the openings on its border), `lod` the blades
/// per block of each section. The sites come in [`LocalPos`] order, so the blades of every
/// section are those of the whole chunk's mesh, in the same order. Past
/// [`BladeParams::section_budget`] vertices, a section gets proportionally fewer blades (at
/// least one per block where `lod` asks for any), whatever the other sections hold: each is
/// a mesh of its own, rebuilt alone. A section at 0 grows nothing.
#[expect(
    clippy::too_many_arguments,
    reason = "a pure function of the chunks it reads and the settings: grouping them would only move the list"
)]
pub fn build_blades(
    pos: ChunkPos,
    chunk: &ChunkStorage,
    above: Above<'_>,
    sides: &Sides<'_>,
    looks: &CoverLooks,
    params: &BladeParams,
    lod: &Lod,
    sections: SectionMask,
) -> Blades {
    let mut sites = Vec::new();
    for_each_site(pos, chunk, above, looks, sections, |block, local, tint| {
        sites.push((block, local, tint));
    });
    let mut per_section = [0_usize; SECTIONS];
    for (_, local, _) in &sites {
        per_section[section_of(local.x(), local.z())] += 1;
    }
    let budget = params.section_budget();
    let mut clamped = false;
    let counts: Lod = std::array::from_fn(|section| {
        let count = lod[section].min(params.blades);
        let total = per_section[section] * usize::from(count) * params.vertices_per_blade(count);
        if total <= budget {
            return count;
        }
        clamped = true;
        // Fewer blades and maybe fewer segments: never more vertices than the scale allows.
        let scale = budget as f32 / total as f32;
        ((f32::from(count) * scale) as u8).clamp(count.min(1), count)
    });
    let mut blades = Blades {
        clamped,
        ..Blades::default()
    };
    let capacity: usize = counts
        .iter()
        .zip(per_section)
        .map(|(&count, sites)| sites * usize::from(count) * params.vertices_per_blade(count))
        .sum();
    blades.roots.reserve_exact(capacity);
    blades.shapes.reserve_exact(capacity);
    blades.spans.reserve_exact(capacity);
    blades.tags.reserve_exact(capacity);
    blades.colors.reserve_exact(capacity);
    for (block, local, tint) in sites {
        let count = counts[section_of(local.x(), local.z())];
        if count == 0 {
            continue;
        }
        let openings = Openings::of(chunk, above, sides, looks, local);
        push_site(&mut blades, block, local, tint, openings, count, params);
    }
    blades
}

/// `face` (a point of the unit square) under symmetry `symmetry` of the square (its 3 low
/// bits: swap the axes, mirror u, mirror v).
fn symmetric(face: [f32; 2], symmetry: u8) -> [f32; 2] {
    let [mut u, mut v] = face;
    if symmetry & 1 != 0 {
        std::mem::swap(&mut u, &mut v);
    }
    if symmetry & 2 != 0 {
        u = 1.0 - u;
    }
    if symmetry & 4 != 0 {
        v = 1.0 - v;
    }
    [u, v]
}

/// The first `count` blades of the site on top of block `block` (`local` in its chunk), with
/// its `openings`.
fn push_site(
    blades: &mut Blades,
    block: BlockPos,
    local: LocalPos,
    tint: [f32; 3],
    openings: Openings,
    count: u8,
    params: &BladeParams,
) {
    let corner = Vec3::new(
        f32::from(local.x()),
        f32::from(local.y()) + 1.0,
        f32::from(local.z()),
    );
    let site = grass_seed(block, SITE_INDEX);
    let shift = [unit(site, salt::SHIFT_U), unit(site, salt::SHIFT_V)];
    // `as` truncates a value in `[0, 8)`.
    let symmetry = (unit(site, salt::SYMMETRY) * 8.0) as u8;
    // A share of the spacing of the full count's roots.
    let jitter = params.root_jitter * 0.5 / f32::from(params.blades).sqrt();
    let segments = params.segments_for(count);
    for rank in 0..count {
        let seed = grass_seed(block, u32::from(rank));
        let random = |salt: u32| unit(seed, salt);
        // R2 point `rank + 1`, shifted per block (toroidally), under the block's symmetry,
        // jittered (toroidally too).
        let n = f32::from(rank) + 1.0;
        let sequence = [0, 1].map(|axis| (shift[axis] + n * R2_STEP[axis]).fract());
        let jitters = [random(salt::JITTER_U), random(salt::JITTER_V)];
        let face = symmetric(sequence, symmetry);
        let face =
            [0, 1].map(|axis| (face[axis] + (jitters[axis] * 2.0 - 1.0) * jitter).rem_euclid(1.0));
        let world = [
            f64::from(block.x) + f64::from(face[0]),
            f64::from(block.z) + f64::from(face[1]),
        ];
        let kind = params
            .kinds()
            .get(params.kind_index(world, random(salt::KIND)))
            .copied()
            .unwrap_or_else(|| KindParams::new(&BladeKind::default()));
        let tall = if random(salt::TALL) < params.tall_share {
            params.tall_factor
        } else {
            1.0
        };
        let height = (lerp(kind.min_height, kind.max_height, random(salt::HEIGHT))
            * params.height_patch(world)
            * tall)
            .clamp(MIN_BLADE_SIZE, MAX_BLADE_HEIGHT);
        let lean_direction = random(salt::LEAN_DIRECTION) * TAU;
        let yaw = random(salt::YAW) * TAU;
        let mut blade = Blade {
            height,
            half_width: lerp(kind.min_width, kind.max_width, random(salt::WIDTH)) / 2.0,
            yaw,
            twist: (random(salt::TWIST) * 2.0 - 1.0) * params.max_twist,
            facing: Vec2::new(-yaw.sin(), yaw.cos()),
            lean: Vec2::new(lean_direction.cos(), lean_direction.sin())
                * (kind.max_lean * random(salt::LEAN)),
            curve: lerp(kind.min_curve, kind.max_curve, random(salt::CURVE)),
            reach: 1.0,
        };
        // The root on the face, half a widened width from each closed side (at most the
        // middle of the face).
        let inset = (blade.half_width * params.max_widen).min(0.5);
        let root = [0, 1].map(|axis| {
            let (low_open, high_open) = openings.axis(axis);
            let low = if low_open { 0.0 } else { inset };
            let high = if high_open { 1.0 } else { 1.0 - inset };
            low + face[axis] * (high - low)
        });
        let directions = blade.directions();
        let room = blade.fit(
            root,
            openings,
            params.max_widen,
            params.edge_slack,
            &directions,
        );
        let root = corner + Vec3::new(root[0], 0.0, root[1]);
        let color = [
            (tint[0] * kind.tint[0]).min(1.0),
            (tint[1] * kind.tint[1]).min(1.0),
            (tint[2] * kind.tint[2]).min(1.0),
            room.packed(),
        ];
        let tag = [f32::from(rank), random(salt::TAG)];
        // At most `MAX_BLADES_PER_BLOCK × 9` vertices per site, every cell of a chunk a site:
        // far below `u32::MAX`; checked anyway, a blade that could not be indexed is dropped.
        let Ok(first) = u32::try_from(blades.roots.len()) else {
            return;
        };
        // A vertex at `t` up, on `side` (-1 left, 1 right, 0 the tip). Its triangles wind
        // counter-clockwise seen from the side it faces (across × up at its yaw), which
        // `grass.wesl` derives from the yaw.
        // A level's direction across (from the table: `segments` divides `CHECK_LEVELS`),
        // spine and yaw, shared by its two vertices.
        let level_at = |level: u8| {
            let t = f32::from(level) / f32::from(segments);
            let check = usize::from(level) * usize::from(CHECK_LEVELS) / usize::from(segments);
            let direction = directions
                .get(check)
                .copied()
                .unwrap_or_else(|| blade.across(t));
            (direction, blade.spine(t), blade.yaw_at(t))
        };
        let mut push = |t: f32, side: f32, (direction, spine, yaw): (Vec2, Vec3, f32)| {
            let half = blade.half_width_at(t) * side;
            let across = direction * half;
            let offset = spine + Vec3::new(across.x, 0.0, across.y);
            blades.roots.push(root.to_array());
            blades.shapes.push([offset.x, offset.y, offset.z, yaw]);
            blades.spans.push([t, half]);
            blades.tags.push(tag);
            blades.colors.push(color);
        };
        for level in 0..segments {
            let t = f32::from(level) / f32::from(segments);
            let at = level_at(level);
            push(t, -1.0, at);
            push(t, 1.0, at);
        }
        push(1.0, 0.0, level_at(segments));
        for level in 0..u32::from(segments) - 1 {
            let (left, right) = (first + 2 * level, first + 2 * level + 1);
            let (up_left, up_right) = (left + 2, right + 2);
            blades
                .indices
                .extend([left, right, up_right, left, up_right, up_left]);
        }
        let last = first + 2 * (u32::from(segments) - 1);
        blades
            .indices
            .extend([last, last + 1, first + 2 * u32::from(segments)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRASS: game_voxel::BlockId = game_voxel::BlockId(1);
    const STONE: game_voxel::BlockId = game_voxel::BlockId(2);
    const TINT: [f32; 3] = [0.3, 0.5, 0.1];
    /// Float slack of the geometric checks, in blocks.
    const EPSILON: f32 = 1e-4;

    fn looks() -> CoverLooks {
        let sprite = super::super::cards::Sprite {
            layer: 9,
            uv_min: [0.0, 0.625],
            uv_max: [1.0, 1.0],
        };
        CoverLooks::new(vec![None, Some(TINT), None], sprite)
    }

    fn params() -> BladeParams {
        BladeParams::new(&GrassSettings::default())
    }

    fn reach() -> GrassReach {
        GrassReach::default()
    }

    fn at(x: u16, y: u16, z: u16) -> LocalPos {
        LocalPos::new(x, y, z).unwrap()
    }

    /// Grass blocks covering the whole layer `y`, air elsewhere.
    fn meadow(y: u16) -> ChunkStorage {
        let mut chunk = ChunkStorage::default();
        for x in 0..32 {
            for z in 0..32 {
                chunk.set(at(x, y, z), GRASS);
            }
        }
        chunk
    }

    fn full(params: &BladeParams) -> Lod {
        [params.blades(); SECTIONS]
    }

    fn build(pos: ChunkPos, chunk: &ChunkStorage, lod: &Lod) -> Blades {
        build_blades(
            pos,
            chunk,
            Above::OutsideWorld,
            &Sides::OPEN,
            &looks(),
            &params(),
            lod,
            SectionMask::ALL,
        )
    }

    /// The sites of `chunk` in build order, each with the vertex range of its blades in a
    /// build at full density.
    fn sites(chunk: &ChunkStorage) -> Vec<(LocalPos, std::ops::Range<usize>)> {
        let params = params();
        let per_site = usize::from(params.blades()) * params.vertices_per_blade(params.blades());
        let mut sites = Vec::new();
        for_each_site(
            ChunkPos::new(0, 0, 0),
            chunk,
            Above::OutsideWorld,
            &looks(),
            SectionMask::ALL,
            |_, local, _| {
                let first = sites.len() * per_site;
                sites.push((local, first..first + per_site));
            },
        );
        sites
    }

    /// The still position of `vertex` widened as far as the thinning goes (`max_widen`), as
    /// the shader's `blade_offset` does along the blade's own half width.
    fn widened(blades: &Blades, vertex: usize, widen: f32) -> Vec3 {
        let yaw = blades.shapes[vertex][3];
        let half = blades.spans[vertex][1];
        blades.position(vertex).unwrap()
            + Vec3::new(yaw.cos(), 0.0, yaw.sin()) * (half * (widen - 1.0))
    }

    /// How far the shader may move `vertex` toward -x, +x, -z and +z: its blade's bend room
    /// times its share of the way up times its height above the root.
    fn bend_travel(blades: &Blades, vertex: usize) -> [f32; 4] {
        let travel = blades.spans[vertex][0] * blades.shapes[vertex][1];
        BendRoom::unpack(blades.colors[vertex][3])
            .bends()
            .map(|bend| bend * travel)
    }

    /// Same input, same blades; the same blocks elsewhere get other blades.
    #[test]
    fn blades_are_deterministic_and_depend_on_the_world_position() {
        let lod = full(&params());
        let chunk = meadow(10);
        let here = build(ChunkPos::new(0, 0, 0), &chunk, &lod);
        assert_eq!(here, build(ChunkPos::new(0, 0, 0), &chunk, &lod));
        let there = build(ChunkPos::new(-3, 2, 7), &chunk, &lod);
        assert_eq!(here.vertex_count(), there.vertex_count());
        assert_ne!(here.shapes, there.shapes);
        assert_ne!(
            here.colors, there.colors,
            "kinds differ from place to place"
        );
    }

    /// Vertex and index counts per section follow the section's blade count, with the full
    /// count's segments only at full density.
    #[test]
    fn counts_follow_the_density_of_each_section() {
        let params = params();
        let full_count = params.blades();
        let thin = params.thinnest();
        assert!(thin < full_count);
        let mut lod = [thin; SECTIONS];
        lod[0] = full_count;
        let blades = build(ChunkPos::new(0, 0, 0), &meadow(10), &lod);
        let near = 64 * usize::from(full_count) * params.vertices_per_blade(full_count);
        let far = 15 * 64 * usize::from(thin) * params.vertices_per_blade(thin);
        assert_eq!(blades.vertex_count(), near + far);
        assert_eq!(params.vertices_per_blade(full_count), 7);
        assert_eq!(params.vertices_per_blade(thin), 5);
        // 3 (2n - 1) indices per blade of n segments.
        let indices = 64 * usize::from(full_count) * 15 + 15 * 64 * usize::from(thin) * 9;
        assert_eq!(blades.indices.len(), indices);
        for list in [
            blades.shapes.len(),
            blades.spans.len(),
            blades.tags.len(),
            blades.colors.len(),
        ] {
            assert_eq!(list, blades.vertex_count());
        }
        assert!(!blades.clamped);
        // The densest chunk of the defaults: 1024 × 20 × 7.
        let dense = build(ChunkPos::new(0, 0, 0), &meadow(10), &full(&params));
        assert_eq!(dense.vertex_count(), 143_360);
        assert!(dense.into_mesh().is_some());
    }

    /// Thinning keeps the lowest ranks: a thinner mesh is the denser one's first blades of
    /// each block, so a density step never moves a blade.
    #[test]
    fn a_thinner_mesh_keeps_the_first_ranks() {
        let params = BladeParams::new(&GrassSettings {
            far_blade_segments: 3,
            ..GrassSettings::default()
        });
        let chunk = meadow(4);
        let pos = ChunkPos::new(1, 0, -1);
        let build = |count: u8| {
            build_blades(
                pos,
                &chunk,
                Above::OutsideWorld,
                &Sides::OPEN,
                &looks(),
                &params,
                &[count; SECTIONS],
                SectionMask::ALL,
            )
        };
        let (dense, thin) = (build(params.blades()), build(5));
        let per_blade = params.vertices_per_blade(5);
        let (dense_site, thin_site) = (usize::from(params.blades()) * per_blade, 5 * per_blade);
        for site in 0..1024 {
            assert_eq!(
                thin.shapes[site * thin_site..(site + 1) * thin_site],
                dense.shapes[site * dense_site..site * dense_site + thin_site]
            );
            assert_eq!(
                thin.colors[site * thin_site..(site + 1) * thin_site],
                dense.colors[site * dense_site..site * dense_site + thin_site]
            );
        }
    }

    /// The direction table, turned level by level, stays within rounding of the direction
    /// computed at each height, for any yaw and the largest twists either way.
    #[test]
    fn turned_directions_match_the_direct_ones() {
        for i in 0..200 {
            let yaw = i as f32 / 200.0 * TAU;
            for twist in [-MAX_TWIST, -0.3, 0.0, 0.01, MAX_TWIST] {
                let blade = Blade {
                    height: 1.0,
                    half_width: 0.05,
                    yaw,
                    twist,
                    facing: Vec2::new(-yaw.sin(), yaw.cos()),
                    lean: Vec2::ZERO,
                    curve: 0.0,
                    reach: 1.0,
                };
                for (level, direction) in blade.directions().iter().enumerate() {
                    let direct = blade.across(level as f32 / f32::from(CHECK_LEVELS));
                    assert!(
                        (*direction - direct).length() < 1e-5,
                        "yaw {yaw} twist {twist} level {level}: {direction} vs {direct}"
                    );
                }
            }
        }
    }

    /// The fine check levels hold every vertex level of every segment count.
    #[test]
    fn check_levels_hold_every_segment_count() {
        for segments in 1..=MAX_SEGMENTS {
            assert_eq!(CHECK_LEVELS % segments, 0, "{segments}");
        }
    }

    /// In a meadow every side is open: roots stand on their block's face, blades may lean
    /// over the neighbours (some do) but no farther than one block past the face, the
    /// shader may bend them fully, and no blade is taller than the bound of the bounds.
    #[test]
    fn open_sides_let_blades_lean_over_grass() {
        let params = params();
        let chunk = meadow(10);
        let blades = build(ChunkPos::new(0, 0, 0), &chunk, &full(&params));
        let mut overhanging = 0;
        for (local, vertices) in sites(&chunk) {
            let (x, z) = (f32::from(local.x()), f32::from(local.z()));
            for vertex in vertices {
                let root = Vec3::from(blades.roots[vertex]);
                assert!((x..=x + 1.0).contains(&root.x), "{root}");
                assert!((z..=z + 1.0).contains(&root.z), "{root}");
                assert!((root.y - 11.0).abs() < 1e-6, "{root}: on the block's top");
                let p = widened(&blades, vertex, params.max_widen());
                assert!(p.x >= x - 1.0 - EPSILON && p.x <= x + 2.0 + EPSILON, "{p}");
                assert!(p.z >= z - 1.0 - EPSILON && p.z <= z + 2.0 + EPSILON, "{p}");
                assert!(
                    (11.0..=11.0 + params.max_height + 1e-3).contains(&p.y),
                    "{p}"
                );
                assert_eq!(blades.colors[vertex][3], 1.0, "full bend room");
                let p = blades.position(vertex).unwrap();
                overhanging += usize::from(p.x < x || p.x > x + 1.0 || p.z < z || p.z > z + 1.0);
            }
        }
        assert!(overhanging > 0, "no blade leans over its neighbours");
    }

    /// Isolated grass blocks (every side closed): every vertex of every blade, widened as
    /// far as the thinning goes, stays within its block's column, and bent as far as the
    /// shader may bend it, within the edge slack. Some blades lose bend room.
    #[test]
    fn closed_sides_keep_blades_on_their_block() {
        let settings = GrassSettings::default();
        let params = params();
        let mut chunk = ChunkStorage::default();
        // Not on the chunk's border, whose sides count as open.
        for x in (2..=30).step_by(2) {
            for z in (2..=30).step_by(2) {
                chunk.set(at(x, 10, z), GRASS);
            }
        }
        let blades = build(ChunkPos::new(0, 0, 0), &chunk, &full(&params));
        let sites = sites(&chunk);
        assert_eq!(sites.len(), 15 * 15);
        let slack = settings.blade_edge_slack + EPSILON;
        let mut limited = 0;
        for (local, vertices) in sites {
            let (x, z) = (f32::from(local.x()), f32::from(local.z()));
            for vertex in vertices {
                let root = Vec3::from(blades.roots[vertex]);
                assert!(root.x > x && root.x < x + 1.0, "{root}");
                assert!(root.z > z && root.z < z + 1.0, "{root}");
                for p in [
                    blades.position(vertex).unwrap(),
                    widened(&blades, vertex, params.max_widen()),
                ] {
                    assert!(p.x >= x - EPSILON && p.x <= x + 1.0 + EPSILON, "{p}");
                    assert!(p.z >= z - EPSILON && p.z <= z + 1.0 + EPSILON, "{p}");
                }
                let p = blades.position(vertex).unwrap();
                let [low_x, high_x, low_z, high_z] = bend_travel(&blades, vertex);
                assert!(
                    p.x - low_x >= x - slack && p.x + high_x <= x + 1.0 + slack,
                    "{p}"
                );
                assert!(
                    p.z - low_z >= z - slack && p.z + high_z <= z + 1.0 + slack,
                    "{p}"
                );
                let room = BendRoom::unpack(blades.colors[vertex][3]);
                limited += usize::from(room.0.iter().any(|&r| r < BendRoom::FULL));
            }
        }
        assert!(limited > 0, "no blade lost bend room");
    }

    /// A step: grass at y = 10 for x < 16, one block higher for x ≥ 16. The lower side's +x
    /// side faces a wall, the upper side's -x side a drop: no blade of either crosses x = 16,
    /// still or bent past the slack.
    #[test]
    fn a_step_closes_its_sides_on_both_levels() {
        let settings = GrassSettings::default();
        let params = params();
        let mut chunk = meadow(10);
        for x in 16..32 {
            for z in 0..32 {
                chunk.set(at(x, 10, z), STONE);
                chunk.set(at(x, 11, z), GRASS);
            }
        }
        let blades = build(ChunkPos::new(0, 0, 0), &chunk, &full(&params));
        let slack = settings.blade_edge_slack + EPSILON;
        let mut checked = 0;
        for (local, vertices) in sites(&chunk) {
            let (low, high) = (local.y() == 10, local.y() == 11);
            if !((low && local.x() == 15) || (high && local.x() == 16)) {
                continue;
            }
            for vertex in vertices {
                let p = widened(&blades, vertex, params.max_widen());
                let [low_x, high_x, _, _] = bend_travel(&blades, vertex);
                if low {
                    assert!(p.x <= 16.0 + EPSILON, "{p}");
                    let p = blades.position(vertex).unwrap();
                    assert!(p.x + high_x <= 16.0 + slack, "{p}");
                } else {
                    assert!(p.x >= 16.0 - EPSILON, "{p}");
                    let p = blades.position(vertex).unwrap();
                    assert!(p.x - low_x >= 16.0 - slack, "{p}");
                }
                checked += 1;
            }
        }
        // Both edge columns, 32 blocks each.
        assert_eq!(checked, 2 * 32 * 20 * 7);
    }

    /// The openings of a site look at the three columns across each side, at the same level,
    /// with air above; past the chunk's side they are open.
    #[test]
    fn openings_follow_the_neighbouring_sites() {
        let mut chunk = meadow(10);
        let open = |chunk: &ChunkStorage, x: u16, z: u16| {
            Openings::of(
                chunk,
                Above::OutsideWorld,
                &Sides::OPEN,
                &looks(),
                at(x, 10, z),
            )
        };
        let all = Openings {
            low_x: true,
            high_x: true,
            low_z: true,
            high_z: true,
        };
        assert_eq!(open(&chunk, 5, 5), all);
        assert_eq!(open(&chunk, 0, 31), all, "the chunk's sides count as open");
        // A block on the diagonal (6, 11, 6): +x and +z close.
        chunk.set(at(6, 11, 6), STONE);
        assert_eq!(
            open(&chunk, 5, 5),
            Openings {
                high_x: false,
                high_z: false,
                ..all
            }
        );
        // A hole beside (4, 10, 5): -x closes.
        chunk.set(at(4, 10, 5), game_voxel::BlockId::AIR);
        assert!(!open(&chunk, 5, 5).low_x);
        assert!(open(&chunk, 5, 5).low_z);
    }

    /// Across a chunk border the columns are read in the chunk beside, so a step lying
    /// exactly on the border closes the side like anywhere else; a chunk beside that is not
    /// loaded leaves it open. A corner site reads the diagonal chunk too.
    #[test]
    fn openings_read_the_chunks_beside() {
        let chunk = meadow(10);
        let level = meadow(10);
        // A step down right across the +x border, beside the site (31, 10, 5).
        let mut stepped = meadow(10);
        stepped.set(at(0, 10, 5), game_voxel::BlockId::AIR);
        let open = |sides: &Sides<'_>, x: u16, z: u16| {
            Openings::of(&chunk, Above::OutsideWorld, sides, &looks(), at(x, 10, z))
        };
        assert!(open(&Sides::OPEN, 31, 5).high_x, "not loaded: open");
        assert!(
            open(&with(&[((1, 0), &level)]), 31, 5).high_x,
            "the meadow runs on"
        );
        let step = with(&[((1, 0), &stepped)]);
        assert!(!open(&step, 31, 5).high_x, "a step on the border closes");
        assert!(open(&step, 31, 5).low_x && open(&step, 31, 5).low_z);
        // The step is across the border from (31, 4..=6) only.
        assert!(open(&step, 31, 8).high_x);
        // On the -x side, offsets mirror: the site (0, 10, 5) reads the chunk at dx = -1.
        assert!(!open(&with(&[((-1, 0), &mirrored(&stepped))]), 0, 5).low_x);
        // Corner (31, 31): +x reads the east chunk for z 30 and 31, the diagonal for z 32.
        let mut diagonal_step = meadow(10);
        diagonal_step.set(at(0, 10, 0), game_voxel::BlockId::AIR);
        let corner = with(&[((1, 0), &level), ((0, 1), &level)]);
        assert!(open(&corner, 31, 31).high_x, "diagonal not loaded: open");
        let corner = with(&[((1, 0), &level), ((0, 1), &level), ((1, 1), &diagonal_step)]);
        assert!(!open(&corner, 31, 31).high_x);
        assert!(!open(&corner, 31, 31).high_z);
    }

    /// The chunks `beside`, each at its chunk offset, air above them.
    fn with<'a>(beside: &[((i32, i32), &'a ChunkStorage)]) -> Sides<'a> {
        let mut sides = Sides::OPEN;
        for &(offset, chunk) in beside {
            let index = SIDE_OFFSETS.iter().position(|&o| o == offset).unwrap();
            sides.chunks[index] = Some((chunk, Above::OutsideWorld));
        }
        sides
    }

    /// `chunk` mirrored along x (column `x` becomes `31 - x`).
    fn mirrored(chunk: &ChunkStorage) -> ChunkStorage {
        let mut out = ChunkStorage::default();
        for local in LocalPos::all() {
            let flipped = at(31 - local.x(), local.y(), local.z());
            out.set(flipped, chunk.get(local));
        }
        out
    }

    /// A blade's first `n` roots spread over the face: every quarter of it gets some of the
    /// first 8 blades of most blocks (a low-discrepancy sequence, jittered: not clumps).
    #[test]
    fn the_first_ranks_cover_the_face() {
        let params = params();
        let blades = build(ChunkPos::new(0, 0, 0), &meadow(10), &[8; SECTIONS]);
        let per_site = 8 * params.vertices_per_blade(8);
        let mut covered = 0;
        for (site, roots) in blades.roots.chunks(per_site).enumerate() {
            let (x, z) = ((site % 32) as f32, (site / 32) as f32);
            let mut quarters = [false; 4];
            for root in roots.iter().step_by(params.vertices_per_blade(8)) {
                let (u, v) = (root[0] - x, root[2] - z);
                quarters[usize::from(u >= 0.5) + 2 * usize::from(v >= 0.5)] = true;
            }
            covered += usize::from(quarters.iter().all(|&q| q));
        }
        // About 985 with the defaults (1020 without the jitter).
        assert!(
            covered >= 950,
            "{covered} of 1024 blocks have every quarter"
        );
    }

    /// The height factor swings between its bounds in patches: both extremes are common.
    #[test]
    fn heights_vary_in_patches() {
        let settings = GrassSettings::default();
        let params = params();
        let factors: Vec<f32> = (0..128_i32)
            .flat_map(|x| (0..128_i32).map(move |z| [f64::from(x) + 0.5, f64::from(z) + 0.5]))
            .map(|world| params.height_patch(world))
            .collect();
        let (min, max) = (settings.height_patch_min, settings.height_patch_max);
        assert!(factors.iter().all(|&f| f >= min - 1e-6 && f <= max + 1e-6));
        let share = |keep: &dyn Fn(f32) -> bool| {
            factors.iter().filter(|&&f| keep(f)).count() as f32 / factors.len() as f32
        };
        // About a third short and a quarter tall with the defaults.
        assert!(share(&|f| f <= min + 0.1) > 0.15);
        assert!(share(&|f| f >= max - 0.1) > 0.15);
        // Neighbours agree (patches, not noise per blade).
        let near = params.height_patch([10.0, 10.0]) - params.height_patch([10.1, 10.0]);
        assert!(near.abs() < 0.2, "{near}");
    }

    /// Kinds follow their weights over a large area; a kind without weight never grows; no
    /// weight at all: every kind evenly.
    #[test]
    fn kinds_follow_their_weights() {
        let shares = |params: &BladeParams| {
            let mut counts = [0_usize; MAX_BLADE_KINDS];
            let mut total = 0;
            for x in -64..64 {
                for z in -64..64 {
                    for rank in 0..4 {
                        let seed = grass_seed(BlockPos::new(x, 10, z), rank);
                        let world = [f64::from(x) + 0.5, f64::from(z) + 0.5];
                        counts[params.kind_index(world, unit(seed, salt::KIND))] += 1;
                        total += 1;
                    }
                }
            }
            counts.map(|count| count as f32 / total as f32)
        };
        let settings = GrassSettings::default();
        let found = shares(&params());
        for (kind, share) in settings.blade_kinds.iter().zip(found) {
            assert!((share - kind.weight).abs() < 0.05, "{share} for {kind:?}");
        }
        // Weight 0 for the second kind: never picked, the others share its blades.
        let mut kinds = BladeKind::defaults();
        kinds[1].weight = 0.0;
        let without = BladeParams::new(&GrassSettings {
            blade_kinds: kinds.clone(),
            ..GrassSettings::default()
        });
        assert_eq!(shares(&without)[1], 0.0);
        // No weight at all, or no kind: evenly, or the default kind only.
        for kind in &mut kinds {
            kind.weight = 0.0;
        }
        let even = shares(&BladeParams::new(&GrassSettings {
            blade_kinds: kinds,
            ..GrassSettings::default()
        }));
        assert!(
            even[..4].iter().all(|&share| (share - 0.25).abs() < 0.06),
            "{even:?}"
        );
        let none = BladeParams::new(&GrassSettings {
            blade_kinds: Vec::new(),
            ..GrassSettings::default()
        });
        assert_eq!(none.kind_count, 1);
        assert_eq!(shares(&none)[0], 1.0);
    }

    /// Regression guard (as for the cards): stacked grass layers give more than `u16::MAX`
    /// vertices; every index stays within the mesh and within its own blade.
    #[test]
    fn stacked_layers_index_past_u16() {
        let mut chunk = ChunkStorage::default();
        for y in (0..32).step_by(2) {
            for x in 0..32 {
                for z in 0..32 {
                    chunk.set(at(x, y, z), GRASS);
                }
            }
        }
        // 16 layers × 1024 sites × 4 blades × 7 vertices = 458752 vertices.
        let params = BladeParams::new(&GrassSettings {
            blades_per_block: 4,
            max_chunk_vertices: usize::MAX,
            ..GrassSettings::default()
        });
        let blades = build_blades(
            ChunkPos::new(0, 0, 0),
            &chunk,
            Above::OutsideWorld,
            &Sides::OPEN,
            &looks(),
            &params,
            &full(&params),
            SectionMask::ALL,
        );
        assert!(!blades.clamped);
        assert!(blades.vertex_count() > usize::from(u16::MAX));
        assert_eq!(blades.vertex_count(), 16 * 1024 * 4 * 7);
        let per_blade = params.vertices_per_blade(params.blades());
        for (triangle, corners) in blades.indices.as_chunks::<3>().0.iter().enumerate() {
            // 5 triangles per blade of 3 segments.
            let blade = u32::try_from(triangle / 5 * per_blade).unwrap();
            for &corner in corners {
                assert!((blade..blade + 7).contains(&corner), "{corners:?}");
            }
        }
        assert_eq!(
            blades.indices.iter().max().copied(),
            u32::try_from(blades.vertex_count() - 1).ok()
        );
    }

    /// Uneven ground with a step and stone patches: sites in every section, openings that
    /// cross section borders.
    fn uneven() -> ChunkStorage {
        let mut chunk = meadow(10);
        for x in 0..32 {
            for z in 0..32 {
                if (x + 2 * z) % 7 == 0 {
                    chunk.set(at(x, 10, z), STONE);
                }
                if x >= 13 && z >= 6 {
                    chunk.set(at(x, 11, z), GRASS);
                }
            }
        }
        chunk
    }

    /// The vertices of `blades` (a full-density build of `chunk`) of the sites of `section`,
    /// in order, as one mesh's attributes.
    fn section_part(blades: &Blades, chunk: &ChunkStorage, section: usize) -> Blades {
        let mut part = Blades::default();
        for (local, vertices) in sites(chunk) {
            if section_of(local.x(), local.z()) == section {
                part.roots
                    .extend_from_slice(&blades.roots[vertices.clone()]);
                part.shapes
                    .extend_from_slice(&blades.shapes[vertices.clone()]);
                part.spans
                    .extend_from_slice(&blades.spans[vertices.clone()]);
                part.tags.extend_from_slice(&blades.tags[vertices.clone()]);
                part.colors.extend_from_slice(&blades.colors[vertices]);
            }
        }
        part
    }

    fn build_sections(chunk: &ChunkStorage, sections: SectionMask) -> Blades {
        let params = params();
        build_blades(
            ChunkPos::new(2, 0, -1),
            chunk,
            Above::OutsideWorld,
            &Sides::OPEN,
            &looks(),
            &params,
            &full(&params),
            sections,
        )
    }

    /// Each section's mesh holds exactly the whole chunk's blades of its sites, in the same
    /// order (below the budget): splitting the chunk changes no blade.
    #[test]
    fn each_section_holds_the_whole_chunks_blades_of_its_sites() {
        let chunk = uneven();
        let whole = build_sections(&chunk, SectionMask::ALL);
        let mut total = 0;
        for section in 0..SECTIONS {
            let alone = build_sections(&chunk, SectionMask::one(section));
            let expected = section_part(&whole, &chunk, section);
            assert!(alone.vertex_count() > 0, "section {section} has sites");
            assert_eq!(alone.roots, expected.roots, "section {section}");
            assert_eq!(alone.shapes, expected.shapes, "section {section}");
            assert_eq!(alone.spans, expected.spans, "section {section}");
            assert_eq!(alone.tags, expected.tags, "section {section}");
            assert_eq!(alone.colors, expected.colors, "section {section}");
            assert!(!alone.clamped);
            total += alone.vertex_count();
        }
        assert_eq!(total, whole.vertex_count());
        // Two sections together: the union, in chunk order.
        let pair = build_sections(&chunk, SectionMask::one(1) | SectionMask::one(6));
        assert_eq!(
            pair.vertex_count(),
            build_sections(&chunk, SectionMask::one(1)).vertex_count()
                + build_sections(&chunk, SectionMask::one(6)).vertex_count()
        );
        assert_eq!(
            build_sections(&chunk, SectionMask::default()),
            Blades::default()
        );
    }

    /// A section's blades all grow from its own columns.
    #[test]
    fn a_sections_roots_are_in_its_columns() {
        let chunk = uneven();
        for section in 0..SECTIONS {
            let ((x0, x1), (z0, z1)) = section_columns(section);
            let blades = build_sections(&chunk, SectionMask::one(section));
            for root in &blades.roots {
                assert!(
                    (f32::from(x0)..f32::from(x1)).contains(&root[0])
                        && (f32::from(z0)..f32::from(z1)).contains(&root[2]),
                    "section {section}: root {root:?}"
                );
            }
        }
    }

    /// Fix of the edit spike: the budget is per section, so a dense section is cut alone and
    /// rebuilding one section never depends on another.
    #[test]
    fn the_budget_cuts_a_dense_section_alone() {
        // Section 0 (x < 8, z < 8) holds 16 stacked layers of grass, the others one.
        let mut chunk = meadow(1);
        for y in (3..32).step_by(2) {
            for x in 0..8 {
                for z in 0..8 {
                    chunk.set(at(x, y, z), GRASS);
                }
            }
        }
        let params = params();
        let budget = params.section_budget();
        assert_eq!(
            budget,
            GrassSettings::default().max_chunk_vertices / SECTIONS
        );
        let dense = build_sections(&chunk, SectionMask::one(0));
        assert!(dense.clamped);
        assert!(dense.vertex_count() <= budget, "{}", dense.vertex_count());
        let per_site = usize::from(params.blades()) * params.vertices_per_blade(params.blades());
        for section in 1..SECTIONS {
            let other = build_sections(&chunk, SectionMask::one(section));
            assert!(!other.clamped, "section {section}");
            assert_eq!(other.vertex_count(), 64 * per_site, "section {section}");
        }
        let whole = build_sections(&chunk, SectionMask::ALL);
        assert!(whole.clamped);
        assert_eq!(
            whole.vertex_count(),
            dense.vertex_count() + 15 * 64 * per_site
        );
    }

    #[test]
    fn section_masks_and_columns() {
        assert_eq!(section_columns(0), ((0, 8), (0, 8)));
        assert_eq!(section_columns(SECTIONS - 1), ((24, 32), (24, 32)));
        for section in 0..SECTIONS {
            let ((x0, _), (z0, _)) = section_columns(section);
            assert_eq!(section_of(x0, z0), section);
            assert_eq!(section_of(x0 + 7, z0 + 7), section);
        }
        assert_eq!(SectionMask::ALL.len(), SECTIONS);
        assert!(
            SectionMask::one(SECTIONS).is_empty(),
            "past the last section"
        );
        let mut columns = ColumnMask::default();
        columns.insert(8, 7);
        assert_eq!(SectionMask::of_columns(&columns), SectionMask::one(1));
        assert_eq!(
            SectionMask::of_columns(&columns.dilated()),
            [0, 1, 4, 5].into_iter().collect()
        );
        assert_eq!(
            SectionMask::of_columns(&ColumnMask::default()),
            SectionMask::default()
        );
        assert_eq!(SectionMask::of_columns(&ColumnMask::FULL), SectionMask::ALL);
    }

    /// Past a section's vertex budget, its blades are cut: at most the budget.
    #[test]
    fn the_chunk_budget_cuts_blades() {
        let params = BladeParams::new(&GrassSettings {
            max_chunk_vertices: 50_000,
            ..GrassSettings::default()
        });
        let blades = build_blades(
            ChunkPos::new(0, 0, 0),
            &meadow(3),
            Above::OutsideWorld,
            &Sides::OPEN,
            &looks(),
            &params,
            &full(&params),
            SectionMask::ALL,
        );
        assert!(blades.clamped);
        // 64 sites a section, each cut to its share of the chunk's budget.
        assert!(blades.vertex_count() <= 50_000, "{}", blades.vertex_count());
        assert!(blades.vertex_count() > 25_000, "{}", blades.vertex_count());
        // A tiny budget still grows one blade per block.
        let tiny = BladeParams::new(&GrassSettings {
            max_chunk_vertices: 0,
            ..GrassSettings::default()
        });
        let one = build_blades(
            ChunkPos::new(0, 0, 0),
            &meadow(3),
            Above::OutsideWorld,
            &Sides::OPEN,
            &looks(),
            &tiny,
            &full(&tiny),
            SectionMask::ALL,
        );
        assert_eq!(one.vertex_count(), 1024 * tiny.vertices_per_blade(1));
    }

    /// Triangles wind counter-clockwise seen from the side the blade faces at their first
    /// corner (the side the shader's facing normal points to, its front faces), twist, lean
    /// and curve included.
    #[test]
    fn triangles_face_the_blade_normal() {
        let blades = build(ChunkPos::new(0, 0, 0), &meadow(10), &[20; SECTIONS]);
        for corners in blades.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|i| blades.position(i as usize).unwrap());
            let yaw = blades.shapes[corners[0] as usize][3];
            let facing = Vec3::new(-yaw.sin(), 0.0, yaw.cos());
            assert!((b - a).cross(c - a).dot(facing) > 0.0, "{corners:?}");
        }
    }

    /// Every vertex of a blade shares its root, rank and colour; its root vertices share its
    /// yaw and sit on the root; the tip is one vertex at `t = 1`, of no width. Colours are the
    /// tint times a kind's tint.
    #[test]
    fn a_blade_shares_its_root_and_tags() {
        let params = params();
        let kinds = GrassSettings::default().blade_kinds;
        let blades = build(ChunkPos::new(2, 0, 2), &meadow(0), &[4; SECTIONS]);
        let per_blade = params.vertices_per_blade(4);
        for (blade, range) in (0..blades.vertex_count())
            .step_by(per_blade)
            .map(|first| first..first + per_blade)
            .enumerate()
        {
            let first = range.start;
            for vertex in range.clone() {
                assert_eq!(blades.roots[vertex], blades.roots[first]);
                assert_eq!(blades.tags[vertex], blades.tags[first]);
                assert_eq!(blades.colors[vertex], blades.colors[first]);
            }
            assert_eq!(blades.shapes[first][3], blades.shapes[first + 1][3]);
            assert_eq!(blades.tags[first][0], (blade % 4) as f32, "rank");
            let root = Vec3::from(blades.roots[first]);
            let base =
                (blades.position(first).unwrap() + blades.position(first + 1).unwrap()) / 2.0;
            assert!(base.distance(root) < 1e-5);
            assert_eq!(blades.spans[range.end - 1], [1.0, 0.0]);
            assert!(blades.spans[first][1] < 0.0 && blades.spans[first + 1][1] > 0.0);
            let [r, g, b, _] = blades.colors[first];
            assert!(
                kinds.iter().any(|kind| {
                    (r - (TINT[0] * kind.tint[0]).min(1.0)).abs() < 1e-6
                        && (g - (TINT[1] * kind.tint[1]).min(1.0)).abs() < 1e-6
                        && (b - (TINT[2] * kind.tint[2]).min(1.0)).abs() < 1e-6
                }),
                "{:?}",
                blades.colors[first]
            );
        }
    }

    /// The bend room survives the `Unorm8` alpha byte exactly, every combination.
    #[test]
    fn the_bend_room_packs_into_the_alpha_byte() {
        for bits in 0..=u8::MAX {
            let room = BendRoom(std::array::from_fn(|index| (bits >> (2 * index)) & 3));
            let alpha = room.packed();
            // What Bevy's `Unorm8` quantization stores and the shader reads back.
            let stored = f32::from((alpha * 255.0).round() as u8) / 255.0;
            assert_eq!(BendRoom::unpack(stored), room);
        }
        assert_eq!(BendRoom([3; 4]).packed(), 1.0);
        assert_eq!(BendRoom([3; 4]).bends(), [MAX_BEND; 4]);
        assert_eq!(BendRoom([0; 4]).bends(), [0.0; 4]);
    }

    /// The mesh is 32 bytes per vertex with `u32` indices.
    #[test]
    fn the_mesh_layout_is_compact() {
        let blades = build(ChunkPos::new(0, 0, 0), &meadow(1), &[2; SECTIONS]);
        let count = blades.vertex_count();
        let mesh = blades.into_mesh().unwrap();
        assert_eq!(mesh.get_vertex_size(), 32);
        assert_eq!(mesh.count_vertices(), count);
        assert!(matches!(mesh.indices(), Some(Indices::U32(_))));
        assert!(Blades::default().into_mesh().is_none());
    }

    /// The box holds every vertex, widened by the bend margin horizontally only.
    #[test]
    fn the_box_holds_the_bent_blades() {
        let params = params();
        let margin = params.bend_margin();
        let blades = build(ChunkPos::new(0, 0, 0), &meadow(10), &full(&params));
        let aabb = blades.aabb(margin).unwrap();
        let (min, max) = (Vec3::from(aabb.min()), Vec3::from(aabb.max()));
        let widen = Vec3::new(margin, 0.0, margin);
        for vertex in 0..blades.vertex_count() {
            let p = blades.position(vertex).unwrap();
            assert!(p.cmpge(min + widen - 1e-4).all(), "{p}");
            assert!(p.cmple(max - widen + 1e-4).all(), "{p}");
        }
        assert!((min.y - 11.0).abs() < 1e-5);
        assert!(max.y <= 11.0 + params.max_height + 1e-4);
        assert_eq!(Blades::default().aabb(margin), None);
    }

    #[test]
    fn density_falls_from_full_to_min() {
        let settings = GrassSettings::default();
        let reach = reach();
        let density = params().density(reach);
        assert_eq!(density.at(0.0), 1.0);
        assert_eq!(density.at(settings.full_density_radius), 1.0);
        assert!((density.at(reach.fade_start) - settings.min_density).abs() < 1e-5);
        assert_eq!(density.at(1000.0), settings.min_density);
        let middle = (settings.full_density_radius + reach.fade_start) / 2.0;
        assert!((density.at(middle) - (1.0 + settings.min_density) / 2.0).abs() < 1e-5);
        // A longer reach thins later.
        let far = GrassReach {
            radius: 72.0,
            fade_start: 54.0,
        };
        assert!(params().density(far).at(40.0) > density.at(40.0));
        // Broken values: finite and within range.
        let broken = Density::new(
            f32::NAN,
            -3.0,
            GrassReach {
                radius: f32::NAN,
                fade_start: f32::NAN,
            },
        );
        assert!(broken.slope.is_finite());
        assert_eq!(broken.min, MIN_DENSITY);
        assert!((MIN_DENSITY..=1.0).contains(&broken.at(5.0)));
    }

    /// A section's density step covers what the shader shows `lod_margin` blocks closer, and
    /// does not change back and forth within the hysteresis.
    #[test]
    fn section_levels_cover_the_shader_with_hysteresis() {
        let settings = GrassSettings::default();
        let params = params();
        let reach = reach();
        let blades = f32::from(params.blades());
        // Within the radius (and the margin): what the shader shows, on a step.
        let last = reach.radius + settings.lod_margin;
        for step in 0..=(last as usize * 2) {
            let distance = step as f32 * 0.5;
            let level = params.section_level(reach, distance, None);
            let shown = blades * params.density(reach).at(distance - settings.lod_margin);
            assert!(
                f32::from(level) >= shown - 1e-4,
                "{distance}: {level} < {shown}"
            );
            // Steps: `ceil(20 k / 8)`.
            assert!([3, 5, 8, 10, 13, 15, 18, 20].contains(&level), "{level}");
        }
        assert_eq!(params.section_level(reach, 0.0, None), params.blades());
        assert_eq!(
            params.section_level(reach, last - 0.5, None),
            params.thinnest()
        );
        assert_eq!(params.thinnest(), 5, "ceil(20 × 0.25) = 5, a step");
        // Past the radius: nothing (the shader has faded every blade out).
        assert_eq!(params.section_level(reach, last + 0.5, None), 0);
        assert_eq!(params.section_level(reach, 1000.0, Some(5)), 0);
        // A longer reach keeps grass there.
        let far = GrassReach {
            radius: 72.0,
            fade_start: 54.0,
        };
        assert!(params.section_level(far, last + 0.5, None) > 0);
        // Walking away: kept until `lod_hysteresis` past the step.
        let full = params.blades();
        let edge = (0..400)
            .map(|step| step as f32 * 0.1)
            .find(|&d| params.section_level(reach, d, None) < full)
            .unwrap();
        assert_eq!(params.section_level(reach, edge, Some(full)), full);
        assert!(
            params.section_level(reach, edge + settings.lod_hysteresis + 0.5, Some(full)) < full
        );
        // Coming closer: a thinner mesh is replaced as soon as it is not enough.
        assert_eq!(
            params.section_level(reach, edge - 0.2, Some(params.thinnest())),
            full
        );
    }

    /// Each section of a chunk is measured from its own box.
    #[test]
    fn the_lod_is_per_section() {
        let params = params();
        // Camera above the first section's corner: that section and its neighbours are
        // dense, the far corner thin.
        let lod = params.lod(
            reach(),
            Vec3::new(0.0, 40.0, 0.0),
            ChunkPos::new(0, 0, 0),
            None,
        );
        assert_eq!(lod[section_of(0, 0)], params.blades());
        assert!(lod[section_of(31, 31)] < params.blades());
        assert_eq!(section_of(31, 31), SECTIONS - 1);
        assert_eq!(section_of(8, 0), 1);
        assert_eq!(section_of(0, 8), SECTIONS_PER_SIDE);
        // Over budget: never denser than the current mesh, the thinnest for a new one.
        let current = [params.thinnest(); SECTIONS];
        assert_eq!(params.capped(lod, Some(&current)), current);
        assert_eq!(params.capped(lod, None), current);
        // Thinner than the current mesh: allowed.
        let thin = [3; SECTIONS];
        assert_eq!(params.capped(thin, Some(&current)), thin);
    }

    #[test]
    fn blade_params_are_clamped() {
        let broken_kind = BladeKind {
            weight: f32::NAN,
            min_height: f32::NAN,
            max_height: 9.0,
            min_width: -1.0,
            max_width: f32::INFINITY,
            min_curve: -2.0,
            max_curve: 5.0,
            max_lean: f32::NAN,
            tint: [f32::NAN, -1.0, 100.0],
        };
        let params = BladeParams::new(&GrassSettings {
            blades_per_block: 0,
            blade_segments: 9,
            far_blade_segments: 0,
            blade_kinds: vec![broken_kind; MAX_BLADE_KINDS + 3],
            height_patch_min: f32::NAN,
            height_patch_max: 50.0,
            tall_blade_share: 2.0,
            tall_blade_factor: f32::INFINITY,
            kind_patch_scale: 0.0,
            kind_patchiness: -1.0,
            height_patch_scale: f32::NAN,
            blade_root_jitter: 7.0,
            blade_max_twist: 9.0,
            blade_edge_slack: f32::NAN,
            max_widen: 0.0,
            lod_levels: 0,
            max_chunk_vertices: 0,
            ..GrassSettings::default()
        });
        assert_eq!(params.blades, 1);
        assert_eq!(params.segments, MAX_SEGMENTS);
        assert_eq!(params.far_segments, 1);
        assert_eq!(params.kind_count, MAX_BLADE_KINDS);
        let kind = params.kinds[0];
        // Every weight NaN, so 0: every kind evenly.
        assert_eq!(kind.weight, 1.0);
        assert_eq!(
            (kind.min_height, kind.max_height),
            (MIN_BLADE_SIZE, MAX_BLADE_HEIGHT)
        );
        assert_eq!(
            (kind.min_width, kind.max_width),
            (MIN_BLADE_SIZE, MAX_BLADE_WIDTH)
        );
        assert_eq!((kind.min_curve, kind.max_curve), (0.0, MAX_CURVE));
        assert_eq!(kind.max_lean, 0.0);
        assert_eq!(kind.tint, [0.0, 0.0, MAX_KIND_TINT]);
        assert_eq!(
            (params.height_patch_min, params.height_patch_max),
            (MIN_PATCH_FACTOR, MAX_PATCH_FACTOR)
        );
        assert_eq!(
            (params.tall_share, params.tall_factor),
            (1.0, MAX_TALL_FACTOR)
        );
        assert_eq!(params.kind_inv_scale, 1.0 / MIN_NOISE_CELL);
        assert_eq!(params.height_inv_scale, 1.0 / MIN_NOISE_CELL);
        assert_eq!(params.kind_patchiness, 0.0);
        assert_eq!(params.root_jitter, 1.0);
        assert_eq!(params.max_twist, MAX_TWIST);
        assert_eq!(params.edge_slack, 0.0);
        assert_eq!(params.max_height, MAX_BLADE_HEIGHT);
        assert_eq!(params.max_widen, 1.0);
        assert_eq!(params.levels, 1);
        assert_eq!(params.max_chunk_vertices, MIN_CHUNK_VERTICES);
        // Broken values still build sane blades.
        let blades = build_blades(
            ChunkPos::new(0, 0, 0),
            &meadow(5),
            Above::OutsideWorld,
            &Sides::OPEN,
            &looks(),
            &params,
            &full(&params),
            SectionMask::ALL,
        );
        assert!(blades.shapes.iter().flatten().all(|v| v.is_finite()));
        assert!(
            blades
                .colors
                .iter()
                .flatten()
                .all(|v| (0.0..=1.0).contains(v))
        );
        let many = BladeParams::new(&GrassSettings {
            blades_per_block: 255,
            ..GrassSettings::default()
        });
        assert_eq!(many.blades, MAX_BLADES_PER_BLOCK);
        assert_eq!(many.level(MAX_BLADES_PER_BLOCK), MAX_BLADES_PER_BLOCK);
    }
}
