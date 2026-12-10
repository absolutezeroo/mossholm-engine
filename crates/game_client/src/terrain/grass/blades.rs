//! Grass blade generation (step G5 of `reports/Stylized grass.md`): dense, thin, tapered
//! geometric blades on the same sites as the cards ([`super::cards`]), no texture.
//!
//! A pure function of the chunk, the chunk above it, the looks and the density of each 8×8
//! column **section** of the chunk ([`Lod`]), run in a grass build task off the main thread
//! (`super::field`). Each blade is a strip of [`BladeParams`]'s segments narrowing to a point,
//! curved forward, built from an integer hash of its block's world position and its **rank**
//! in the block (no RNG, no world seed, ADR 0022's rule for looks): the same blade in every
//! build, session and client, and an edit never moves the blades of other blocks. Roots follow
//! a low-discrepancy sequence by rank (R2, shifted per block), so the first `n` blades of a
//! block cover its face evenly for any `n`: the shader thins blades by rank with distance
//! (`blade_offset` in `grass.wesl`) and a section's mesh holds only the ranks it can show.
//!
//! # Why baked meshes (not vertex pulling)
//!
//! Estimated with the defaults (20 blades per block, 3 segments near, 2 far, every blade
//! within 16 blocks, 25 % from 36 blocks, 8 density steps, 48-block radius, 8×8-column
//! sections, nothing in sections past the radius): about 0.62 to 0.68 M vertices on a flat
//! meadow (about 2200 blocks at 140 vertices each near the camera, about 25 to 50 per block
//! farther), against about 0.8 to 1 M for the terrain; 143 k for the densest chunk (1024
//! blocks × 20 blades × 7 vertices). At 32 bytes per vertex, about 22 MB of GPU memory. Vertex
//! pulling (a few bytes per blade in a storage buffer, the blade rebuilt in the shader from
//! `vertex_index`) would cut that memory about four times but draws the same number of
//! vertices, needs the geometry written a second time in WGSL (untestable here, unlike this
//! module) and leaves Bevy's mesh path. Per-chunk meshes keep everything the cards already
//! have: async builds, edits in their frame, one batch, bounds, the radius and its
//! hysteresis.

use std::f32::consts::TAU;

use bevy::{
    asset::RenderAssetUsages,
    camera::primitives::Aabb,
    mesh::{AttributeQuantization, Indices, MeshVertexAttribute},
    prelude::*,
    render::render_resource::{PrimitiveTopology, VertexFormat},
};
use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos};

use super::cards::{Above, CoverLooks, clamp_or_min, for_each_site, grass_seed, unit};
use super::field::sane_radius;
use super::{GrassSettings, MAX_BEND};

/// Per vertex of a blade: its still offset from the blade's root (xyz, in blocks, curve and
/// width included) and the blade's yaw (w, radians). Built as `Float32x4`, stored as
/// `Float16x4` (offsets within ±2 blocks keep about a thousandth of a block). Bound at
/// `material::GRASS_DATA_LOCATION`, where cards bind their root ([`super::cards`]).
pub const ATTRIBUTE_BLADE: MeshVertexAttribute =
    MeshVertexAttribute::new("GrassBlade", 2_614_970_014, VertexFormat::Float32x4);

/// Most blades per block. A hard bound, not a tunable (ranks are exact in a half float).
pub const MAX_BLADES_PER_BLOCK: u8 = 64;
/// Most segments per blade.
pub const MAX_SEGMENTS: u8 = 4;
/// Most density steps ([`GrassSettings::lod_levels`]).
pub const MAX_LOD_LEVELS: u8 = 8;
/// Farthest a root stands past its block's top face, in blocks.
pub const MAX_OVERHANG: f32 = 0.25;
/// Widest a thinned blade gets, as a factor of its width.
pub const MAX_WIDEN: f32 = 3.0;

/// Columns per side of a section: the density is chosen per 8×8 columns of a chunk (all its
/// height), so the chunk under the camera is not dense in its far corners.
pub const SECTION_SIZE: u16 = 8;
const SECTIONS_PER_SIDE: usize = (CHUNK_SIZE as usize) / SECTION_SIZE as usize;
/// Sections per chunk.
pub const SECTIONS: usize = SECTIONS_PER_SIDE * SECTIONS_PER_SIDE;

