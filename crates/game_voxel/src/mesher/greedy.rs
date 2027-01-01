//! Binary greedy mesher: the visible surface of [`mesh_naive`], drawn with merged quads.
//!
//! 1. **Bit columns.** For each axis, one `u64` per column of the 34³ padded sample (bit `i` =
//!    padded coordinate `i` along the axis): one set for the cells drawn as cubes (not air,
//!    not drawn as boxes), one for cells hiding all their faces (they darken AO), and, per face
//!    direction, one for cells hiding the face that direction looks at (ids missing from the
//!    registry hide everything, as in `mesh_naive`). The faces of blocks drawn as boxes (a half, a
//!    corner) come from `push_boxes`, as in `mesh_naive`, then merge among themselves (`boxes.rs`).
//! 2. **Face culling, 32 cells at a time.** Faces of direction `+axis` are visible where
//!    `filled & !(covering >> 1)` (`<< 1` for `-axis`), keeping only the chunk's own bits.
//! 3. **Merge key per visible face**: texture layer, flags (with `RANDOM_ROTATION`), the
//!    block's tint and the AO of its four corners, computed exactly as `mesh_naive` does.
//! 4. **Greedy merge per slice** (one slice per chunk coordinate along the normal): take the
//!    first unmerged face, widen it along the face's `u` axis while the next face has the same
//!    key, then grow it along `v` while the whole next row matches.
//!
//! Why equal keys are enough to draw exactly what `mesh_naive` draws:
//! - Two coplanar visible faces agree on the AO of every vertex they share: the vertex AO only
//!   depends on the opaque cells around that lattice point in the layer in front of the faces
//!   (both front cells are not opaque, or the faces would be hidden). So two neighbours along
//!   `u` with the same 4-corner AO have it constant along `u`, a quad wider and taller than one
//!   cell has uniform AO, and uneven AO only survives in 1-wide strips, constant along the
//!   strip. The triangles of such a quad interpolate the same values as the unit quads, and
//!   `aos[0] + aos[2] == aos[1] + aos[3]`, so the diagonal flip changes nothing on it.
//! - Layer, flags and tint are what the client derives the remaining vertex data from (the
//!   tint through [`ChunkMesh::blocks`]), so blocks that look alike merge even if their ids
//!   differ.
//! - UVs run `0..w` × `0..h` from where each texture axis enters the quad: within each cell,
//!   the fractional part is the cell's naive UV, which is what the `Repeat` sampler and the
//!   terrain shader's per-cell random rotation (`fract(uv)`) see.
//!
//! The proof in practice is `mesher/unit_faces.rs`: both meshes split into unit faces with
//! everything the shader sees on each, compared as sets (tests below).
//!
//! [`mesh_naive`]: crate::mesher::mesh_naive

mod boxes;
mod census;
mod fluid;
mod sides;

pub use census::{BlockTriangles, Merging, census};
pub use sides::{MergedFace, MergedFaces, Side, Stop, merged_faces};

use super::buried::Buried;
use super::joins::{face_texture, joined_texture};
use super::mesh::quad_indices;
use super::{
    ChunkMesh, PADDED, PaddedChunk, add, corner_shading, culled_by_its_kind, dot, drawn_as_boxes,
    hidden_by_a_join, models, moving, push_boxes, scale,
};
use crate::BlockId;
use crate::appearance::{BlockAppearances, FACES, FaceAxes, FaceFlags, FaceTexture};
use crate::light::Light;
use crate::registry::{BlockFlags, BlockRegistry};
use crate::shape::ALL_FACES;

/// Cells along a chunk edge.
const SIZE: usize = 32;
/// Cells along a padded edge.
pub(super) const SIDE: usize = PADDED as usize;
/// Columns of the padded sample along one axis.
pub(super) const COLUMNS: usize = SIDE * SIDE;
/// Bits `1..=32` of a padded column: the chunk's own cells (bits 0 and 33 are the border).
const INTERIOR: u64 = ((1u64 << SIZE) - 1) << 1;
/// For each axis, the two other axes, in the order of [`column`].
const OTHER_AXES: [[usize; 2]; 3] = [[1, 2], [0, 2], [0, 1]];

