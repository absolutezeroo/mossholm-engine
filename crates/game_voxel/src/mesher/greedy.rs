//! Binary greedy mesher: the visible surface of [`mesh_naive`], drawn with merged quads.
//!
//! 1. **Bit columns.** For each axis, one `u64` per column of the 34³ padded sample (bit `i` =
//!    padded coordinate `i` along the axis): one set for the cells drawn as cubes (not air,
//!    not drawn as boxes), one for cells hiding all their faces (they darken AO), and, per face
//!    direction, one for cells hiding the face that direction looks at (ids missing from the
//!    registry hide everything, as in `mesh_naive`). Blocks drawn as boxes (a half, a corner:
//!    step B3-4) are never merged: their faces come from `push_boxes`, as in `mesh_naive`.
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
//! [`mesh_naive`]: crate::mesh_naive

mod fluid;

use super::{
    ChunkMesh, FACES, FaceAxes, PADDED, PaddedChunk, add, corner_shading, culled_by_its_kind, dot,
    drawn_as_boxes, face_texture, hidden_by_a_join, joined_texture, moving, push_boxes,
    quad_indices, scale,
};
use crate::appearance::{BlockAppearances, FaceFlags, FaceTexture};
use crate::chunk::storage::BlockId;
use crate::light::Light;
use crate::registry::{BlockFlags, BlockRegistry};
use crate::shape::ALL_FACES;

/// Cells along a chunk edge.
const SIZE: usize = 32;
/// Cells along a padded edge.
const SIDE: usize = PADDED as usize;
/// Columns of the padded sample along one axis.
const COLUMNS: usize = SIDE * SIDE;
/// Bits `1..=32` of a padded column: the chunk's own cells (bits 0 and 33 are the border).
const INTERIOR: u64 = ((1u64 << SIZE) - 1) << 1;
/// For each axis, the two other axes, in the order of [`column`].
const OTHER_AXES: [[usize; 2]; 3] = [[1, 2], [0, 2], [0, 1]];

/// Meshes `padded` like [`mesh_naive`], with the same visible surface, texture data, AO and
/// UV orientation on every cell, but merges adjacent coplanar faces that carry the same layer,
/// flags, tint and 4-corner AO into one quad. Quads are emitted direction by direction (the
/// order of `FACES`), slice by slice; each has 4 vertices and 6 indices, like `mesh_naive`'s.
///
/// [`mesh_naive`]: crate::mesh_naive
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
    let mut mesh = ChunkMesh::default();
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
    for &p in &columns.boxed {
        // A mixed cell's parts each as their own boxes (step M6b).
        let cell = padded.cell(p);
        for part in cell.parts() {
            let partner = cell.is_mixed().then(|| {
                if part == cell.first {
                    cell.second
                } else {
                    cell.first
                }
            });
            push_boxes(&mut mesh, padded, registry, appearances, p, part, partner);
        }
    }
    for &p in &columns.moving {
        moving::list(&mut mesh, padded, registry, appearances, p);
    }
    if !padded.fluids.is_empty() {
        fluid::push_greedy(&mut mesh, padded, &columns, registry, appearances, uniform);
    }
    mesh
}

/// Column index, along `axis`, of the padded cell `q` (each coordinate in `0..34`).
fn column(axis: usize, q: [usize; 3]) -> usize {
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
    /// Cells drawn as cubes: neither air nor drawn as boxes, nor by their moving parts alone.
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
}

/// What [`Columns::new`] asks of a block, once for a run of it.
#[derive(Clone, Copy)]
struct Asked {
    as_boxes: bool,
    /// Nothing of its shape is drawn.
    alone: bool,
    hidden: u8,
    moves: bool,
}