/// Blades per block of each section of a chunk, indexed by [`section_of`]. Cards ignore it.
pub type Lod = [u8; SECTIONS];

/// Sanity bounds of the blade sizes, in blocks (a bad setting is clamped, never a panic).
const MIN_BLADE_SIZE: f32 = 0.01;
const MAX_BLADE_HEIGHT: f32 = 2.0;
const MAX_BLADE_WIDTH: f32 = 0.5;
const MAX_CURVE: f32 = 1.0;
/// Thinnest density, so the shader's `1 / sqrt(density)` stays finite.
const MIN_DENSITY: f32 = 0.05;
/// Narrowest density band, in blocks: the slope divides by it.
const MIN_DENSITY_BAND: f32 = 0.01;
/// Fewest vertices allowed per chunk: one blade of one segment (a triangle).
const MIN_CHUNK_VERTICES: usize = 3;

/// The R2 sequence's steps (Roberts, "The unreasonable effectiveness of quasirandom
/// sequences", 2018): 1/φ₂ and 1/φ₂², φ₂ the plastic number. Point `n` is
/// `fract(shift + n × step)`: any run of consecutive points spreads evenly over the square.
const R2_STEP: [f32; 2] = [0.754_877_7, 0.569_840_3];

/// `hash` index of a site's own values (its sequence shift), apart from its blades' ranks.
const SITE_INDEX: u32 = u32::MAX;

/// The section of the column (`x`, `z`) of a chunk, in `0..SECTIONS`.
pub fn section_of(x: u16, z: u16) -> usize {
    let side = |v: u16| usize::from(v / SECTION_SIZE).min(SECTIONS_PER_SIDE - 1);
    side(z) * SECTIONS_PER_SIDE + side(x)
}