/// Meshes `padded` like [`mesh_naive`], with the same visible surface, texture data, AO and
/// UV orientation on every cell, but merges adjacent coplanar faces that carry the same layer,
/// flags, tint and 4-corner AO into one quad. Quads are emitted direction by direction (the
/// order of `FACES`), slice by slice; each has 4 vertices and 6 indices, like `mesh_naive`'s.
///
/// [`mesh_naive`]: crate::mesher::mesh_naive
// ponytail: allocates its scratch buffers (~350 KB) on each call; a reusable `GreedyMesher`
// per task thread if the bench shows the allocation.
#[must_use]
pub fn mesh_greedy(
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) -> ChunkMesh {
    let columns = Columns::new(padded, registry, appearances);
    let mut slices = Slices::new();
    let mut mesh = ChunkMesh {
        from_afar: padded.is_from_afar(),
        ..ChunkMesh::default()
    };
    // One light over every open cell (open air, a sealed cave, no light sampled): the corners
    // take it without reading a cell.
    let uniform = padded.uniform_light(|c| columns.is_opaque(c));
    for axes in &FACES {
        slices.mesh_direction(
            axes,
            &columns,
            padded,
            registry,
            appearances,
            uniform,
            &mut mesh,
        );
    }
    // The faces of the boxes as if each were alone.
    let mut single = ChunkMesh::default();
    for &p in &columns.boxed {
        // A mixed cell's parts each as their own boxes.
        let cell = padded.cell(p);
        for part in cell.parts() {
            let partner = cell.is_mixed().then(|| {
                if part == cell.first {
                    cell.second
                } else {
                    cell.first
                }
            });
            push_boxes(&mut single, padded, registry, appearances, p, part, partner);
        }
    }
    for &p in &columns.moving {
        moving::list(&mut mesh, padded, registry, appearances, p);
    }
    for &p in &columns.models {
        let has_room = models::list(&mut mesh, padded, registry, appearances, p);
        let block = padded.cell(p).first;
        if !has_room && appearances.hides_shape(block) {
            push_boxes(&mut single, padded, registry, appearances, p, block, None);
        }
    }
    boxes::merge(&mut mesh, &single, registry, appearances);
    if !padded.fluids.is_empty() {
        fluid::push_greedy(&mut mesh, padded, &columns, registry, appearances, uniform);
    }
    mesh
}

/// Column index, along `axis`, of the padded cell `q` (each coordinate in `0..34`).
pub(super) fn column(axis: usize, q: [usize; 3]) -> usize {
    let [a, b] = OTHER_AXES[axis];
    q[a] + q[b] * SIDE
}

/// Index of the only non-zero coordinate of a unit axis.
fn axis_of(v: [i32; 3]) -> usize {
    v.iter().position(|&c| c != 0).unwrap_or(0)
}

/// Occupancy of the padded sample as bit columns along each axis: `[axis][column(axis, q)]`,
/// bit `q[axis]`.
struct Columns {
    /// Cells drawn as cubes: neither air nor drawn as boxes, nor by their moving parts or their
    /// model alone.
    filled: [Vec<u64>; 3],
    /// Cells hiding all their faces: they darken AO.
    opaque: [Vec<u64>; 3],
    /// Per face (`Face as usize`), along that face's axis: cells hiding that face of theirs,
    /// so the neighbour face touching it is not drawn.
    covering: [Vec<u64>; 6],
    /// The chunk's own cells drawn as boxes (chunk-local), in sample order.
    boxed: Vec<[i32; 3]>,
    /// The chunk's own cells whose look has moving parts, likewise.
    moving: Vec<[i32; 3]>,
    /// The chunk's own cells whose look has a free model, likewise.
    models: Vec<[i32; 3]>,
    /// The cells of which nothing is seen, once holes are closed. They still count as open for the
    /// shading: that of what they touch by an edge stays as it was.
    buried: Option<Buried>,
}

/// What [`Columns::new`] asks of a block, once for a run of it.
#[derive(Clone, Copy)]
struct Asked {
    as_boxes: bool,
    /// Nothing of its shape is drawn.
    alone: bool,
    hidden: u8,
    moves: bool,
    has_model: bool,
}

impl Asked {
    fn of(block: BlockId, registry: &BlockRegistry, appearances: &BlockAppearances) -> Self {
        let alone = appearances.hides_shape(block);
        Self {
            as_boxes: !alone && drawn_as_boxes(registry, block),
            alone,
            hidden: registry.occluded_faces(block),
            moves: !appearances.moving().of(block).is_empty(),
            has_model: appearances.models().has(block),
        }
    }
}