impl Asked {
    fn of(block: BlockId, registry: &BlockRegistry, appearances: &BlockAppearances) -> Self {
        let alone = appearances.moving().is_alone(block);
        Self {
            as_boxes: !alone && drawn_as_boxes(registry, block),
            alone,
            hidden: registry.occluded_faces(block),
            moves: !appearances.moving().of(block).is_empty(),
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
        // Runs of the same block are the rule (air, solid ground): one lookup per run.
        let mut last: Option<(BlockId, Asked)> = None;
        // No second layer in the 27 chunks (the rule): the loop reads none.
        let has_seconds = !padded.seconds.is_empty();
        for (i, &block) in padded.blocks.iter().enumerate() {
            let second = if has_seconds {
                padded.seconds.get(i).copied().unwrap_or(BlockId::AIR)
            } else {
                BlockId::AIR
            };
            let asked = if second != BlockId::AIR {
                // A mixed cell (step M6b): drawn as its parts' boxes, hiding what its parts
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
            let Asked {
                as_boxes, hidden, ..
            } = asked;
            let is_filled = block != BlockId::AIR && !as_boxes && !asked.alone;
            // `PaddedChunk` order: x fastest, then z, then y.
            let q = [i % SIDE, i / COLUMNS, i / SIDE % SIDE];
            if (as_boxes || asked.moves) && q.iter().all(|&c| (1..=SIZE).contains(&c)) {
                let p = q.map(|c| c as i32 - 1);
                if as_boxes {
                    boxed.push(p);
                }
                if asked.moves {
                    moving.push(p);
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
        Self {
            filled,
            opaque,
            covering,
            boxed,
            moving,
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
                // Front cells hiding the face this one touches (their opposite face).
                let covering = columns.covering[axes.face.opposite() as usize][index];
                // The front cell of bit `i` is bit `i + 1` along `+axis`, `i - 1` along `-axis`.
                let front = if normal[n] > 0 {
                    covering >> 1
                } else {
                    covering << 1
                };
                let visible = columns.filled[n][index] & !front & INTERIOR;
                self.visible[(qb - 1) * SIZE + (qa - 1)] = visible;
                any |= visible;
            }
        }
        while any != 0 {
            let bit = any.trailing_zeros() as usize;
            any &= any - 1;
            self.fill(axes, bit, padded, columns, registry, appearances, uniform);
            self.merge(axes, bit - 1, padded, mesh);
        }
    }

    /// Keys the visible faces of the slice of padded cells `bit` along the normal.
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
                // Three of the same cutout block in a row (forests step F1c): as `mesh_naive`.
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
        let normal = axes.face.offset();
        let (n, ua, va) = (axis_of(normal), axis_of(axes.u), axis_of(axes.v));
        merge_slice(&mut self.rows, &self.keys, |[u, v], size, key| {
            let mut origin = [0; 3];
            origin[n] = slice as i32;
            origin[ua] = u as i32;
            origin[va] = v as i32;
            push_quad(mesh, axes, origin, size, padded.get(origin), key);
        });
    }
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
mod tests {
    use super::*;
    use crate::appearance::BlockAppearance;
    use crate::light::Light;
    use crate::mesher::fixtures::{OPAQUE, sample_blocks};
    use crate::mesher::unit_faces::{UnitFace, unit_faces};
    use crate::mesher::{ChunkBuckets, mesh_naive};
    use crate::registry::BlockFlags;
    use crate::spatial::coords::{BlockPos, ChunkPos, LocalPos};
    use crate::spatial::raycast::Face;
    use proptest::prelude::*;

    const STONE: BlockId = BlockId(1);
    /// Looks exactly like stone (another id): merges with it.
    const STONE_TWIN: BlockId = BlockId(2);
    /// Stone's textures and flags with another tint: never merges with stone.
    const RED_STONE: BlockId = BlockId(3);
    /// Tinted top, randomly rotated top and bottom, like the shipped packs' grass.
    const GRASS: BlockId = BlockId(4);
    /// Not opaque: hides nothing and darkens nothing.
    const GLASS: BlockId = BlockId(5);
    /// A bottom slab, opaque (step B3-4): drawn as its box, hides only the face under it.
    const SLAB: BlockId = BlockId(6);
    /// Stairs (two boxes), opaque: hide their bottom and their back.
    const STAIRS: BlockId = BlockId(7);
    /// Past the end of the registry and of the appearances: opaque, missing texture.
    const UNKNOWN: BlockId = BlockId(99);
    /// Leaves (ADR 0022 stage D): the glass's look, in the cutout bucket.
    const LEAVES: BlockId = BlockId(8);

    /// Forests stage B3: two branching types, `test:coral` then `test:vine`, radius 1 to 8 each
    /// (`fixtures::shaped_registry_with_branches`).
    const fn coral(radius: u16) -> BlockId {
        BlockId(8 + radius)
    }

    const fn vine(radius: u16) -> BlockId {
        BlockId(16 + radius)
    }

    const PALETTE: [BlockId; 13] = [
        STONE,
        STONE_TWIN,
        RED_STONE,
        GRASS,
        GLASS,
        SLAB,
        STAIRS,
        UNKNOWN,
        LEAVES,
        coral(3),
        coral(8),
        vine(2),
        vine(5),
    ];

    fn registry() -> BlockRegistry {
        crate::mesher::fixtures::shaped_registry_with_branches(
            &[
                ("test:stone", OPAQUE, None),
                ("test:stone_twin", OPAQUE, None),
                ("test:red_stone", OPAQUE, None),
                ("test:grass", OPAQUE, None),
                ("test:glass", BlockFlags::SOLID, None),
                (
                    "test:slab",
                    OPAQUE,
                    Some(vec![crate::shape::Box16 {
                        min: [0; 3],
                        max: [16, 8, 16],
                    }]),
                ),
                (
                    "test:stairs",
                    OPAQUE,
                    Some(vec![
                        crate::shape::Box16 {
                            min: [0; 3],
                            max: [16, 8, 16],
                        },
                        crate::shape::Box16 {
                            min: [0, 8, 8],
                            max: [16, 16, 16],
                        },
                    ]),
                ),
                // ADR 0022 stage D: leaves, looking exactly like the glass, in the cutout bucket.
                (
                    "test:leaves",
                    BlockFlags::SOLID.union(BlockFlags::CUTOUT),
                    None,
                ),
            ],
            &["test:coral", "test:vine"],
        )
    }

    fn appearances() -> BlockAppearances {
        let plain = |layer: u16| FaceTexture {
            layer,
            flags: FaceFlags::default(),
        };
        let mut rotating = [false; 6];
        rotating[Face::PosY as usize] = true;
        rotating[Face::NegY as usize] = true;
        // A layer per face, so a face drawn with another face's data shows.
        let stone = BlockAppearance {
            faces: std::array::from_fn(|i| plain(10 + i as u16)),
            tint: [255; 3],
            random_rotation: rotating,
        };
        let red_stone = BlockAppearance {
            tint: [200, 40, 40],
            ..stone
        };
        let mut grass = BlockAppearance {
            faces: [plain(20); 6],
            tint: [90, 180, 60],
            random_rotation: rotating,
        };
        grass.faces[Face::PosY as usize] = FaceTexture {
            layer: 21,
            flags: FaceFlags::TINTED,
        };
        grass.faces[Face::NegY as usize] = plain(22);
        let glass = BlockAppearance {
            faces: [plain(1); 6],
            ..BlockAppearance::MISSING
        };
        let slab = BlockAppearance {
            faces: std::array::from_fn(|i| plain(30 + i as u16)),
            tint: [180, 170, 160],
            random_rotation: rotating,
        };
        let stairs = BlockAppearance {
            faces: std::array::from_fn(|i| plain(40 + i as u16)),
            ..slab
        };
        // Branches: upright layers 50 + face (coral) and 80 + face (vine), lying along x 60
        // and 90, lying along z 70 and 100.
        let looks = |base: u16| BlockAppearance {
            faces: std::array::from_fn(|i| plain(base + i as u16)),
            ..BlockAppearance::MISSING
        };
        let mut blocks = vec![
            BlockAppearance::MISSING,
            stone,
            stone,
            red_stone,
            grass,
            glass,
            slab,
            stairs,
            glass,
        ];
        let mut lying = vec![None; blocks.len()];
        for (upright, along_x, along_z) in [(50, 60, 70), (80, 90, 100)] {
            for _ in 1..=8 {
                blocks.push(looks(upright));
                lying.push(Some(Box::new([looks(along_x), looks(along_z)])));
            }
        }
        BlockAppearances::new(blocks).with_lying(lying)
    }

    /// The layers of the quads whose centre satisfies `at`.
    fn layers_where(mesh: &ChunkMesh, at: impl Fn([f32; 3]) -> bool) -> Vec<u16> {
        (0..quads(mesh))
            .filter(|quad| {
                let corners = &mesh.positions[quad * 4..quad * 4 + 4];
                let centre =
                    std::array::from_fn(|axis| corners.iter().map(|c| c[axis]).sum::<f32>() / 4.0);
                at(centre)
            })
            .map(|quad| mesh.textures[quad * 4].layer)
            .collect()
    }

    /// Forests stage B3: a limb of four cells along x draws only its outside (no core face its
    /// arm covers, no arm face against the core, no arm end against the next cell's), and
    /// every box of it, the cores included, lies along x.
    #[test]
    fn a_limb_draws_its_outside_only_with_its_bark_along_it() {
        let limb: Vec<_> = (4..8).map(|x| ([x, 10, 10], coral(3))).collect();
        let (naive, _) = assert_same_surface(ORIGIN, &limb);
        // Inner cells: one box through the cell (`branch_boxes`), its four sides; end cells:
        // the core's four sides, its open end, and one arm's four.
        assert_eq!(quads(&naive), 2 * 4 + 2 * 9);
        let layers = layers_where(&naive, |_| true);
        assert!(layers.iter().all(|l| (60..66).contains(l)), "{layers:?}");
        // A lone branch is its core, upright.
        let (lone, _) = assert_same_surface(ORIGIN, &[([5, 5, 5], coral(2))]);
        assert_eq!(quads(&lone), 6);
        assert!(
            layers_where(&lone, |_| true)
                .iter()
                .all(|l| (50..56).contains(l))
        );
        // On glass (a full support that hides nothing) its stem's arm reaches down and its end
        // stays drawn: the core's five open faces, the arm's sides and end, the glass's six.
        let (on_glass, _) =
            assert_same_surface(ORIGIN, &[([5, 4, 5], GLASS), ([5, 5, 5], coral(2))]);
        assert_eq!(quads(&on_glass), 5 + 5 + 6);
        // Another type beside it never joins: two lone cores.
        let (apart, _) =
            assert_same_surface(ORIGIN, &[([5, 5, 5], coral(3)), ([6, 5, 5], vine(3))]);
        assert_eq!(quads(&apart), 12);
    }

    /// Forests stage B3: a stem standing on stone keeps its bark upright, its end against the
    /// stone hidden, while the limb leaving it lies along x from the stem's arm on.
    #[test]
    fn a_stem_stands_upright_and_its_limb_lies_along_its_axis() {
        let blocks = [
            ([10, 0, 10], STONE),
            ([10, 1, 10], coral(4)),
            ([10, 2, 10], coral(4)),
            ([11, 2, 10], coral(2)),
            ([12, 2, 10], coral(2)),
        ];
        let (naive, _) = assert_same_surface(ORIGIN, &blocks);
        // The stem: its cores and vertical arms upright (the core's thickest arm is vertical).
        let stem = layers_where(&naive, |c| c[0] < 10.76 && c[1] > 1.0);
        assert!(
            !stem.is_empty() && stem.iter().all(|l| (50..56).contains(l)),
            "{stem:?}"
        );
        // From the stem's arm toward +x on: along x.
        let limb = layers_where(&naive, |c| c[0] > 10.76 && c[1] > 1.0);
        assert!(
            !limb.is_empty() && limb.iter().all(|l| (60..66).contains(l)),
            "{limb:?}"
        );
        // Nothing is drawn on the stone's top under the stem (its end lies on a full face).
        assert!(
            layers_where(&naive, |c| (c[1] - 1.0).abs() < 1e-3
                && (c[0] - 10.5).abs() < 0.3)
            .iter()
            .all(|l| *l < 50)
        );
        // A limb along z lies along z.
        let along_z = [([5, 5, 5], coral(3)), ([5, 5, 6], coral(3))];
        let (naive, _) = assert_same_surface(ORIGIN, &along_z);
        assert!(
            layers_where(&naive, |_| true)
                .iter()
                .all(|l| (70..76).contains(l))
        );
    }

    fn quads(mesh: &ChunkMesh) -> usize {
        mesh.positions.len() / 4
    }

    /// Meshes `chunk` of a world made of `blocks` (world positions, air elsewhere) with both
    /// meshers, and checks that the greedy mesh draws exactly the naive one: same unit faces
    /// with the same attributes (`unit_faces` also checks the winding), never more quads.
    /// Returns (naive, greedy).
    fn assert_same_surface(
        chunk: ChunkPos,
        blocks: &[([i32; 3], BlockId)],
    ) -> (ChunkMesh, ChunkMesh) {
        let padded = sample_blocks(chunk, blocks);
        let (registry, appearances) = (registry(), appearances());
        let naive = mesh_naive(&padded, &registry, &appearances);
        let greedy = mesh_greedy(&padded, &registry, &appearances);
        assert_same_faces(
            &unit_faces(&greedy, &appearances),
            &unit_faces(&naive, &appearances),
        );
        assert!(quads(&greedy) <= quads(&naive));
        (naive, greedy)
    }

    /// Equal sorted face lists, with a short report of the differences instead of two dumps
    /// of thousands of faces.
    fn assert_same_faces(greedy: &[UnitFace], naive: &[UnitFace]) {
        if greedy == naive {
            return;
        }
        let only_in = |a: &[UnitFace], b: &[UnitFace]| -> Vec<UnitFace> {
            a.iter()
                .filter(|f| b.binary_search(f).is_err())
                .take(4)
                .cloned()
                .collect()
        };
        panic!(
            "greedy draws {} unit faces, naive {}\nonly in greedy: {:#?}\nonly in naive: {:#?}",
            greedy.len(),
            naive.len(),
            only_in(greedy, naive),
            only_in(naive, greedy),
        );
    }

    /// World positions of chunk (0, 0, 0) are its local positions.
    const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

    fn stone_at(positions: impl IntoIterator<Item = [i32; 3]>) -> Vec<([i32; 3], BlockId)> {
        positions.into_iter().map(|p| (p, STONE)).collect()
    }

    /// Every cell of the box `min..max` (exclusive), x fastest.
    fn cuboid(min: [i32; 3], max: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
        (min[1]..max[1]).flat_map(move |y| {
            (min[2]..max[2]).flat_map(move |z| (min[0]..max[0]).map(move |x| [x, y, z]))
        })
    }

    /// Forests step F1c (ADR 0022 amendment of 2026-12-21): a leaf's face toward the same leaf
    /// is drawn only when no third such leaf lies behind that one, so a canopy keeps its hull
    /// and one inner layer.
    #[test]
    fn a_canopy_draws_its_hull_and_one_inner_layer() {
        // A row of four leaves along x: 2 hull faces and 2 inner ones on x (the two middle
        // pairs culled), 16 side faces.
        let row: Vec<_> = (3..7).map(|x| ([x, 5, 5], LEAVES)).collect();
        let (naive, _) = assert_same_surface(ORIGIN, &row);
        assert_eq!(quads(&naive), 20);
        // Two leaves: nothing behind either, nothing culled.
        let pair: Vec<_> = (3..5).map(|x| ([x, 5, 5], LEAVES)).collect();
        assert_eq!(quads(&assert_same_surface(ORIGIN, &pair).0), 12);
        // A closed 32 × 32 × 8 canopy: 3,072 hull faces, as many inner ones, against 49,152
        // before the rule (every leaf face drawn).
        let canopy: Vec<_> = cuboid([0, 10, 0], [32, 18, 32])
            .map(|p| (p, LEAVES))
            .collect();
        let (naive, greedy) = assert_same_surface(ORIGIN, &canopy);
        assert_eq!(quads(&naive), 6144);
        println!("canopy: {} greedy quads", quads(&greedy));
        // Across a chunk border the cell two beyond is unknown: the face is drawn.
        let across: Vec<_> = (29..35).map(|x| ([x, 5, 5], LEAVES)).collect();
        let (naive, _) = assert_same_surface(ORIGIN, &across);
        let toward_east = |mesh: &ChunkMesh| {
            mesh.normals
                .iter()
                .step_by(4)
                .filter(|n| **n == [1.0, 0.0, 0.0])
                .count()
        };
        // Cells 29, 30, 31 of the chunk: 29 and 30 culled (the leaf behind is 31, then 32 in
        // the padding), 31 drawn (33 lies beyond the padding).
        assert_eq!(toward_east(&naive), 1);
        // Leaves beside glass of the same look, or another kind of block: never culled.
        let mixed = [([3, 5, 5], LEAVES), ([4, 5, 5], GLASS), ([5, 5, 5], LEAVES)];
        assert_eq!(quads(&assert_same_surface(ORIGIN, &mixed).0), 18);
    }

    #[test]
    fn lone_block_is_six_unit_quads() {
        let (_, greedy) = assert_same_surface(ORIGIN, &stone_at([[5, 5, 5]]));
        assert_eq!(quads(&greedy), 6);
    }

    #[test]
    fn full_chunk_in_air_is_six_quads() {
        let (naive, greedy) = assert_same_surface(ORIGIN, &stone_at(cuboid([0; 3], [32; 3])));
        assert_eq!(quads(&naive), 6 * 32 * 32);
        assert_eq!(quads(&greedy), 6);
    }

    /// Grass over stone covering the chunk and its neighbours: the top and the bottom are one
    /// quad each, whose UVs run 0..32 (tiled by the sampler, turned per cell by the shader).
    #[test]
    fn flat_ground_is_one_quad_per_side() {
        let mut blocks = stone_at(cuboid([-1, 0, -1], [33, 3, 33]));
        blocks.extend(cuboid([-1, 3, -1], [33, 4, 33]).map(|p| (p, GRASS)));
        let (naive, greedy) = assert_same_surface(ORIGIN, &blocks);
        assert_eq!(quads(&naive), 2 * 32 * 32);
        assert_eq!(quads(&greedy), 2);
        let mut uvs = greedy.uvs.clone();
        uvs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        uvs.dedup();
        assert_eq!(uvs, [[0.0, 0.0], [0.0, 32.0], [32.0, 0.0], [32.0, 32.0]]);
        assert!(greedy.textures.iter().any(|t| {
            t.flags
                .contains(FaceFlags::RANDOM_ROTATION.union(FaceFlags::TINTED))
        }));
    }

    /// Ground with a wall, a pit and a pillar: AO gradients at their feet only merge into
    /// strips along the wall, and the open ground around still merges.
    #[test]
    fn ground_with_wall_pit_and_pillar() {
        let mut blocks: Vec<_> = cuboid([-1, 3, -1], [33, 4, 33])
            .filter(|p| !(10..13).contains(&p[0]) || !(20..24).contains(&p[2]))
            .map(|p| (p, GRASS))
            .collect();
        blocks.extend(stone_at(cuboid([4, 4, 8], [22, 6, 9])));
        blocks.extend(stone_at(cuboid([28, 4, 28], [29, 9, 29])));
        let (naive, greedy) = assert_same_surface(ORIGIN, &blocks);
        assert!(quads(&greedy) * 10 < quads(&naive), "{}", quads(&greedy));
    }

    /// Stairs climbing along +X, then along -Z: every face direction and AO strips on steps.
    #[test]
    fn stairs() {
        let mut blocks = Vec::new();
        for step in 0..8 {
            blocks.extend(stone_at(cuboid([4 + step, 0, 2], [5 + step, step + 1, 10])));
            blocks.extend(stone_at(cuboid(
                [14, 0, 20 - step],
                [22, step + 1, 21 - step],
            )));
        }
        assert_same_surface(ORIGIN, &blocks);
    }

    /// Nothing can merge on a 3D checkerboard: as many quads as the naive mesh.
    #[test]
    fn checkerboard_merges_nothing() {
        let blocks = stone_at(cuboid([0; 3], [32; 3]).filter(|p| (p[0] + p[1] + p[2]) % 2 == 0));
        let (naive, greedy) = assert_same_surface(ORIGIN, &blocks);
        assert_eq!(quads(&greedy), quads(&naive));
    }

    /// Alike blocks merge whatever their id; a different tint stops the merge.
    #[test]
    fn merge_follows_the_look_not_the_id() {
        let row = |other: BlockId| {
            (4..8)
                .map(|x| ([x, 5, 5], if x % 2 == 0 { STONE } else { other }))
                .collect::<Vec<_>>()
        };
        let (_, twins) = assert_same_surface(ORIGIN, &row(STONE_TWIN));
        assert_eq!(quads(&twins), 6);
        let (naive, tinted) = assert_same_surface(ORIGIN, &row(RED_STONE));
        assert_eq!(quads(&tinted), quads(&naive));
        assert_eq!(quads(&tinted), 18);
    }

    /// Glass hides nothing and darkens nothing, an unknown id is opaque with the missing
    /// texture: same surface as the naive mesh in a mix of both on stone.
    /// ADR 0022 stage D: leaves (cutout) beside glass of the very same look never merge into
    /// one quad, and splitting the mesh puts every leaves quad in the cutout bucket and every
    /// other in the opaque one, the faces unchanged.
    #[test]
    fn a_cutout_face_never_merges_with_an_opaque_one_and_splits_off() {
        let mut blocks = stone_at(cuboid([0, 0, 0], [16, 1, 16]));
        blocks.extend(cuboid([2, 1, 2], [6, 2, 6]).map(|p| (p, GLASS)));
        blocks.extend(cuboid([6, 1, 2], [10, 2, 6]).map(|p| (p, LEAVES)));
        let (_, greedy) = assert_same_surface(ORIGIN, &blocks);
        let registry = registry();
        let appearances = appearances();
        let all = unit_faces(&greedy, &appearances);
        let ChunkBuckets {
            opaque,
            cutout,
            translucent,
            ..
        } = greedy.clone().split_buckets(&registry, &appearances);
        assert!(translucent.is_empty(), "no fluid");
        assert!(!cutout.is_empty() && !opaque.is_empty());
        assert!(cutout.blocks.iter().all(|&block| block == LEAVES));
        assert!(opaque.blocks.iter().all(|&block| block != LEAVES));
        assert_eq!(quads(&opaque) + quads(&cutout), quads(&greedy));
        // Every leaves top face, and only those, is cut out: 4 × 4 cells looking up.
        let up_area = |mesh: &ChunkMesh| -> f32 {
            mesh.positions
                .as_chunks::<4>()
                .0
                .iter()
                .zip(mesh.normals.as_chunks::<4>().0)
                .filter(|(_, normals)| normals[0] == [0.0, 1.0, 0.0])
                .map(|(corners, _)| {
                    let span = |axis: usize| {
                        let values = corners.iter().map(|corner| corner[axis]);
                        values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
                    };
                    span(0) * span(2)
                })
                .sum()
        };
        assert_eq!(up_area(&cutout), 16.0);
        let mut parts = unit_faces(&opaque, &appearances);
        parts.extend(unit_faces(&cutout, &appearances));
        parts.sort();
        assert_eq!(parts, all);
        // A mesh without cutout blocks is kept whole.
        let plain = mesh_greedy(
            &sample_blocks(ORIGIN, &stone_at([[1, 1, 1]])),
            &registry,
            &appearances,
        );
        let split = plain.clone().split_buckets(&registry, &appearances);
        assert!(split.cutout.is_empty() && split.translucent.is_empty());
        assert_eq!(split.opaque, plain);
    }

    /// The same for a block seen through beside one of the very same look seen whole.
    #[test]
    fn a_translucent_face_never_merges_with_an_opaque_one() {
        let mut blocks = stone_at(cuboid([0, 0, 0], [4, 1, 4]));
        blocks.extend(cuboid([4, 0, 0], [8, 1, 4]).map(|p| (p, STONE_TWIN)));
        let padded = sample_blocks(ORIGIN, &blocks);
        let registry = registry();
        let plain = appearances();
        let through = |id: u16| BlockId(id) == STONE_TWIN;
        let looks = plain
            .clone()
            .with_translucent((0..9).map(through).collect());
        let merged = mesh_greedy(&padded, &registry, &plain);
        let split = mesh_greedy(&padded, &registry, &looks);
        assert!(quads(&split) > quads(&merged));
        let ChunkBuckets {
            opaque,
            translucent,
            ..
        } = split.split_buckets(&registry, &looks);
        assert!(!opaque.is_empty() && !translucent.is_empty());
        for (mesh, block, from) in [(opaque, STONE, 0.0), (translucent, STONE_TWIN, 4.0)] {
            assert!(mesh.blocks.iter().all(|&one| one == block));
            let mut across = mesh.positions.iter().map(|p| p[0]);
            assert!(
                across.all(|x| (from..=from + 4.0).contains(&x)),
                "{block:?}"
            );
        }
    }

    #[test]
    fn glass_and_unknown_blocks() {
        let mut blocks = stone_at(cuboid([0, 0, 0], [16, 2, 16]));
        blocks.extend(cuboid([2, 2, 2], [6, 5, 3]).map(|p| (p, GLASS)));
        blocks.extend(cuboid([8, 2, 2], [12, 3, 6]).map(|p| (p, UNKNOWN)));
        blocks.extend([([3, 2, 6], GLASS), ([3, 3, 6], UNKNOWN), ([9, 3, 9], GLASS)]);
        let (_, greedy) = assert_same_surface(ORIGIN, &blocks);
        assert!(greedy.blocks.contains(&UNKNOWN) && greedy.blocks.contains(&GLASS));
    }

    /// A chunk with negative coordinates, blocks on all six borders and in its neighbours:
    /// border faces are culled and darkened by the neighbours, and blocks of the one-block
    /// shell add occlusion but no faces.
    #[test]
    fn chunk_borders_with_neighbours() {
        let chunk = ChunkPos::new(-1, -2, 3);
        let origin = chunk.block(LocalPos::default());
        let world = |p: [i32; 3]| [origin.x + p[0], origin.y + p[1], origin.z + p[2]];
        // A fixed pattern over the chunk's edges and the cells just past them.
        let blocks: Vec<_> = cuboid([-2; 3], [34; 3])
            .filter(|p| p.iter().any(|&c| !(2..30).contains(&c)))
            .filter(|p| (p[0] * 7 + p[1] * 3 + p[2] * 5).rem_euclid(5) < 2)
            .map(|p| (world(p), PALETTE[(p[0] + 2 * p[2]).rem_euclid(6) as usize]))
            .collect();
        assert_same_surface(chunk, &blocks);
        // Only the shell: occlusion and nothing to mesh.
        let shell: Vec<_> = blocks
            .iter()
            .copied()
            .filter(|(p, _)| {
                let local = [p[0] - origin.x, p[1] - origin.y, p[2] - origin.z];
                local.iter().any(|&c| !(0..32).contains(&c))
            })
            .collect();
        let (naive, greedy) = assert_same_surface(chunk, &shell);
        assert!(naive.is_empty() && greedy.is_empty());
    }

    #[test]
    fn face_keys_round_trip() {
        let texture = FaceTexture {
            layer: 0xbeef,
            flags: FaceFlags(0xa5),
        };
        let lights = [[255, 0, 17, 34], [1, 2, 3, 4], [0; 4], [255; 4]];
        let key = FaceKey::new(texture, [1, 2, 3], [3, 0, 2, 1], lights, [false; 2]);
        assert_eq!(key.texture(), texture);
        assert_eq!(key.aos(), [3, 0, 2, 1]);
        assert_eq!(key.lights(), lights);
        assert_ne!(
            key,
            FaceKey::new(texture, [1, 2, 4], [3, 0, 2, 1], lights, [false; 2])
        );
        // So does the mesh each is drawn in.
        for bucket in [[true, false], [false, true]] {
            let other = FaceKey::new(texture, [1, 2, 3], [3, 0, 2, 1], lights, bucket);
            assert_ne!(key, other);
            assert_eq!((other.texture(), other.aos()), (key.texture(), key.aos()));
        }
        // Light alone keeps two faces apart (ADR 0042).
        assert_ne!(
            key,
            FaceKey::new(texture, [1, 2, 3], [3, 0, 2, 1], [[255; 4]; 4], [false; 2])
        );
    }

    /// Random blocks of the palette in an 8³ box at a corner or in the middle of a chunk
    /// (crossing into the neighbours at a corner), at a random density.
    fn random_box() -> impl Strategy<Value = (ChunkPos, Vec<([i32; 3], BlockId)>)> {
        (
            prop::sample::select(vec![ORIGIN, ChunkPos::new(-1, -2, 3)]),
            prop::array::uniform3(prop::sample::select(vec![-1, 12, 26])),
            0u32..=100,
            prop::collection::vec((0u32..100, 0..PALETTE.len()), 512),
        )
            .prop_map(|(chunk, corner, density, cells)| {
                let origin = chunk.block(LocalPos::default());
                let blocks = cuboid([0; 3], [8; 3])
                    .zip(cells)
                    .filter(|&(_, (roll, _))| roll < density)
                    .map(|(p, (_, kind))| {
                        let world = [
                            origin.x + corner[0] + p[0],
                            origin.y + corner[1] + p[1],
                            origin.z + corner[2] + p[2],
                        ];
                        (world, PALETTE[kind])
                    })
                    .collect();
                (chunk, blocks)
            })
    }

    /// A 12 × 12 heightmap (heights 0..6) of one block kind per column, at the chunk's low
    /// corner (crossing into the neighbours): terrain-like steps, AO strips and merges.
    fn random_terrain() -> impl Strategy<Value = (ChunkPos, Vec<([i32; 3], BlockId)>)> {
        (
            prop::sample::select(vec![ORIGIN, ChunkPos::new(-1, -2, 3)]),
            prop::collection::vec((0i32..6, 0..PALETTE.len()), 144),
        )
            .prop_map(|(chunk, columns)| {
                let origin = chunk.block(LocalPos::default());
                let mut blocks = Vec::new();
                for (i, (height, kind)) in columns.into_iter().enumerate() {
                    let (x, z) = (i as i32 % 12 - 2, i as i32 / 12 - 2);
                    for y in -1..height {
                        let world = [origin.x + x, origin.y + y, origin.z + z];
                        blocks.push((world, PALETTE[kind]));
                    }
                }
                (chunk, blocks)
            })
    }

    /// A light field like the engine's: each lamp (world cell, colour levels) one level less
    /// per cell of Manhattan distance, the largest per channel; sky 15 from world `y` 4 up.
    fn lit_field(lamps: &[([i32; 3], [u8; 3])]) -> impl Fn(BlockPos) -> Light + '_ {
        move |p: BlockPos| {
            let mut light = [0, 0, 0, if p.y >= 4 { 15 } else { 0 }];
            for &(at, color) in lamps {
                let distance = (p.x - at[0]).abs() + (p.y - at[1]).abs() + (p.z - at[2]).abs();
                let fall = u8::try_from(distance.min(15)).unwrap();
                for (channel, level) in light.iter_mut().zip(color) {
                    *channel = (*channel).max(level.saturating_sub(fall));
                }
            }
            light
        }
    }

    /// [`assert_same_surface`] with the light of `lamps` (ADR 0042).
    fn assert_same_lit_surface(
        chunk: ChunkPos,
        blocks: &[([i32; 3], BlockId)],
        lamps: &[([i32; 3], [u8; 3])],
    ) -> (ChunkMesh, ChunkMesh) {
        let padded = sample_blocks(chunk, blocks).with_light(chunk, lit_field(lamps));
        let (registry, appearances) = (registry(), appearances());
        let naive = mesh_naive(&padded, &registry, &appearances);
        let greedy = mesh_greedy(&padded, &registry, &appearances);
        assert_same_faces(
            &unit_faces(&greedy, &appearances),
            &unit_faces(&naive, &appearances),
        );
        assert!(quads(&greedy) <= quads(&naive));
        (naive, greedy)
    }

    /// ADR 0042: a corner's light is the average of the cells in front of it that light can
    /// be in; the corner cell behind two opaque sides is left out, as AO leaves it.
    #[test]
    fn a_corners_light_is_the_average_of_the_open_cells_in_front() {
        let lit = |p: BlockPos| {
            if [p.x, p.y, p.z] == [5, 6, 5] {
                [15, 0, 0, 0]
            } else {
                [0; 4]
            }
        };
        let top_of = |blocks: &[([i32; 3], BlockId)]| {
            let padded = sample_blocks(ORIGIN, blocks).with_light(ORIGIN, lit);
            let mesh = mesh_naive(&padded, &registry(), &appearances());
            (0..mesh.positions.len())
                .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
                .map(|i| (mesh.positions[i], mesh.light[i]))
                .collect::<Vec<_>>()
        };
        // Alone: each corner averages four open cells, one lit: 15 × 17 / 4, rounded.
        for (_, light) in top_of(&[([5, 5, 5], STONE)]) {
            assert_eq!(light, [64, 0, 0, 0]);
        }
        // Opaque cells beside the corner (4, 5): its cell behind them is left out, so the
        // front cell alone lights it.
        let walled = top_of(&[([5, 5, 5], STONE), ([4, 6, 5], STONE), ([5, 6, 4], STONE)]);
        let corner = walled
            .iter()
            .find(|(position, _)| position[0] == 5.0 && position[2] == 5.0)
            .unwrap();
        assert_eq!(corner.1, [255, 0, 0, 0]);
    }

    /// ADR 0042: flat ground under even light still merges into one quad per face.
    #[test]
    fn even_light_keeps_flat_ground_one_quad() {
        let ground: Vec<([i32; 3], BlockId)> = (0..32)
            .flat_map(|x| (0..32).map(move |z| ([x, 0, z], STONE)))
            .collect();
        let even = sample_blocks(ORIGIN, &ground).with_light(ORIGIN, |_| [3, 7, 11, 15]);
        let mesh = mesh_greedy(&even, &registry(), &appearances());
        let up = mesh
            .normals
            .iter()
            .filter(|n| **n == [0.0, 1.0, 0.0])
            .count();
        assert_eq!(up, 4, "one quad on top");
        assert!(mesh.light.iter().all(|light| *light == [51, 119, 187, 255]));
    }

    fn random_lamps() -> impl Strategy<Value = Vec<([i32; 3], [u8; 3])>> {
        prop::collection::vec(
            (
                (-4i32..36, -4i32..12, -4i32..36),
                (0u8..=15, 0u8..=15, 0u8..=15),
            )
                .prop_map(|((x, y, z), (r, g, b))| ([x, y, z], [r, g, b])),
            0..4,
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn random_boxes_draw_the_naive_surface((chunk, blocks) in random_box()) {
            assert_same_surface(chunk, &blocks);
        }

        /// ADR 0042: with coloured lamps and a sky, the greedy mesh draws exactly the naive
        /// one, light included (lamps placed in chunk-local cells of the origin chunk).
        #[test]
        fn random_lit_terrain_draws_the_naive_surface(
            (chunk, blocks) in random_terrain(),
            lamps in random_lamps(),
        ) {
            let origin = chunk.block(LocalPos::default());
            let lamps: Vec<([i32; 3], [u8; 3])> = lamps
                .into_iter()
                .map(|(at, color)| ([origin.x + at[0], origin.y + at[1], origin.z + at[2]], color))
                .collect();
            assert_same_lit_surface(chunk, &blocks, &lamps);
        }

        #[test]
        fn random_terrain_draws_the_naive_surface((chunk, blocks) in random_terrain()) {
            assert_same_surface(chunk, &blocks);
        }
    }

    /// How many quads each mesher makes of three fixed terrains: exact, so held like a golden
    /// (`reports/Performance regression tooling.md`, stage 1). A change is a change of the
    /// GPU's load per chunk (a merge rule lost multiplies the greedy quads): intended, with
    /// its reason in the commit, or a regression. `(terrain, naive quads, greedy quads)`.
    const MESH_SIZE_GOLDEN: &[(&str, usize, usize)] = &[
        // One grass top: the greedy mesher merges the whole layer.
        ("flat", 1024, 1),
        ("bumpy", 8704, 6592),
        // Every tunnel face has its own AO corners: nothing merges.
        ("tunnels", 18432, 18432),
        // Forests stage B3: branches on stone (stems tapering 6 to 4, limbs along x and z),
        // drawn as boxes, never merged: a straight segment is one box through its cell (its
        // four sides), the stone merges into one quad.
        ("branches", 3152, 2129),
    ];

    #[test]
    fn mesh_sizes_are_pinned() {
        let (registry, appearances) = (registry(), appearances());
        // Heights 8 to 23 from a fixed column hash: steps, side faces, AO strips.
        let bumpy_height = |x: i32, z: i32| {
            let h = (x.wrapping_mul(73_856_093) ^ z.wrapping_mul(19_349_663)).rem_euclid(16);
            8 + h
        };
        // A stem every 8 blocks on stone, tapering from 6 to 4, a limb along +x at y 14 and
        // one along -z at y 12, each thinning to 1.
        let branches = |p: BlockPos| {
            let (cx, cz) = (p.x.rem_euclid(8), p.z.rem_euclid(8));
            let taper = |from: i32| u16::try_from(from).unwrap_or(1);
            if p.y < 8 {
                STONE
            } else if cx == 3 && cz == 3 && p.y < 16 {
                coral(taper(6 - (p.y - 8) / 3))
            } else if p.y == 14 && cz == 3 && (4..7).contains(&cx) {
                coral(taper(7 - cx))
            } else if p.y == 12 && cx == 3 && (0..3).contains(&cz) {
                coral(taper(cz + 1))
            } else {
                BlockId::AIR
            }
        };
        let terrains: [(&str, Box<dyn Fn(BlockPos) -> BlockId>); 4] = [
            (
                "flat",
                Box::new(|p: BlockPos| match p.y {
                    ..15 => STONE,
                    15 => GRASS,
                    _ => BlockId::AIR,
                }),
            ),
            (
                "bumpy",
                Box::new(move |p: BlockPos| {
                    let top = bumpy_height(p.x, p.z);
                    if p.y < top {
                        STONE
                    } else if p.y == top {
                        GRASS
                    } else {
                        BlockId::AIR
                    }
                }),
            ),
            (
                "tunnels",
                Box::new(|p: BlockPos| {
                    let open = [p.x, p.y, p.z]
                        .iter()
                        .filter(|c| c.rem_euclid(4) == 0)
                        .count();
                    if open >= 2 { BlockId::AIR } else { STONE }
                }),
            ),
            ("branches", Box::new(branches)),
        ];
        let measured: Vec<(&str, usize, usize)> = terrains
            .iter()
            .map(|(name, block)| {
                let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), block);
                let naive = mesh_naive(&padded, &registry, &appearances);
                let greedy = mesh_greedy(&padded, &registry, &appearances);
                (*name, quads(&naive), quads(&greedy))
            })
            .collect();
        for row in &measured {
            println!("{row:?}");
        }
        assert_eq!(
            measured, MESH_SIZE_GOLDEN,
            "the mesh sizes changed: see the printed table"
        );
    }
}