/// Share of the blades shown at a distance from the camera, from [`GrassSettings`]: 1 up to
/// `full_density_radius`, then linearly down to `min_density` at `fade_start`, which it keeps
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
    pub fn new(settings: &GrassSettings) -> Self {
        let radius = sane_radius(settings.radius);
        let full_radius = clamp_or_min(settings.full_density_radius, 0.0, radius);
        let min = clamp_or_min(settings.min_density, MIN_DENSITY, 1.0);
        let end =
            clamp_or_min(settings.fade_start, 0.0, radius).max(full_radius + MIN_DENSITY_BAND);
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

/// Blade shape and density, from [`GrassSettings`] with every value clamped to a sane range.
/// A change rebuilds every mesh (`super::field`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BladeParams {
    blades: u8,
    segments: u8,
    far_segments: u8,
    min_height: f32,
    max_height: f32,
    min_width: f32,
    max_width: f32,
    min_curve: f32,
    max_curve: f32,
    overhang: f32,
    density: Density,
    max_widen: f32,
    /// The build radius, where the shader has shrunk every blade to nothing.
    radius: f32,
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

impl BladeParams {
    pub fn new(settings: &GrassSettings) -> Self {
        let segments = settings.blade_segments.clamp(1, MAX_SEGMENTS);
        let (min_height, max_height) = range(
            settings.blade_min_height,
            settings.blade_max_height,
            MIN_BLADE_SIZE,
            MAX_BLADE_HEIGHT,
        );
        let (min_width, max_width) = range(
            settings.blade_min_width,
            settings.blade_max_width,
            MIN_BLADE_SIZE,
            MAX_BLADE_WIDTH,
        );
        let (min_curve, max_curve) = range(
            settings.blade_min_curve,
            settings.blade_max_curve,
            0.0,
            MAX_CURVE,
        );
        Self {
            blades: settings.blades_per_block.clamp(1, MAX_BLADES_PER_BLOCK),
            segments,
            far_segments: settings.far_blade_segments.clamp(1, segments),
            min_height,
            max_height,
            min_width,
            max_width,
            min_curve,
            max_curve,
            overhang: clamp_or_min(settings.blade_overhang, 0.0, MAX_OVERHANG),
            density: Density::new(settings),
            max_widen: clamp_or_min(settings.max_widen, 1.0, MAX_WIDEN),
            radius: sane_radius(settings.radius),
            levels: settings.lod_levels.clamp(1, MAX_LOD_LEVELS),
            margin: clamp_or_min(settings.lod_margin, 0.0, super::field::MAX_RADIUS),
            hysteresis: clamp_or_min(settings.lod_hysteresis, 0.0, super::field::MAX_RADIUS),
            max_chunk_vertices: settings.max_chunk_vertices.max(MIN_CHUNK_VERTICES),
        }
    }

    /// Blades per block at full density.
    pub fn blades(&self) -> u8 {
        self.blades
    }

    pub fn density(&self) -> Density {
        self.density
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

    /// Blades per block the shader shows at `distance` (the last one maybe only partly
    /// grown), at least one.
    fn needed(&self, distance: f32) -> u8 {
        let shown = (f32::from(self.blades) * self.density.at(distance)).ceil();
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
        let shown = (f32::from(self.blades) * self.density.min).ceil() as u8;
        self.level(shown.clamp(1, self.blades))
    }

    /// The density step for a section whose nearest point is `distance` blocks away: none
    /// past the build radius (every blade there has faded out), else the fewest blades that
    /// hold what the shader shows.
    fn step(&self, distance: f32) -> u8 {
        if distance > self.radius {
            0
        } else {
            self.level(self.needed(distance))
        }
    }

    /// Blades per block for a section `distance` blocks from the camera that holds `current`
    /// (if built): the step covering what the shader shows `lod_margin` blocks closer, kept
    /// while it is not finer than what it shows `lod_hysteresis` blocks closer still. 0 for a
    /// section past the radius.
    pub fn section_level(&self, distance: f32, current: Option<u8>) -> u8 {
        let finer = self.step(distance - self.margin);
        let densest_kept = self.step(distance - self.margin - self.hysteresis);
        match current {
            Some(count) if (finer..=densest_kept).contains(&count) => count,
            _ => finer,
        }
    }

    /// Blades per block of every section of chunk `pos`, seen from `camera`, `current` being
    /// what its mesh holds (if built).
    pub fn lod(&self, camera: Vec3, pos: ChunkPos, current: Option<&Lod>) -> Lod {
        let origin = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
        let side = f32::from(SECTION_SIZE);
        std::array::from_fn(|section| {
            let (sx, sz) = (section % SECTIONS_PER_SIDE, section / SECTIONS_PER_SIDE);
            let min = origin + Vec3::new(sx as f32 * side, 0.0, sz as f32 * side);
            let max = min + Vec3::new(side, CHUNK_SIZE as f32, side);
            let distance = camera.distance(camera.clamp(min, max));
            self.section_level(distance, current.and_then(|lod| lod.get(section).copied()))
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
}

/// The blades of one chunk, positions relative to the chunk's minimum corner. A blade of `n`
/// segments is `2n + 1` vertices (a left and a right one per level, one at the tip) and
/// `3 (2n - 1)` indices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blades {
    /// `POSITION`: the blade's root, the same for all its vertices.
    pub roots: Vec<[f32; 3]>,
    /// [`ATTRIBUTE_BLADE`]: offset from the root (xyz) and the blade's yaw (w).
    pub shapes: Vec<[f32; 4]>,
    /// `UV_0`: (how far up the blade: 0 at the root, 1 at the tip; side: -1 left, 1 right,
    /// 0 at the tip).
    pub spans: Vec<[f32; 2]>,
    /// `UV_1`: (rank of the blade in its block; a value in `[0, 1)` of the blade, for its
    /// colour jitter and its flutter phase).
    pub tags: Vec<[f32; 2]>,
    /// `COLOR`: rgb = linear tint of the block under the blade; a = 1.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Whether the chunk's vertex budget cut its blades.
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
    /// block, no gradient to band), `u32` indices. No normal: the shader derives the blade's
    /// facing from its yaw. `RENDER_WORLD` only, like the terrain chunks.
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

/// The blades of chunk `pos` (`chunk`), `above` being what lies over its top layer, `lod`
/// the blades per block of each section. Past [`BladeParams`]'s vertex budget, every
/// section gets proportionally fewer blades (at least one per block where `lod` asks for
/// any). A section at 0 grows nothing.
pub fn build_blades(
    pos: ChunkPos,
    chunk: &ChunkStorage,
    above: Above<'_>,
    looks: &CoverLooks,
    params: &BladeParams,
    lod: &Lod,
) -> Blades {
    let mut sites = Vec::new();
    for_each_site(pos, chunk, above, looks, |block, local, tint| {
        sites.push((block, local, tint));
    });
    let mut per_section = [0_usize; SECTIONS];
    for (_, local, _) in &sites {
        per_section[section_of(local.x(), local.z())] += 1;
    }
    let mut counts: Lod = lod.map(|count| count.min(params.blades));
    let vertices = |counts: &Lod| -> usize {
        counts
            .iter()
            .zip(per_section)
            .map(|(&count, sites)| sites * usize::from(count) * params.vertices_per_blade(count))
            .sum()
    };
    let total = vertices(&counts);
    let clamped = total > params.max_chunk_vertices;
    if clamped {
        // Fewer blades and maybe fewer segments: never more vertices than the scale allows.
        let scale = params.max_chunk_vertices as f32 / total as f32;
        counts = counts.map(|count| ((f32::from(count) * scale) as u8).clamp(count.min(1), count));
    }
    let mut blades = Blades {
        clamped,
        ..Blades::default()
    };
    let capacity = vertices(&counts);
    blades.roots.reserve_exact(capacity);
    blades.shapes.reserve_exact(capacity);
    blades.spans.reserve_exact(capacity);
    blades.tags.reserve_exact(capacity);
    blades.colors.reserve_exact(capacity);
    for (block, local, tint) in sites {
        let count = counts[section_of(local.x(), local.z())];
        push_site(&mut blades, block, local, tint, count, params);
    }
    blades
}

/// The first `count` blades of the site on top of block `block` (`local` in its chunk).
fn push_site(
    blades: &mut Blades,
    block: BlockPos,
    local: LocalPos,
    tint: [f32; 3],
    count: u8,
    params: &BladeParams,
) {
    let corner = Vec3::new(
        f32::from(local.x()),
        f32::from(local.y()) + 1.0,
        f32::from(local.z()),
    );
    let site = grass_seed(block, SITE_INDEX);
    let shift = [unit(site, 1), unit(site, 2)];
    let span = 1.0 + 2.0 * params.overhang;
    let segments = params.segments_for(count);
    let color = [tint[0], tint[1], tint[2], 1.0];
    let lerp = |min: f32, max: f32, t: f32| min + (max - min) * t;
    for rank in 0..count {
        let seed = grass_seed(block, u32::from(rank));
        let random = |salt: u32| unit(seed, salt);
        // R2 point `rank + 1`, shifted per block (toroidally), spread over the face and the
        // overhang around it.
        let n = f32::from(rank) + 1.0;
        let [u, v] = [0, 1].map(|axis| (shift[axis] + n * R2_STEP[axis]).fract());
        let root = corner + Vec3::new(u * span - params.overhang, 0.0, v * span - params.overhang);
        let yaw = random(3) * TAU;
        let height = lerp(params.min_height, params.max_height, random(4));
        let width = lerp(params.min_width, params.max_width, random(5));
        let curve = lerp(params.min_curve, params.max_curve, random(6));
        let tag = [f32::from(rank), random(7)];
        // Across the blade, and the side it faces (across × up): the blade curves toward
        // it, and its triangles wind counter-clockwise seen from it (`grass.wesl` derives
        // the same facing from the yaw).
        let across = Vec3::new(yaw.cos(), 0.0, yaw.sin());
        let facing = Vec3::new(-yaw.sin(), 0.0, yaw.cos());
        // At most `MAX_BLADES_PER_BLOCK × 9` vertices per site, every cell of a chunk a site:
        // far below `u32::MAX`; checked anyway, a blade that could not be indexed is dropped.
        let Ok(first) = u32::try_from(blades.roots.len()) else {
            return;
        };
        let mut push = |offset: Vec3, t: f32, side: f32| {
            blades.roots.push(root.to_array());
            blades.shapes.push([offset.x, offset.y, offset.z, yaw]);
            blades.spans.push([t, side]);
            blades.tags.push(tag);
            blades.colors.push(color);
        };
        // Spine: up by the height, forward by `curve × height × t²` (upright at the root);
        // half width `width / 2 × (1 - t²)`: full low down, narrowing to the tip.
        let spine = |t: f32| facing * (curve * height * t * t) + Vec3::Y * (height * t);
        for level in 0..segments {
            let t = f32::from(level) / f32::from(segments);
            let half = across * (width / 2.0 * (1.0 - t * t));
            push(spine(t) - half, t, -1.0);
            push(spine(t) + half, t, 1.0);
        }
        push(spine(1.0), 1.0, 0.0);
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
    const TINT: [f32; 3] = [0.3, 0.5, 0.1];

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
        build_blades(pos, chunk, Above::OutsideWorld, &looks(), &params(), lod)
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
                &looks(),
                &params,
                &[count; SECTIONS],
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
        }
    }

    /// Roots stand on their block's top face or past its edges by at most the overhang;
    /// every vertex stays within that, widened by the reach of the curve and half a width,
    /// and between the face and the tallest blade vertically. Some roots do overhang.
    #[test]
    fn blades_stay_within_their_block_and_overhang() {
        let settings = GrassSettings::default();
        let params = params();
        let blades = build(ChunkPos::new(-1, 0, 4), &meadow(10), &full(&params));
        let overhang = settings.blade_overhang + 1e-4;
        let reach = overhang
            + settings.blade_max_curve * settings.blade_max_height
            + settings.blade_max_width / 2.0;
        let within = |value: f32, cell: f32, margin: f32| {
            value >= cell - margin && value <= cell + 1.0 + margin
        };
        let per_site = usize::from(params.blades()) * params.vertices_per_blade(params.blades());
        let mut overhanging = 0;
        // Sites come in `LocalPos` order: x, then z, at a fixed y.
        for (site, vertices) in (0..blades.vertex_count())
            .collect::<Vec<_>>()
            .chunks(per_site)
            .enumerate()
        {
            let (x, z) = ((site % 32) as f32, (site / 32) as f32);
            for &vertex in vertices {
                let root = Vec3::from(blades.roots[vertex]);
                let p = blades.position(vertex).unwrap();
                assert!(
                    within(root.x, x, overhang) && within(root.z, z, overhang),
                    "{root}"
                );
                assert!(within(p.x, x, reach) && within(p.z, z, reach), "{p}");
                assert!((root.y - 11.0).abs() < 1e-6, "{root}: on the block's top");
                assert!(
                    (11.0..=11.0 + settings.blade_max_height + 1e-3).contains(&p.y),
                    "{p}"
                );
                overhanging += usize::from(!within(root.x, x, 0.0));
            }
        }
        assert!(overhanging > 0, "no root past its block's edge");
    }

    /// A blade's first `n` roots spread over the face: every quarter of it gets some of the
    /// first 8 blades of most blocks (a low-discrepancy sequence, not clumps).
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
        assert!(
            covered >= 1000,
            "{covered} of 1024 blocks have every quarter"
        );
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
            &looks(),
            &params,
            &full(&params),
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

    /// Past the chunk's vertex budget, every section gets fewer blades, at most the budget.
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
            &looks(),
            &params,
            &full(&params),
        );
        assert!(blades.clamped);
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
            &looks(),
            &tiny,
            &full(&tiny),
        );
        assert_eq!(one.vertex_count(), 1024 * tiny.vertices_per_blade(1));
    }

    /// Triangles wind counter-clockwise seen from the side the blade faces (the side the
    /// shader's facing normal points to, its front faces).
    #[test]
    fn triangles_face_the_blade_normal() {
        let blades = build(ChunkPos::new(0, 0, 0), &meadow(10), &[3; SECTIONS]);
        for corners in blades.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|i| blades.position(i as usize).unwrap());
            let yaw = blades.shapes[corners[0] as usize][3];
            let facing = Vec3::new(-yaw.sin(), 0.0, yaw.cos());
            assert!((b - a).cross(c - a).dot(facing) > 0.0, "{corners:?}");
        }
    }

    /// Every vertex of a blade shares its root, rank, value and yaw; the root vertices sit
    /// on it, the tip is one vertex at `t = 1`.
    #[test]
    fn a_blade_shares_its_root_and_tags() {
        let params = params();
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
                assert_eq!(blades.shapes[vertex][3], blades.shapes[first][3]);
            }
            assert_eq!(blades.tags[first][0], (blade % 4) as f32, "rank");
            let root = Vec3::from(blades.roots[first]);
            let base =
                (blades.position(first).unwrap() + blades.position(first + 1).unwrap()) / 2.0;
            assert!(base.distance(root) < 1e-5);
            assert_eq!(blades.spans[range.end - 1], [1.0, 0.0]);
        }
        assert!(
            blades
                .colors
                .iter()
                .all(|&c| c == [TINT[0], TINT[1], TINT[2], 1.0])
        );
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
        assert_eq!(Blades::default().aabb(margin), None);
    }

    #[test]
    fn density_falls_from_full_to_min() {
        let settings = GrassSettings::default();
        let density = Density::new(&settings);
        assert_eq!(density.at(0.0), 1.0);
        assert_eq!(density.at(settings.full_density_radius), 1.0);
        assert!((density.at(settings.fade_start) - settings.min_density).abs() < 1e-5);
        assert_eq!(density.at(1000.0), settings.min_density);
        let middle = (settings.full_density_radius + settings.fade_start) / 2.0;
        assert!((density.at(middle) - (1.0 + settings.min_density) / 2.0).abs() < 1e-5);
        // Broken settings: finite and within range.
        let broken = Density::new(&GrassSettings {
            full_density_radius: f32::NAN,
            min_density: -3.0,
            fade_start: f32::NAN,
            ..GrassSettings::default()
        });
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
        let blades = f32::from(params.blades());
        // Within the radius (and the margin): what the shader shows, on a step.
        let last = settings.radius + settings.lod_margin;
        for step in 0..=(last as usize * 2) {
            let distance = step as f32 * 0.5;
            let level = params.section_level(distance, None);
            let shown = blades * params.density().at(distance - settings.lod_margin);
            assert!(
                f32::from(level) >= shown - 1e-4,
                "{distance}: {level} < {shown}"
            );
            // Steps: `ceil(20 k / 8)`.
            assert!([3, 5, 8, 10, 13, 15, 18, 20].contains(&level), "{level}");
        }
        assert_eq!(params.section_level(0.0, None), params.blades());
        assert_eq!(params.section_level(last - 0.5, None), params.thinnest());
        assert_eq!(params.thinnest(), 5, "ceil(20 × 0.25) = 5, a step");
        // Past the radius: nothing (the shader has faded every blade out).
        assert_eq!(params.section_level(last + 0.5, None), 0);
        assert_eq!(params.section_level(1000.0, Some(5)), 0);
        // Walking away: kept until `lod_hysteresis` past the step.
        let full = params.blades();
        let edge = (0..400)
            .map(|step| step as f32 * 0.1)
            .find(|&d| params.section_level(d, None) < full)
            .unwrap();
        assert_eq!(params.section_level(edge, Some(full)), full);
        assert!(params.section_level(edge + settings.lod_hysteresis + 0.5, Some(full)) < full);
        // Coming closer: a thinner mesh is replaced as soon as it is not enough.
        assert_eq!(
            params.section_level(edge - 0.2, Some(params.thinnest())),
            full
        );
    }

    /// Each section of a chunk is measured from its own box.
    #[test]
    fn the_lod_is_per_section() {
        let params = params();
        // Camera above the first section's corner: that section and its neighbours are
        // dense, the far corner thin.
        let lod = params.lod(Vec3::new(0.0, 40.0, 0.0), ChunkPos::new(0, 0, 0), None);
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
        let params = BladeParams::new(&GrassSettings {
            blades_per_block: 0,
            blade_segments: 9,
            far_blade_segments: 0,
            blade_min_height: f32::NAN,
            blade_max_height: 9.0,
            blade_min_width: -1.0,
            blade_max_width: f32::INFINITY,
            blade_overhang: 3.0,
            max_widen: 0.0,
            lod_levels: 0,
            max_chunk_vertices: 0,
            ..GrassSettings::default()
        });
        assert_eq!(params.blades, 1);
        assert_eq!(params.segments, MAX_SEGMENTS);
        assert_eq!(params.far_segments, 1);
        assert_eq!(
            (params.min_height, params.max_height),
            (MIN_BLADE_SIZE, MAX_BLADE_HEIGHT)
        );
        assert_eq!(
            (params.min_width, params.max_width),
            (MIN_BLADE_SIZE, MAX_BLADE_WIDTH)
        );
        assert_eq!(params.overhang, MAX_OVERHANG);
        assert_eq!(params.max_widen, 1.0);
        assert_eq!(params.levels, 1);
        assert_eq!(params.max_chunk_vertices, MIN_CHUNK_VERTICES);
        let many = BladeParams::new(&GrassSettings {
            blades_per_block: 255,
            ..GrassSettings::default()
        });
        assert_eq!(many.blades, MAX_BLADES_PER_BLOCK);
        assert_eq!(many.level(MAX_BLADES_PER_BLOCK), MAX_BLADES_PER_BLOCK);
    }
}