impl Columns {
    fn new(padded: &PaddedChunk, registry: &BlockRegistry, appearances: &BlockAppearances) -> Self {
        let mut filled: [Vec<u64>; 3] = std::array::from_fn(|_| vec![0; COLUMNS]);
        let mut opaque: [Vec<u64>; 3] = std::array::from_fn(|_| vec![0; COLUMNS]);
        let mut covering: [Vec<u64>; 6] = std::array::from_fn(|_| vec![0; COLUMNS]);
        let mut boxed = Vec::new();
        let mut moving = Vec::new();
        let mut models = Vec::new();
        // Runs of the same block are the rule (air, solid ground): one lookup per run.
        let mut last: Option<(BlockId, Asked)> = None;
        // No second layer in the 27 chunks (the rule): the loop reads none.
        let has_seconds = !padded.seconds.is_empty();
        let from_afar = padded.is_from_afar();
        for (i, &block) in padded.blocks.iter().enumerate() {
            let second = if has_seconds {
                padded.seconds.get(i).copied().unwrap_or(BlockId::AIR)
            } else {
                BlockId::AIR
            };
            let asked = if second != BlockId::AIR {
                // A mixed cell: drawn as its parts' boxes, hiding what its parts
                // hide together; never in the run cache (rare, and keyed on the block alone).
                let cell = crate::Cell {
                    first: block,
                    second,
                };
                Asked {
                    as_boxes: true,
                    alone: false,
                    hidden: registry.cell_occluded_faces(cell),
                    moves: false,
                    has_model: false,
                }
            } else {
                match last {
                    Some((id, asked)) if id == block => asked,
                    _ => {
                        let asked = Asked::of(block, registry, appearances);
                        last = Some((block, asked));
                        asked
                    }
                }
            };
            let Asked { as_boxes, .. } = asked;
            let is_filled = block != BlockId::AIR && !as_boxes && !asked.alone;
            // `PaddedChunk` order: x fastest, then z, then y.
            let q = [i % SIDE, i / COLUMNS, i / SIDE % SIDE];
            // Of its place too, so not in the run cache.
            let closed = from_afar
                && second == BlockId::AIR
                && padded.is_filled(block, q.map(|c| c as i32 - 1));
            let hidden = if closed { ALL_FACES } else { asked.hidden };
            if (as_boxes || asked.moves || asked.has_model)
                && q.iter().all(|&c| (1..=SIZE).contains(&c))
            {
                let p = q.map(|c| c as i32 - 1);
                if as_boxes {
                    boxed.push(p);
                }
                if asked.moves {
                    moving.push(p);
                }
                if asked.has_model {
                    models.push(p);
                }
            }
            if !is_filled && hidden == 0 {
                continue;
            }
            for axis in 0..3 {
                let (index, bit) = (column(axis, q), 1u64 << q[axis]);
                if is_filled {
                    filled[axis][index] |= bit;
                }
                if hidden == ALL_FACES {
                    opaque[axis][index] |= bit;
                }
            }
            for (face, bits) in covering.iter_mut().enumerate() {
                if hidden & (1 << face) != 0 {
                    // Faces in `Face` order: NegX, PosX, NegY, PosY, NegZ, PosZ.
                    let axis = face / 2;
                    bits[column(axis, q)] |= 1u64 << q[axis];
                }
            }
        }
        let buried = from_afar
            .then(|| Buried::find(&opaque[0], &boxed, padded.is_inhabited()))
            .flatten();
        if let Some(buried) = &buried {
            boxed.retain(|&p| !buried.holds(p));
        }
        Self {
            filled,
            opaque,
            covering,
            boxed,
            moving,
            models,
            buried,
        }
    }

    /// Whether the chunk-local cell `p` (each coordinate in `-1..=32`) is opaque.
    fn is_opaque(&self, p: [i32; 3]) -> bool {
        // In the padded sample: `-1..=32` becomes `0..34`.
        let q = p.map(|c| (c + 1) as usize);
        (self.opaque[1][column(1, q)] >> q[1]) & 1 != 0
    }
}

/// Everything a face's vertices carry apart from positions and UVs: faces merge only when
/// their keys are equal. Bits 0..16 texture layer, 16..24 flags, 24..48 tint (r, g, b),
/// 48..56 the AO of corners c0..c3, 2 bits each, bits 56 and 57 the cutout and the translucent
/// buckets (ADR 0022: a quad goes to one mesh whole, so faces of the same look drawn in two
/// never merge); then each corner's light (ADR 0042).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct FaceKey(u64, [[u8; 4]; 4]);

impl FaceKey {
    fn new(
        texture: FaceTexture,
        tint: [u8; 3],
        aos: [u8; 4],
        lights: [[u8; 4]; 4],
        [cutout, translucent]: [bool; 2],
    ) -> Self {
        let [r, g, b] = tint.map(u64::from);
        let ao = aos.iter().enumerate().fold(0, |packed, (i, &ao)| {
            packed | (u64::from(ao & 3) << (2 * i))
        });
        Self(
            u64::from(texture.layer)
                | (u64::from(texture.flags.0) << 16)
                | (r << 24)
                | (g << 32)
                | (b << 40)
                | (ao << 48)
                | (u64::from(cutout) << 56)
                | (u64::from(translucent) << 57),
            lights,
        )
    }

    const fn lights(self) -> [[u8; 4]; 4] {
        self.1
    }

    /// This key, the same whatever the ambient occlusion.
    const fn without_occlusion(self) -> Self {
        Self(self.0 & !(0xff << 48), self.1)
    }

    /// This key, the same whatever the light.
    const fn without_light(self) -> Self {
        Self(self.0, [[0; 4]; 4])
    }

    /// What keeps a face with this key from one with the key `other`.
    fn stop(self, other: Self) -> Stop {
        const TINT: u64 = 0xff_ffff << 24;
        const OCCLUSION: u64 = 0xff << 48;
        let differs = self.0 ^ other.0;
        let (shade, light) = (differs & OCCLUSION != 0, self.1 != other.1);
        if differs & !(TINT | OCCLUSION) != 0 {
            Stop::Look
        } else if differs & TINT != 0 {
            Stop::Tint
        } else {
            match (shade, light) {
                (true, true) => Stop::Shading,
                (true, false) => Stop::Occlusion,
                (false, true) => Stop::Light,
                (false, false) => Stop::Cut,
            }
        }
    }

    fn texture(self) -> FaceTexture {
        // Truncations keep exactly the fields packed by `new`.
        FaceTexture {
            layer: self.0 as u16,
            flags: FaceFlags((self.0 >> 16) as u8),
        }
    }

    fn aos(self) -> [u8; 4] {
        std::array::from_fn(|i| ((self.0 >> (48 + 2 * i)) & 3) as u8)
    }
}

/// The visible faces of one direction, found column by column, then keyed and merged one slice
/// at a time (a slice is one chunk coordinate along the normal), in the face's `(u, v)` axes.
/// One slice's keys are 24 KiB and stay in the L1 cache; a whole direction's (786 KiB since
/// each key holds its four corners' light, ADR 0042) did not fit the L2 and made the mesher
/// 74 % slower.
struct Slices {
    /// `[(qb - 1) * 32 + (qa - 1)]`: the column's visible faces along the normal, bit `i` the
    /// face of padded cell `i` (bits 1..=32 only).
    visible: Vec<u64>,
    /// `[v]`: bit `u` is set where a face of the current slice is visible and not merged yet.
    rows: [u32; SIZE],
    /// `[v * 32 + u]`: the face's key, meaningful only where its bit is set.
    keys: Vec<FaceKey>,
}

impl Slices {
    fn new() -> Self {
        Self {
            visible: vec![0; SIZE * SIZE],
            rows: [0; SIZE],
            keys: vec![FaceKey::default(); SIZE * SIZE],
        }
    }

    /// Finds the visible faces of direction `axes`, keys them and merges them into quads
    /// appended to `mesh`, slice by slice in order.
    #[expect(
        clippy::too_many_arguments,
        reason = "what one direction is meshed from, called from one place"
    )]
    fn mesh_direction(
        &mut self,
        axes: &FaceAxes,
        columns: &Columns,
        padded: &PaddedChunk,
        registry: &BlockRegistry,
        appearances: &BlockAppearances,
        uniform: Option<Light>,
        mesh: &mut ChunkMesh,
    ) {
        let mut any = self.find_visible(axes, columns);
        while any != 0 {
            let bit = any.trailing_zeros() as usize;
            any &= any - 1;
            self.fill(axes, bit, padded, columns, registry, appearances, uniform);
            self.merge(axes, bit - 1, padded, mesh);
        }
    }

    /// Finds the visible faces of direction `axes`. The slices that have one: bit `i` for the
    /// padded cells `i` along the normal.
    fn find_visible(&mut self, axes: &FaceAxes, columns: &Columns) -> u64 {
        let normal = axes.face.offset();
        let n = axis_of(normal);
        let [a, b] = OTHER_AXES[n];
        // The chunk's own columns: padded coordinates 1..=32 on the two other axes.
        let mut any = 0_u64;
        for qb in 1..=SIZE {
            for qa in 1..=SIZE {
                let mut q = [0; 3];
                (q[a], q[b]) = (qa, qb);
                let index = column(n, q);
                let buried = columns
                    .buried
                    .as_ref()
                    .map_or(0, |buried| buried.column(n, index));
                // Front cells hiding the face this one touches (their opposite face), and those
                // from which nothing is seen.
                let covering = columns.covering[axes.face.opposite() as usize][index] | buried;
                // The front cell of bit `i` is bit `i + 1` along `+axis`, `i - 1` along `-axis`.
                let front = if normal[n] > 0 {
                    covering >> 1
                } else {
                    covering << 1
                };
                let visible = columns.filled[n][index] & !front & !buried & INTERIOR;
                self.visible[(qb - 1) * SIZE + (qa - 1)] = visible;
                any |= visible;
            }
        }
        any
    }

    /// Keys the visible faces of the slice of padded cells `bit` along the normal.
    #[expect(
        clippy::too_many_arguments,
        reason = "what one slice is keyed from, called from one place"
    )]
    fn fill(
        &mut self,
        axes: &FaceAxes,
        bit: usize,
        padded: &PaddedChunk,
        columns: &Columns,
        registry: &BlockRegistry,
        appearances: &BlockAppearances,
        uniform: Option<Light>,
    ) {
        self.rows = [0; SIZE];
        let normal = axes.face.offset();
        let (n, ua, va) = (axis_of(normal), axis_of(axes.u), axis_of(axes.v));
        let [a, b] = OTHER_AXES[n];
        for qb in 1..=SIZE {
            for qa in 1..=SIZE {
                if self.visible[(qb - 1) * SIZE + (qa - 1)] >> bit & 1 == 0 {
                    continue;
                }
                let mut q = [0; 3];
                (q[a], q[b], q[n]) = (qa, qb, bit);
                // Chunk-local cell, each coordinate in 0..32.
                let p = q.map(|c| c as i32 - 1);
                let block = padded.get(p);
                // Three of the same cutout block in a row: as `mesh_naive`.
                if culled_by_its_kind(registry, padded, p, normal, block)
                    || hidden_by_a_join(registry, padded, appearances, p, normal, block)
                {
                    continue;
                }
                let appearance = appearances.get(block);
                let (aos, lights) = corner_shading(
                    axes,
                    add(p, normal),
                    |c| columns.is_opaque(c),
                    padded,
                    uniform,
                );
                let key = FaceKey::new(
                    joined_texture(
                        face_texture(&appearance, axes.face),
                        axes,
                        padded,
                        registry,
                        appearances,
                        p,
                        block,
                    ),
                    appearance.tint,
                    aos,
                    lights,
                    [
                        registry.flags(block).contains(BlockFlags::CUTOUT),
                        appearances.is_translucent(block),
                    ],
                );
                let (u, v) = (q[ua] - 1, q[va] - 1);
                self.rows[v] |= 1u32 << u;
                self.keys[v * SIZE + u] = key;
            }
        }
    }

    /// Merges the faces [`Self::fill`] found in `slice` into quads appended to `mesh`.
    fn merge(&mut self, axes: &FaceAxes, slice: usize, padded: &PaddedChunk, mesh: &mut ChunkMesh) {
        merge_slice(&mut self.rows, &self.keys, |at, size, key| {
            let origin = cell_of(axes, slice, at);
            push_quad(mesh, axes, origin, size, padded.get(origin), key);
        });
    }
}

/// For the tools: gives `see` each slice that has a face, by its direction and its chunk coordinate along the normal,
/// its faces keyed as [`mesh_greedy`] keys them and none merged yet.
fn each_slice(
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    mut see: impl FnMut(&FaceAxes, usize, &Slices),
) {
    let columns = Columns::new(padded, registry, appearances);
    let uniform = padded.uniform_light(|c| columns.is_opaque(c));
    let mut slices = Slices::new();
    for axes in &FACES {
        let mut any = slices.find_visible(axes, &columns);
        while any != 0 {
            let bit = any.trailing_zeros() as usize;
            any &= any - 1;
            slices.fill(axes, bit, padded, &columns, registry, appearances, uniform);
            see(axes, bit - 1, &slices);
        }
    }
}

/// The chunk-local cell of face (u, v) of `slice`, the chunk coordinate along the normal.
#[inline]
fn cell_of(axes: &FaceAxes, slice: usize, [u, v]: [usize; 2]) -> [i32; 3] {
    let mut cell = [0; 3];
    cell[axis_of(axes.face.offset())] = slice as i32;
    cell[axis_of(axes.u)] = u as i32;
    cell[axis_of(axes.v)] = v as i32;
    cell
}

/// Merges one slice's faces into quads: `rows[v]` has bit `u` set where a face is to be drawn
/// (cleared as they merge), `keys[v * 32 + u]` what it carries. `emit` gets each quad's first
/// cell (u, v), its size (w, h) and its key, from the lowest v then u.
#[inline]
fn merge_slice<K: Copy + PartialEq>(
    rows: &mut [u32; SIZE],
    keys: &[K],
    mut emit: impl FnMut([usize; 2], [i32; 2], K),
) {
    for v in 0..SIZE {
        while rows[v] != 0 {
            let u = rows[v].trailing_zeros() as usize;
            let key = keys[v * SIZE + u];
            // Widen along u while the next face is visible, unmerged and alike.
            let mut w = 1;
            while u + w < SIZE && (rows[v] >> (u + w)) & 1 != 0 && keys[v * SIZE + u + w] == key {
                w += 1;
            }
            // Bits u..u + w (w is 1..=32 and u + w <= 32).
            let run = (u32::MAX >> (SIZE - w)) << u;
            // Grow along v while the whole run of the next row is unmerged and alike.
            let mut h = 1;
            while v + h < SIZE
                && rows[v + h] & run == run
                && keys[(v + h) * SIZE + u..(v + h) * SIZE + u + w]
                    .iter()
                    .all(|&k| k == key)
            {
                h += 1;
            }
            for row in &mut rows[v..v + h] {
                *row &= !run;
            }
            emit([u, v], [w as i32, h as i32], key);
        }
    }
}

/// Texture coordinate along the unit `axis` of a quad corner at `offset` from the minimum
/// corner of the quad's first cell, `extent` being the quad's size vector: from 0 where the
/// axis enters the quad to its length where it leaves. On a 1 × 1 quad, `mesh_naive`'s
/// `tex_coord`; on a larger one, each cell's fractional part is that cell's naive UV.
fn quad_tex_coord(offset: [i32; 3], axis: [i32; 3], extent: [i32; 3]) -> f32 {
    // A negative axis enters at the quad's far side.
    let start = if axis.iter().sum::<i32>() < 0 {
        dot(extent, axis.map(i32::abs))
    } else {
        0
    };
    (dot(offset, axis) + start) as f32
}

/// Appends the quad of `size` = (w, h) cells along the face's (u, v) axes, whose first cell
/// (minimum u and v) is the chunk-local `origin`, with corners in `mesh_naive`'s order.
fn push_quad(
    mesh: &mut ChunkMesh,
    axes: &FaceAxes,
    origin: [i32; 3],
    [w, h]: [i32; 2],
    block: BlockId,
    key: FaceKey,
) {
    let normal = axes.face.offset();
    let (du, dv) = (scale(axes.u, w), scale(axes.v, h));
    let extent = add(du, dv);
    // Corners c0..c3 = base, base+u·w, base+u·w+v·h, base+v·h: `u × v = normal`, so the
    // quad winds counter-clockwise seen from outside, as the unit quads do.
    let base = add(origin, normal.map(|c| c.max(0)));
    let corners = [base, add(base, du), add(base, extent), add(base, dv)];
    let (aos, lights, texture) = (key.aos(), key.lights(), key.texture());
    // Fewer than 2^32 vertices per chunk (at most 6 faces × 4 × 32768).
    let first = mesh.positions.len() as u32;
    for ((corner, ao), light) in corners.into_iter().zip(aos).zip(lights) {
        let offset = [
            corner[0] - origin[0],
            corner[1] - origin[1],
            corner[2] - origin[2],
        ];
        mesh.positions.push(corner.map(|c| c as f32));
        mesh.normals.push(normal.map(|c| c as f32));
        mesh.uvs.push([
            quad_tex_coord(offset, axes.tex_u, extent),
            quad_tex_coord(offset, axes.tex_v, extent),
        ]);
        mesh.ao.push(ao);
        mesh.light.push(light);
        mesh.blocks.push(block);
        mesh.textures.push(texture);
    }
    // On a merged quad the AO and every light channel are affine (module doc): either
    // diagonal draws the same, and the rule only decides on unit quads, as in `mesh_naive`.
    mesh.indices
        .extend(quad_indices(aos, lights).map(|i| first + i));
}

#[cfg(test)]
mod tests;
