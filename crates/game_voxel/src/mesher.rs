//! Chunk meshers, with 0fps per-vertex ambient occlusion and per-face texture coordinates
//! (ADR 0022).
//!
//! [`mesh_naive`] emits one quad per visible block face: it is the reference implementation.
//! [`mesh_greedy`] (`mesher/greedy.rs`) draws the same visible surface with merged quads,
//! checked against it face by face (`mesher/unit_faces.rs`). Output is plain vertex arrays;
//! `game_client` turns them into a Bevy `Mesh`.

mod cost;
#[cfg(test)]
mod fixtures;
mod fluid;
#[cfg(test)]
mod fluid_tests;
mod greedy;
#[cfg(test)]
mod join_tests;
mod moving;
#[cfg(test)]
mod moving_tests;
#[cfg(test)]
mod offset_tests;
mod surface;
pub use cost::most_box_faces;
pub use surface::{SurfaceSlice, mesh_surface_tile};
#[cfg(test)]
mod unit_faces;

pub use greedy::mesh_greedy;
pub use moving::MovingCell;

use std::borrow::Borrow;

use crate::Cell;
use crate::appearance::{Away, BlockAppearance, BlockAppearances, FaceFlags, FaceTexture, Moved};
use crate::chunk::storage::{BlockId, ChunkStorage};
use crate::light::{ChunkCells, Light, LightHood, MAX_LIGHT_LEVEL};
use crate::registry::{BlockFlags, BlockRegistry};
use crate::shape::ShapeVariant;
use crate::spatial::coords::{BlockPos, ChunkPos, LocalPos};
use crate::spatial::raycast::Face;
use crate::tiles::{JoinedSides, Joins, SIDE_STEPS, Tiled};

/// Edge of the padded sample: the chunk plus one block of each neighbour.
const PADDED: i32 = 34;

/// A chunk and its 26 neighbours: what [`PaddedChunk::from_neighbourhood`] reads. `C` is how
/// each chunk is held: shared (`Arc<ChunkStorage>`, a snapshot the world keeps unchanged by
/// copying a chunk on edit), so a mesh task can sample it off the main thread (34³ block
/// reads per chunk are too slow to do there) for the cost of 27 reference counts; owned
/// (`ChunkStorage`, the default); or borrowed (`&ChunkStorage`) by work that ends before the
/// world changes, such as a scoped task. A missing neighbour reads as air.
pub struct Neighbourhood<C = ChunkStorage> {
    center: ChunkPos,
    /// In the order of [`ChunkPos::neighbourhood`] of `center`.
    chunks: [Option<C>; 27],
}

impl<C: Borrow<ChunkStorage>> Neighbourhood<C> {
    /// Takes `center` and its 26 neighbours from `chunk_at`, called in
    /// [`ChunkPos::neighbourhood`] order.
    pub fn collect(center: ChunkPos, chunk_at: impl FnMut(ChunkPos) -> Option<C>) -> Self {
        Self {
            center,
            chunks: center.neighbourhood().map(chunk_at),
        }
    }

    /// The chunk the neighbourhood is centred on.
    pub fn center(&self) -> ChunkPos {
        self.center
    }

    /// Chunk `pos` of the neighbourhood, if held.
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkStorage> {
        let index = self.center.neighbourhood_index(pos)?;
        self.chunks
            .get(index)
            .and_then(Option::as_ref)
            .map(<C as Borrow<ChunkStorage>>::borrow)
    }

    /// The same chunks, borrowed: what [`PaddedChunk::from_neighbourhood`] takes.
    pub fn borrowed(&self) -> Neighbourhood<&ChunkStorage> {
        Neighbourhood {
            center: self.center,
            chunks: self
                .chunks
                .each_ref()
                .map(|chunk| chunk.as_ref().map(<C as Borrow<ChunkStorage>>::borrow)),
        }
    }

    /// Block at `pos`; air outside the 27 chunks or in a missing one.
    pub fn block(&self, pos: BlockPos) -> BlockId {
        let (chunk, local) = pos.split();
        let Some(index) = self.center.neighbourhood_index(chunk) else {
            return BlockId::AIR;
        };
        self.chunks
            .get(index)
            .and_then(Option::as_ref)
            .map_or(BlockId::AIR, |c| {
                <C as Borrow<ChunkStorage>>::borrow(c).get(local)
            })
    }
}

/// A cell drawn otherwise than its chunk has it ([`PaddedChunk::showing`]): all that a mesh
/// reads of a cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ShownCell {
    pub pos: BlockPos,
    pub cell: Cell,
    /// Air for none.
    pub fluid: BlockId,
    pub light: Light,
}

/// A chunk plus a one-block border from its 26 neighbours (faces, edges, corners),
/// enough for face culling and AO at the chunk borders.
#[derive(PartialEq, Eq)]
pub struct PaddedChunk {
    /// The chunk's lowest corner in the world: only the looks that stand by their position ask
    /// for it.
    origin: BlockPos,
    blocks: Vec<BlockId>,
    /// The second parts of the same cells (step M6b, ADR 0036 amendment: mixed cells),
    /// in the same order; empty when none of the 27 chunks has a second layer (the rule: no
    /// cost for a world without mixed cells).
    seconds: Vec<BlockId>,
    /// The fluids of the same cells (ADR 0047), in the same order; empty when none of the 27
    /// chunks has a fluid layer.
    fluids: Vec<BlockId>,
    /// The light of the same cells (ADR 0042), in the same order; empty: every cell fully lit
    /// (no light given, what every mesh was before light).
    light: Vec<Light>,
}

impl PaddedChunk {
    /// Samples `chunk` and its border through `block_at`. Only mesh once every neighbour
    /// is loaded, or border faces appear then vanish when the neighbour arrives.
    #[must_use]
    pub fn sample(chunk: ChunkPos, mut block_at: impl FnMut(BlockPos) -> BlockId) -> Self {
        let origin = chunk.block(LocalPos::default());
        let mut blocks = Vec::with_capacity((PADDED * PADDED * PADDED) as usize);
        // Same order as `index`: x fastest, then z, then y.
        for y in -1..PADDED - 1 {
            for z in -1..PADDED - 1 {
                for x in -1..PADDED - 1 {
                    blocks.push(block_at(BlockPos::new(
                        origin.x + x,
                        origin.y + y,
                        origin.z + z,
                    )));
                }
            }
        }
        Self {
            origin,
            blocks,
            seconds: Vec::new(),
            fluids: Vec::new(),
            light: Vec::new(),
        }
    }

    /// Adds the light of every cell of the sample (ADR 0042), read through `light_at` in the
    /// sample's order.
    #[must_use]
    pub fn with_light(
        mut self,
        chunk: ChunkPos,
        mut light_at: impl FnMut(BlockPos) -> Light,
    ) -> Self {
        let origin = chunk.block(LocalPos::default());
        let mut light = Vec::with_capacity(self.blocks.len());
        for y in -1..PADDED - 1 {
            for z in -1..PADDED - 1 {
                for x in -1..PADDED - 1 {
                    light.push(light_at(BlockPos::new(
                        origin.x + x,
                        origin.y + y,
                        origin.z + z,
                    )));
                }
            }
        }
        self.light = light;
        self
    }

    /// Adds the light of every cell of the sample from the 27 chunks'. Not generic, unlike
    /// [`Self::with_light`], for the reason [`Self::from_neighbourhood`] gives: 39,304 cells that a
    /// development build would write unoptimised in the client (audit A63).
    #[must_use]
    pub fn with_light_hood(mut self, hood: &LightHood) -> Self {
        self.light = hood.sample();
        self
    }

    /// The one light every cell `opaque` leaves out has, when they all have the same (no light
    /// sampled: full light), else `None`: a face's corners then all take it, without reading
    /// or averaging a cell (the corners read only such cells).
    pub(crate) fn uniform_light(&self, opaque: impl Fn([i32; 3]) -> bool) -> Option<Light> {
        if self.light.is_empty() {
            return Some([MAX_LIGHT_LEVEL; 4]);
        }
        let mut first = None;
        for y in -1..=32 {
            for z in -1..=32 {
                for x in -1..=32 {
                    let p = [x, y, z];
                    if opaque(p) {
                        continue;
                    }
                    let light = self.light(p);
                    match first {
                        None => first = Some(light),
                        Some(seen) if seen != light => return None,
                        Some(_) => {}
                    }
                }
            }
        }
        Some(first.unwrap_or([MAX_LIGHT_LEVEL; 4]))
    }

    /// The light of the cell at chunk-local `p` (each coordinate in `-1..=32`): full when the
    /// sample has none.
    fn light(&self, p: [i32; 3]) -> Light {
        let [x, y, z] = p.map(|c| c + 1);
        let index = (x + z * PADDED + y * PADDED * PADDED) as usize;
        self.light
            .get(index)
            .copied()
            .unwrap_or([MAX_LIGHT_LEVEL; 4])
    }

    /// Adds the second layers of the 27 chunks (`layers`: a chunk without one is missing),
    /// sampled like the blocks; nothing when no chunk has one.
    #[must_use]
    pub fn with_seconds(mut self, layers: &Neighbourhood<&ChunkStorage>) -> Self {
        if layers.chunks.iter().any(Option::is_some) {
            self.seconds = Self::sample(layers.center, |p| layers.block(p)).blocks;
        }
        self
    }

    /// Adds the fluid layers of the 27 chunks (`layers`: a dry chunk's is missing), sampled like
    /// the blocks; nothing when no chunk has one.
    #[must_use]
    pub fn with_fluids(mut self, layers: &Neighbourhood<&ChunkStorage>) -> Self {
        if layers.chunks.iter().any(Option::is_some) {
            self.fluids = Self::sample(layers.center, |p| layers.block(p)).blocks;
        }
        self
    }

    /// Has each of `cells` drawn as it says, not as `chunk` or its neighbours have it; one past
    /// the sample's border is passed over. The last thing told to a sample: its layers and its
    /// light would write over it.
    #[must_use]
    pub fn showing(mut self, chunk: ChunkPos, cells: &[ShownCell]) -> Self {
        let origin = chunk.block(LocalPos::default());
        let size = self.blocks.len();
        for shown in cells {
            let [x, y, z] = [
                shown.pos.x - origin.x + 1,
                shown.pos.y - origin.y + 1,
                shown.pos.z - origin.z + 1,
            ];
            if [x, y, z].iter().any(|c| !(0..PADDED).contains(c)) {
                continue;
            }
            let index = (x + z * PADDED + y * PADDED * PADDED) as usize;
            for (layer, block) in [
                (&mut self.blocks, shown.cell.first),
                (&mut self.seconds, shown.cell.second),
                (&mut self.fluids, shown.fluid),
            ] {
                // A layer the 27 chunks do without is empty.
                if layer.is_empty() && block != BlockId::AIR {
                    layer.resize(size, BlockId::AIR);
                }
                if let Some(cell) = layer.get_mut(index) {
                    *cell = block;
                }
            }
            if let Some(light) = self.light.get_mut(index) {
                *light = shown.light;
            }
        }
        self
    }

    /// The fluid at chunk-local `p` (each coordinate in `-1..=32`), air for none.
    fn fluid(&self, p: [i32; 3]) -> BlockId {
        let [x, y, z] = p.map(|c| c + 1);
        let index = (x + z * PADDED + y * PADDED * PADDED) as usize;
        self.fluids.get(index).copied().unwrap_or(BlockId::AIR)
    }

    /// The fluids of the three cells along x around chunk-local `p`, the middle one in the chunk;
    /// empty when the sample has none.
    fn fluids_across(&self, p: [i32; 3]) -> &[BlockId] {
        let [x, y, z] = p.map(|c| c + 1);
        let index = (x + z * PADDED + y * PADDED * PADDED) as usize;
        self.fluids.get(index - 1..index + 2).unwrap_or_default()
    }

    /// The cell at chunk-local `p` (each coordinate in `-1..=32`): its block and second part.
    fn cell(&self, p: [i32; 3]) -> Cell {
        let [x, y, z] = p.map(|c| c + 1);
        let index = (x + z * PADDED + y * PADDED * PADDED) as usize;
        Cell {
            first: self.blocks[index],
            second: self.seconds.get(index).copied().unwrap_or(BlockId::AIR),
        }
    }

    /// Samples the centre chunk of `hood` and its border. Not generic, unlike [`Self::sample`]
    /// with a closure, so this loop compiles at `game_voxel`'s optimisation level whatever the
    /// caller's (generic code is compiled in the crate that instantiates it, and the dev
    /// profile optimises `game_voxel` only).
    pub fn from_neighbourhood(hood: &Neighbourhood<&ChunkStorage>) -> Self {
        Self::sample(hood.center, |p| hood.block(p))
    }

    /// This sample, its cell (0, 0, 0) standing at `origin` in the world for the looks that
    /// stand by their position: blocks meshed apart from their chunk keep the look they had.
    #[must_use]
    pub fn standing_at(mut self, origin: BlockPos) -> Self {
        self.origin = origin;
        self
    }

    /// The world position of the cell at chunk-local `p`. Wrapping: a chunk at the end of the
    /// `i32` range (a hostile position) draws, whatever its looks.
    fn block_pos(&self, p: [i32; 3]) -> BlockPos {
        BlockPos::new(
            self.origin.x.wrapping_add(p[0]),
            self.origin.y.wrapping_add(p[1]),
            self.origin.z.wrapping_add(p[2]),
        )
    }

    /// `p` is chunk-local, each coordinate in `-1..=32`.
    fn get(&self, p: [i32; 3]) -> BlockId {
        let [x, y, z] = p.map(|c| c + 1);
        self.blocks[(x + z * PADDED + y * PADDED * PADDED) as usize]
    }
}

/// Vertex arrays of a chunk mesh, positions relative to the chunk origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates in blocks (`0..1` on a naive quad, `0..w` × `0..h` on a greedy
    /// quad of w × h cells, tiled by a `Repeat` sampler). `u` goes right and `v` down on the texture as seen from
    /// outside the face; on side faces `v` points down the world, so textures stand upright.
    /// Never rotated, even on a face flagged [`FaceFlags::RANDOM_ROTATION`]: the shader turns
    /// those per block cell, so a rotated face's vertices only differ from an unrotated one's
    /// by that flag.
    pub uvs: Vec<[f32; 2]>,
    /// Per-vertex ambient occlusion: 0 = fully occluded .. 3 = open.
    pub ao: Vec<u8>,
    /// Per-vertex light (ADR 0042): red, green, blue block light and sky light, each 0 (dark)
    /// to 255 (level 15), the average of the cells in front of the corner (smooth light).
    pub light: Vec<[u8; 4]>,
    /// Block of the vertex's face, for the client's tint lookup. On a greedy quad, the block of
    /// its first cell: every cell of a quad has the same layer, flags and tint, so any of them
    /// gives the same vertex data.
    pub blocks: Vec<BlockId>,
    /// Texture layer and flags of the vertex's face (the same for the 4 vertices of a quad),
    /// with [`FaceFlags::RANDOM_ROTATION`] added on the faces listed in the block's
    /// [`BlockAppearance::random_rotation`].
    ///
    /// [`BlockAppearance::random_rotation`]: crate::BlockAppearance::random_rotation
    pub textures: Vec<FaceTexture>,
    pub indices: Vec<u32>,
    /// The quads drawn away from their positions (a look with an [`Offset`](crate::Offset), or
    /// turned by less than a quarter turn): each one's number, in order, and how. Their
    /// positions, normals and UVs stay those of the look in its place, so that its texture goes
    /// with it; a quad with none is where its positions say.
    pub moved: Vec<(u32, Away)>,
    /// The cells whose look has moving parts (ADR 0059), in their order in the chunk: no quad
    /// here is one of a moving part's.
    pub moving: Vec<MovingCell>,
}

impl ChunkMesh {
    /// Whether it has no quad: moving parts are not among them.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The mesh's quads sorted by how they are drawn, each whole and in order, its indices
    /// renumbered. Both meshers emit every quad as 4 vertices and 6 indices in order, each quad
    /// of one block (a greedy quad merges one look and one bucket only), so a quad goes where
    /// its first vertex's block draws: a fluid whose look is translucent (ADR 0047) and a block
    /// whose look is (ADR 0022) to `translucent`, a cutout block (ADR 0022 stage D) to `cutout`,
    /// any other to `opaque`. The cells with moving parts go apart.
    #[must_use]
    pub fn split_buckets(
        mut self,
        registry: &BlockRegistry,
        appearances: &BlockAppearances,
    ) -> ChunkBuckets {
        let moving = std::mem::take(&mut self.moving);
        let is_fluid = |block: BlockId| registry.is(block, BlockFlags::LIQUID);
        let bucket = |block: BlockId| {
            let blended = if is_fluid(block) {
                appearances.fluid(block).translucent
            } else {
                appearances.is_translucent(block)
            };
            if blended {
                2
            } else {
                usize::from(registry.is(block, BlockFlags::CUTOUT))
            }
        };
        if self.blocks.iter().all(|&block| bucket(block) == 0) {
            return ChunkBuckets {
                opaque: self,
                moving,
                ..ChunkBuckets::default()
            };
        }
        let mut quads: [Vec<usize>; 3] = Default::default();
        for quad in 0..self.indices.len() / 6 {
            if let Some(&block) = self.blocks.get(quad * 4) {
                quads[bucket(block)].push(quad);
            }
        }
        let [opaque, cutout, translucent] = quads;
        ChunkBuckets {
            opaque: self.take_quads(&opaque),
            cutout: self.take_quads(&cutout),
            translucent: self.take_quads(&translucent).blended(is_fluid),
            moving,
        }
    }

    /// This mesh with its quads in the order blended ones are drawn in, which is their indices':
    /// the renderer never sorts them. Only fronts are drawn, so a quad of a block `seen_from_both`
    /// sides (a fluid, whose surface is seen from below) has its indices a second time, wound the
    /// other way: over the same vertices, lit as its front, in its own place in the order. A
    /// block's back faces stay hidden, or a cube would show its far sides through its near ones.
    fn blended(mut self, seen_from_both: impl Fn(BlockId) -> bool) -> Self {
        let quads = self.indices.as_chunks::<6>().0;
        let mut drawn: Vec<((u8, f32), [u32; 6])> = Vec::with_capacity(quads.len());
        for (quad, &[a, b, c, d, e, f]) in quads.iter().enumerate() {
            drawn.push((self.blend_order(quad, false), [a, b, c, d, e, f]));
            if self
                .blocks
                .get(quad * 4)
                .copied()
                .is_some_and(&seen_from_both)
            {
                drawn.push((self.blend_order(quad, true), [a, c, b, d, f, e]));
            }
        }
        drawn.sort_by(|((side, plane), _), ((other_side, other_plane), _)| {
            side.cmp(other_side).then(plane.total_cmp(other_plane))
        });
        self.indices = drawn.into_iter().flat_map(|(_, indices)| indices).collect();
        self
    }

    /// Where quad `quad`, or its other side when seen from `behind`, comes among blended ones:
    /// among those facing one way, the farther along the way they face the later, so whoever sees
    /// them sees the nearer drawn over the farther; bottoms, then sides, then tops, a surface
    /// being mostly looked at from above.
    fn blend_order(&self, quad: usize, behind: bool) -> (u8, f32) {
        let first = quad * 4;
        let mut normal = self.normals.get(first).copied().unwrap_or_default();
        if behind {
            normal = normal.map(|along| -along);
        }
        let position = self.positions.get(first).copied().unwrap_or_default();
        let side = if normal[1] < 0.0 {
            0
        } else if normal[1] > 0.0 {
            5
        } else {
            1 + u8::from(normal[0] > 0.0)
                + 2 * u8::from(normal[2] != 0.0)
                + u8::from(normal[2] > 0.0)
        };
        let plane = normal.iter().zip(position).map(|(n, p)| n * p).sum();
        (side, plane)
    }

    /// The mesh of the quads numbered `quads`, in that order.
    fn take_quads(&self, quads: &[usize]) -> Self {
        fn vertices<T: Copy>(from: &[T], quads: &[usize]) -> Vec<T> {
            quads
                .iter()
                .filter_map(|quad| from.get(quad * 4..quad * 4 + 4))
                .flatten()
                .copied()
                .collect()
        }
        let indices = quads
            .iter()
            .enumerate()
            .filter_map(|(new, quad)| Some((new, quad, self.indices.get(quad * 6..quad * 6 + 6)?)))
            .flat_map(|(new, quad, indices)| {
                // Fewer than 2^32 vertices per chunk (at most 6 faces × 4 × 32768, twice).
                let (from, to) = ((quad * 4) as u32, (new * 4) as u32);
                indices
                    .iter()
                    .map(move |index| index.wrapping_sub(from) + to)
            })
            .collect();
        let moved = if self.moved.is_empty() {
            Vec::new()
        } else {
            quads
                .iter()
                .enumerate()
                .filter_map(|(new, &quad)| {
                    let quad = quad as u32;
                    let at = self.moved.binary_search_by_key(&quad, |&(of, _)| of).ok()?;
                    Some((new as u32, self.moved.get(at)?.1))
                })
                .collect()
        };
        Self {
            positions: vertices(&self.positions, quads),
            normals: vertices(&self.normals, quads),
            uvs: vertices(&self.uvs, quads),
            ao: vertices(&self.ao, quads),
            light: vertices(&self.light, quads),
            blocks: vertices(&self.blocks, quads),
            textures: vertices(&self.textures, quads),
            indices,
            moved,
            moving: Vec::new(),
        }
    }
}

/// A chunk's mesh by render bucket ([`ChunkMesh::split_buckets`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkBuckets {
    pub opaque: ChunkMesh,
    /// Faces with holes (alpha-tested).
    pub cutout: ChunkMesh,
    /// Blended faces, in the order they are drawn in: a fluid's has its indices twice, once for
    /// each side.
    pub translucent: ChunkMesh,
    /// The cells whose look has moving parts: each part's boxes go to the bucket they say.
    pub moving: Vec<MovingCell>,
}

/// One face direction. The outward normal comes from `face`; `u × v = normal` so quads wind
/// counter-clockwise seen from outside (Bevy's front face; right-handed, Y up), and
/// `tex_u × tex_v = -normal` so the texture is not mirrored seen from outside (image `x`
/// right, image `y` down). Side faces have `tex_v` = down: textures stand upright.
struct FaceAxes {
    face: Face,
    u: [i32; 3],
    v: [i32; 3],
    tex_u: [i32; 3],
    tex_v: [i32; 3],
}

const FACES: [FaceAxes; 6] = [
    FaceAxes {
        face: Face::PosX,
        u: [0, 1, 0],
        v: [0, 0, 1],
        tex_u: [0, 0, -1],
        tex_v: [0, -1, 0],
    },
    FaceAxes {
        face: Face::NegX,
        u: [0, 0, 1],
        v: [0, 1, 0],
        tex_u: [0, 0, 1],
        tex_v: [0, -1, 0],
    },
    // Seen from above, image right is east (+X) and image top is north (-Z), as on a map.
    FaceAxes {
        face: Face::PosY,
        u: [0, 0, 1],
        v: [1, 0, 0],
        tex_u: [1, 0, 0],
        tex_v: [0, 0, 1],
    },
    FaceAxes {
        face: Face::NegY,
        u: [1, 0, 0],
        v: [0, 0, 1],
        tex_u: [1, 0, 0],
        tex_v: [0, 0, -1],
    },
    FaceAxes {
        face: Face::PosZ,
        u: [1, 0, 0],
        v: [0, 1, 0],
        tex_u: [1, 0, 0],
        tex_v: [0, -1, 0],
    },
    FaceAxes {
        face: Face::NegZ,
        u: [0, 1, 0],
        v: [1, 0, 0],
        tex_u: [-1, 0, 0],
        tex_v: [0, -1, 0],
    },
];

/// The directions of `face`'s texture in the world, as the faces they point to: (image right,
/// image down), as the mesher draws it (step B3-5c: an oriented block's appearance turns its
/// faces' images with the same turn as its shapes, `game_content`'s `oriented`).
#[must_use]
pub fn texture_axes(face: Face) -> (Face, Face) {
    let axes = FACES
        .iter()
        .find(|axes| axes.face == face)
        .map_or(([1, 0, 0], [0, -1, 0]), |axes| (axes.tex_u, axes.tex_v));
    (direction_face(axes.0), direction_face(axes.1))
}

/// The face whose outward normal is the unit vector `direction`.
fn direction_face(direction: [i32; 3]) -> Face {
    let axis = direction.iter().position(|&c| c != 0).unwrap_or(0);
    crate::shape::axis_face(axis, direction.get(axis).is_some_and(|&c| c > 0))
}

fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [i32; 3], s: i32) -> [i32; 3] {
    a.map(|c| c * s)
}

fn dot(a: [i32; 3], b: [i32; 3]) -> i32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Texture coordinate along the unit `axis` of a corner at `offset` (each coordinate 0 or 1)
/// from the block's minimum corner: 0 where the axis enters the block, 1 where it leaves.
fn tex_coord(offset: [i32; 3], axis: [i32; 3]) -> f32 {
    // A negative axis enters at the block's far side: shift -1..0 to 0..1.
    let start = i32::from(axis.iter().sum::<i32>() < 0);
    (dot(offset, axis) + start) as f32
}

/// 0fps vertex AO from the three blocks touching the vertex in the layer in front of the face.
fn vertex_ao(side1: bool, side2: bool, corner: bool) -> u8 {
    if side1 && side2 {
        0
    } else {
        3 - u8::from(side1) - u8::from(side2) - u8::from(corner)
    }
}

/// AO of the corners c0..c3 (base, base+u, base+u+v, base+v) of the unit face of `axes`
/// whose front cell (the cell it looks into) is `front`; `opaque` says which cells darken it.
#[cfg(test)]
fn corner_aos(axes: &FaceAxes, front: [i32; 3], opaque: impl Fn([i32; 3]) -> bool) -> [u8; 4] {
    let ao = |su: i32, sv: i32| {
        let (du, dv) = (scale(axes.u, su), scale(axes.v, sv));
        vertex_ao(
            opaque(add(front, du)),
            opaque(add(front, dv)),
            opaque(add(front, add(du, dv))),
        )
    };
    [ao(-1, -1), ao(1, -1), ao(1, 1), ao(-1, 1)]
}

/// The smooth light of the corners c0..c3 of the unit face of `axes` whose front cell is
/// `front` (ADR 0042): each the average of the cells in front of the corner that light can be
/// in, as AO reads them: the front cell, each side cell not `opaque`, and the corner cell when
/// it is not opaque and not hidden behind two opaque sides. Each channel scaled to 0..=255.
#[cfg(test)]
fn corner_lights(
    axes: &FaceAxes,
    front: [i32; 3],
    opaque: impl Fn([i32; 3]) -> bool,
    padded: &PaddedChunk,
) -> [[u8; 4]; 4] {
    let at = |su: i32, sv: i32| {
        let (du, dv) = (scale(axes.u, su), scale(axes.v, sv));
        let (side1, side2, corner) = (add(front, du), add(front, dv), add(front, add(du, dv)));
        let (closed1, closed2) = (opaque(side1), opaque(side2));
        let cells = [
            Some(front),
            (!closed1).then_some(side1),
            (!closed2).then_some(side2),
            (!(closed1 && closed2) && !opaque(corner)).then_some(corner),
        ];
        average_light(cells.into_iter().flatten().map(|cell| padded.light(cell)))
    };
    [at(-1, -1), at(1, -1), at(1, 1), at(-1, 1)]
}

/// [`corner_aos`] and [`corner_lights`] at once, equal to them for every input (tested): the
/// eight cells around `front` in the face's plane are tested for opacity once each, and each
/// of the nine cells' light is read at most once (L4b-1's light per corner made the greedy
/// mesher 74 % slower: two passes repeated the same lookups for every face).
///
/// `uniform`: the light every non-opaque cell of the sample has, when known
/// ([`PaddedChunk::uniform_light`]): every corner's average is then that light, scaled.
fn corner_shading(
    axes: &FaceAxes,
    front: [i32; 3],
    opaque: impl Fn([i32; 3]) -> bool,
    padded: &PaddedChunk,
    uniform: Option<Light>,
) -> ([u8; 4], [[u8; 4]; 4]) {
    let cell = |su: i32, sv: i32| add(front, add(scale(axes.u, su), scale(axes.v, sv)));
    // Index 0 is -1 along the axis, 1 is +1.
    let side_u = [opaque(cell(-1, 0)), opaque(cell(1, 0))];
    let side_v = [opaque(cell(0, -1)), opaque(cell(0, 1))];
    let front_light = padded.light(front);
    let mut light_u: [Option<Light>; 2] = [None; 2];
    let mut light_v: [Option<Light>; 2] = [None; 2];
    let mut corner = |su: i32, sv: i32| {
        let (iu, iv) = (usize::from(su > 0), usize::from(sv > 0));
        let (closed1, closed2) = (side_u[iu], side_v[iv]);
        let diagonal = cell(su, sv);
        let closed_diagonal = opaque(diagonal);
        let ao = vertex_ao(closed1, closed2, closed_diagonal);
        let (mut sum, mut count) = (front_light.map(u32::from), 1_u32);
        let mut add_light = |light: Light| {
            for (total, level) in sum.iter_mut().zip(light) {
                *total += u32::from(level);
            }
            count += 1;
        };
        if !closed1 {
            add_light(*light_u[iu].get_or_insert_with(|| padded.light(cell(su, 0))));
        }
        if !closed2 {
            add_light(*light_v[iv].get_or_insert_with(|| padded.light(cell(0, sv))));
        }
        if !(closed1 && closed2) && !closed_diagonal {
            add_light(padded.light(diagonal));
        }
        (ao, average_sum(sum, count))
    };
    if let Some(light) = uniform {
        // The average of equal values, as `average_sum` computes it.
        let light = light.map(|level| (u32::from(level) * 17) as u8);
        let ao = |su: i32, sv: i32| {
            let (iu, iv) = (usize::from(su > 0), usize::from(sv > 0));
            vertex_ao(side_u[iu], side_v[iv], opaque(cell(su, sv)))
        };
        return ([ao(-1, -1), ao(1, -1), ao(1, 1), ao(-1, 1)], [light; 4]);
    }
    let corners = [corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)];
    (corners.map(|(ao, _)| ao), corners.map(|(_, light)| light))
}

/// `sum` (each channel's total over `count` cells, 1 to 4) as [`average_light`] scales and
/// rounds it; the divisor is matched so each division is by a constant.
fn average_sum(sum: [u32; 4], count: u32) -> [u8; 4] {
    let scaled = |total: u32| total * 17;
    // At most 15 × 17 = 255 after the division.
    sum.map(|total| {
        (match count {
            1 => scaled(total),
            2 => scaled(total).div_ceil(2),
            3 => (scaled(total) + 1) / 3,
            _ => (scaled(total) + 2) / 4,
        }) as u8
    })
}

/// The average of `cells`' light, each channel scaled from 0..=15 to 0..=255 (17 a level),
/// rounded half up; full light for no cell.
#[cfg(test)]
fn average_light(cells: impl Iterator<Item = Light>) -> [u8; 4] {
    let (mut sum, mut count) = ([0_u32; 4], 0_u32);
    for light in cells {
        for (total, level) in sum.iter_mut().zip(light) {
            *total += u32::from(level);
        }
        count += 1;
    }
    if count == 0 {
        return [u8::MAX; 4];
    }
    // At most 15 × 17 = 255 after the division.
    sum.map(|total| ((total * 17 + count / 2) / count) as u8)
}

/// One cell's light as a vertex's, each channel scaled to 0..=255.
fn vertex_light(light: Light) -> [u8; 4] {
    light.map(|level| level.min(MAX_LIGHT_LEVEL) * 17)
}

/// Texture of `face` of a block drawn as `appearance`, with [`FaceFlags::RANDOM_ROTATION`]
/// added when the face is listed in its `random_rotation`.
fn face_texture(appearance: &BlockAppearance, face: Face) -> FaceTexture {
    let mut texture = appearance.face(face);
    if appearance.random_rotation[face as usize] {
        texture.flags = texture.flags.union(FaceFlags::RANDOM_ROTATION);
    }
    texture
}

/// `texture`, the face `axes` of `block` at chunk-local cell `p`, as the tile the cells around
/// it in its plane choose (ADR 0022 stage C). Those cells lie in the padded sample, as do the
/// ones in front of them.
#[inline]
fn joined_texture(
    texture: FaceTexture,
    axes: &FaceAxes,
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    p: [i32; 3],
    block: BlockId,
) -> FaceTexture {
    match (appearances.tiled(texture.layer), appearances.joins(block)) {
        (Some(tiled), Some(joins)) => {
            tile_texture(texture, tiled, joins, axes, padded, registry, p)
        }
        _ => texture,
    }
}

/// [`joined_texture`] of a texture that has tiles.
fn tile_texture(
    mut texture: FaceTexture,
    tiled: Tiled,
    joins: &Joins,
    axes: &FaceAxes,
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    p: [i32; 3],
) -> FaceTexture {
    let normal = axes.face.offset();
    let joined = |(right, down): (i32, i32)| {
        let beside = add(add(p, scale(axes.tex_u, right)), scale(axes.tex_v, down));
        let cell = padded.cell(beside);
        !cell.is_mixed()
            && joins.joins(cell.first)
            && (joins.under_covers
                || hidden_faces(registry, padded, add(beside, normal))
                    & (1 << axes.face.opposite() as u8)
                    == 0)
    };
    // The shader turns the image clockwise by the face's quarter turns: what the image shows
    // on its top is then drawn on the face's right, one place further among the four.
    let turns = usize::from(texture.flags.quarter_turns());
    let looks_at = tiled.method.looks_at();
    let mut sides = 0;
    for bit in 0..SIDE_STEPS.len() {
        let on_face = (bit & !3) | ((bit + turns) & 3);
        if looks_at >> bit & 1 != 0 && joined(SIDE_STEPS[on_face]) {
            sides |= 1 << bit;
        }
    }
    texture.layer = tiled.first + tiled.method.tile(JoinedSides(sides));
    texture
}

/// Whether the face of cube `block` looking along `normal` from chunk-local cell `p` is not
/// drawn because it lies against a cube it joins, its `joins` asking for no inner face. The
/// other cube's own joins decide its face.
#[inline]
pub(super) fn hidden_by_a_join(
    registry: &BlockRegistry,
    padded: &PaddedChunk,
    appearances: &BlockAppearances,
    p: [i32; 3],
    normal: [i32; 3],
    block: BlockId,
) -> bool {
    covered_by_a_join(
        registry,
        padded,
        appearances,
        p,
        normal,
        block,
        &crate::Box16::FULL,
    )
}

/// The same for the face along `normal` of `one`, a box of `block` that reaches its cell's side
/// there: hidden when a box of the joined block in front touches all of it. Never by a block whose
/// shape or place this does not read (one its neighbours shape, one drawn beside its place).
fn covered_by_a_join(
    registry: &BlockRegistry,
    padded: &PaddedChunk,
    appearances: &BlockAppearances,
    p: [i32; 3],
    normal: [i32; 3],
    block: BlockId,
    one: &crate::Box16,
) -> bool {
    let Some(joins) = appearances.joins(block).filter(|joins| !joins.inner_faces) else {
        return false;
    };
    let front = padded.cell(add(p, normal));
    if front.is_mixed() || !joins.joins(front.first) {
        return false;
    }
    // Its shape is not drawn, only its moving parts are.
    if appearances.moving().is_alone(front.first) {
        return false;
    }
    // The hole would be seen through the one in front.
    if appearances.is_translucent(front.first) && !appearances.is_translucent(block) {
        return false;
    }
    let shape = registry.selection(front.first);
    if shape.is_full() {
        return true;
    }
    let moved = |id: BlockId, p: [i32; 3]| appearances.moved(id, padded.block_pos(p));
    // `one` is turned as its look is, but not drawn away from its cell yet.
    let here = moved(block, p);
    !registry.derives_from_neighbours(front.first)
        && moved(front.first, add(p, normal)) == Moved::default()
        && (here.by, here.sixteenths) == ([0; 3], 0)
        && touches_all_of(shape, one, direction_face(normal))
}

/// Whether a box of `other`, a shape of the next cell toward `face`, touches all of the face of
/// `one` that lies on the side between the two cells.
fn touches_all_of(other: &crate::Shape, one: &crate::Box16, face: Face) -> bool {
    let (n, positive) = crate::shape::face_axis(face);
    other.boxes().iter().any(|box_| {
        let at_the_side = if positive {
            box_.min[n] == 0
        } else {
            box_.max[n] >= crate::shape::GRID
        };
        at_the_side
            && (0..3)
                .filter(|&a| a != n)
                .all(|a| box_.min[a] <= one.min[a] && one.max[a] <= box_.max[a])
    })
}

/// The two triangles of a quad whose corners c0..c3 have AO `aos` and light `lights`, as
/// offsets from its first vertex. Split along the diagonal whose corners are brighter, so the
/// darkening stays on one triangle instead of streaking across the quad (0fps anisotropy
/// fix); brightness is (AO + 1) × (brightest channel + 1), so under even light the split is
/// AO's alone, as before light (ADR 0042).
fn quad_indices(aos: [u8; 4], lights: [[u8; 4]; 4]) -> [u32; 6] {
    let weight = |i: usize| {
        let ao = aos.get(i).copied().map_or(0, u32::from);
        let light = lights
            .get(i)
            .and_then(|light| light.iter().max())
            .copied()
            .map_or(0, u32::from);
        (ao + 1) * (light + 1)
    };
    if weight(0) + weight(2) > weight(1) + weight(3) {
        [0, 1, 2, 0, 2, 3]
    } else {
        [0, 1, 3, 1, 2, 3]
    }
}

/// Whether `block` is drawn as the boxes of its selection shape rather than as a cube (step
/// B3-4, ADR 0034): any block but air whose selection is not the whole cell (a half, a corner).
/// Its faces come from [`push_boxes`], in both meshers; the greedy mesher never merges them.
pub(super) fn drawn_as_boxes(registry: &BlockRegistry, block: BlockId) -> bool {
    block != BlockId::AIR && !registry.selection(block).is_full()
}

/// Whether the face of cutout `block` at chunk-local cell `p` looking along `normal` is culled
/// by its own kind (forests step F1c, ADR 0022 amendment of 2026-12-21: the owner's choice,
/// one inner layer kept): the cell in front holds the same block, and so does the cell behind
/// that one. A mass of such blocks then draws its outer faces and, seen through their holes,
/// the layer just inside, never the faces between deeper cells (a closed mass drew up to
/// sixteen times its hull). Two different cutout blocks keep their faces; a cell past the
/// padded sample (the second cell beyond a chunk border) is never known to hold the block,
/// so the face is drawn there.
/// Both meshers ask this of every face they would draw, so they still agree.
pub(super) fn culled_by_its_kind(
    registry: &BlockRegistry,
    padded: &PaddedChunk,
    p: [i32; 3],
    normal: [i32; 3],
    block: BlockId,
) -> bool {
    if !registry.is(block, crate::BlockFlags::CUTOUT) {
        return false;
    }
    let front = add(p, normal);
    let behind = add(front, normal);
    let same = |c: [i32; 3]| {
        c.iter().all(|v| (-1..=32).contains(v)) && padded.cell(c) == Cell::single(block)
    };
    same(front) && same(behind)
}

/// Whether `block` hides every face touching its cell and darkens AO: it occludes all six of
/// its faces (an opaque full cube; an unknown id). A block occluding some faces only (a bottom
/// half its bottom) hides the faces those touch, never AO (step B3-4).
pub(super) fn occludes_all(registry: &BlockRegistry, block: BlockId) -> bool {
    registry.occluded_faces(block) == crate::shape::ALL_FACES
}

/// The faces of the cell at `p` that hide the neighbour face they touch: its block's, or a
/// mixed cell's parts together (step M6b: two halves filling the cell hide all six).
pub(super) fn hidden_faces(registry: &BlockRegistry, padded: &PaddedChunk, p: [i32; 3]) -> u8 {
    let cell = padded.cell(p);
    if cell.is_mixed() {
        registry.cell_occluded_faces(cell)
    } else {
        registry.occluded_faces(cell.first)
    }
}

/// The four faces of every box of `block`'s selection shape, at chunk-local cell `p` (step
/// B3-4, ADR 0034): positions in sixteenths of a block (exact in the client's `Float16`
/// vertex positions up to 32), UVs from where each texture axis enters the cell as on a
/// cube's face (a bottom half's side shows the texture's lower half), no AO (every corner open). A
/// box face on the cell's boundary is hidden when the neighbour occludes the face it touches, or
/// is one it joins without `inner_faces` that touches all of it;
/// a face inside the cell (a bottom half's top) is always drawn. Faces between two boxes of one
/// shape are not culled (hidden inside the block: overdraw only). A block forming corners is
/// drawn as the corner its neighbours make (step B3-6c: they lie in the padded sample, as the
/// simulation reads them in the world). In a mixed cell, `partner` is the other part: a face
/// inside the cell that the partner's box covers exactly from the other side is not drawn when
/// both parts are opaque (audit V4-4b: the seam of two opaque halves is never seen; a half
/// alone keeps its open face, and transparency will have its own rule). A look with an
/// [`Offset`](crate::Offset) makes its quarter turns here and is only marked as moved, as one
/// that turns by less is as turned ([`ChunkMesh::moved`]); a face that leaves its neighbour so is
/// drawn.
pub(super) fn push_boxes(
    mesh: &mut ChunkMesh,
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    p: [i32; 3],
    block: BlockId,
    partner: Option<BlockId>,
) {
    let opaque = |id: BlockId| registry.is(id, crate::BlockFlags::OPAQUE);
    let seam = partner
        .filter(|&other| opaque(block) && opaque(other))
        .map(|other| registry.selection(other));
    // A shape its neighbours choose (a corner, a connected block's arms), from the padded
    // sample as the simulation reads them in the world; a tapered stack's part also chooses
    // its look.
    let variant = if registry.derives_from_neighbours(block) {
        registry.variant_at(block, |face| Some(padded.cell(add(p, face.offset()))))
    } else {
        None
    };
    let appearance = appearances.get_variant(block, variant);
    // A branching block (forests stage B3): its radius and arms, so each box takes the look of
    // its own axis and the faces inside the branch are skipped.
    let branch = match variant {
        Some(ShapeVariant::Branch { arms }) => registry.branch(block).map(|(r, _)| (r, arms)),
        _ => None,
    };
    let own_type = registry.block_type(block);
    let moved = if partner.is_none() {
        appearances.moved(block, padded.block_pos(p))
    } else {
        Moved::default()
    };
    let appearance = if moved.quarter_turns == 0 {
        appearance
    } else {
        appearance.turned(moved.turn(), moved.turn())
    };
    for one in registry.selection_at(block, variant).boxes() {
        let one = &moved.turned(*one);
        let arm = branch.and_then(|(r, _)| crate::shape::branch_arm_face(r, one));
        let appearance = match branch {
            Some((_, arms)) => appearances.get_along(
                block,
                arm.map_or_else(
                    || crate::shape::branch_core_axis(arms),
                    |face| crate::shape::face_axis(face).0,
                ),
            ),
            None => appearance,
        };
        let lo = one.min.map(|c| f32::from(c) / 16.0);
        let hi = one.max.map(|c| f32::from(c) / 16.0);
        for axes in &FACES {
            let normal = axes.face.offset();
            let (n, positive) = crate::shape::face_axis(axes.face);
            let on_boundary = if positive {
                one.max[n] >= crate::shape::GRID
            } else {
                one.min[n] == 0
            };
            if on_boundary
                && hidden_faces(registry, padded, add(p, normal))
                    & (1 << axes.face.opposite() as u8)
                    != 0
                && moved.stays_against(one, n, positive)
            {
                continue;
            }
            if on_boundary
                && partner.is_none()
                && moved.stays_against(one, n, positive)
                && covered_by_a_join(registry, padded, appearances, p, normal, block, one)
            {
                continue;
            }
            if !on_boundary && seam.is_some_and(|other| covers_from_behind(other, one, axes.face)) {
                continue;
            }
            if let Some((r, arms)) = branch
                && inside_the_branch(r, arms, arm, axes.face, on_boundary, || {
                    let cell = padded.cell(add(p, normal));
                    !cell.is_mixed()
                        && own_type.is_some()
                        && registry.block_type(cell.first) == own_type
                })
            {
                continue;
            }
            let (ua, va) = (axis_index(axes.u), axis_index(axes.v));
            let mut base = lo;
            base[n] = if positive { hi[n] } else { lo[n] };
            let mut along_u = [0.0; 3];
            along_u[ua] = hi[ua] - lo[ua];
            let mut along_v = [0.0; 3];
            along_v[va] = hi[va] - lo[va];
            let plus = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
            // Corners c0..c3 = base, base+u, base+u+v, base+v, as on a cube's face.
            let corners = [
                base,
                plus(base, along_u),
                plus(plus(base, along_u), along_v),
                plus(base, along_v),
            ];
            // Fewer than 2^32 vertices per chunk (at most 8 boxes × 6 faces × 4 × 32768).
            let first = mesh.positions.len() as u32;
            if let Some(away) = moved.away(p) {
                mesh.moved.push((first / 4, away));
            }
            let texture = joined_texture(
                face_texture(&appearance, axes.face),
                axes,
                padded,
                registry,
                appearances,
                p,
                block,
            );
            // A box's faces take its own cell's light, flat (ADR 0042).
            let light = vertex_light(padded.light(p));
            for corner in corners {
                mesh.positions.push([
                    p[0] as f32 + corner[0],
                    p[1] as f32 + corner[1],
                    p[2] as f32 + corner[2],
                ]);
                mesh.normals.push(normal.map(|c| c as f32));
                mesh.uvs.push([
                    tex_coord_fraction(corner, axes.tex_u),
                    tex_coord_fraction(corner, axes.tex_v),
                ]);
                mesh.ao.push(3);
                mesh.light.push(light);
                mesh.blocks.push(block);
                mesh.textures.push(texture);
            }
            mesh.indices
                .extend(quad_indices([3; 4], [light; 4]).map(|i| first + i));
        }
    }
}

/// Whether `face` of a branching block's box lies inside the branch (forests stage B3): of
/// the core (`arm` none), a face an arm as wide as the core covers whole, or, when the core
/// runs through the cell (`branch_boxes`), its end against the same type's matching part in
/// the next cell, never its sides, longer than any arm is wide; of an arm toward `arm`, its
/// face against the core (never wider than the core), and its end against the same type's
/// matching part in the next cell
/// (`same_type_beyond`: both sides take the thinner radius, so they meet square on square).
/// Every other face is drawn, or culled by the usual rules (an opaque full face below a
/// stem; a stem's end on a see-through full block stays drawn).
fn inside_the_branch(
    radius: u8,
    arms: [u8; 6],
    arm: Option<Face>,
    face: Face,
    on_boundary: bool,
    same_type_beyond: impl FnOnce() -> bool,
) -> bool {
    match arm {
        None => {
            let as_wide = |face: Face| arms.get(face as usize).is_some_and(|&a| a >= radius);
            let along = crate::shape::branch_core_axis(arms);
            let runs_through = [false, true]
                .into_iter()
                .all(|positive| as_wide(crate::shape::axis_face(along, positive)));
            let whole = !runs_through || crate::shape::face_axis(face).0 == along;
            as_wide(face) && whole && (!on_boundary || same_type_beyond())
        }
        Some(toward) if face == toward.opposite() => true,
        Some(toward) => face == toward && same_type_beyond(),
    }
}

/// Whether a box of `other` has a face on the plane of `one`'s `face`, facing it, covering it
/// whole (the two touch over all of `one`'s face).
fn covers_from_behind(other: &crate::Shape, one: &crate::Box16, face: crate::Face) -> bool {
    let (n, positive) = crate::shape::face_axis(face);
    let plane = if positive { one.max[n] } else { one.min[n] };
    other.boxes().iter().any(|box_| {
        let facing = if positive { box_.min[n] } else { box_.max[n] };
        facing == plane
            && (0..3)
                .filter(|&a| a != n)
                .all(|a| box_.min[a] <= one.min[a] && one.max[a] <= box_.max[a])
    })
}

/// Index of the only non-zero coordinate of a unit axis.
fn axis_index(v: [i32; 3]) -> usize {
    v.iter().position(|&c| c != 0).unwrap_or(0)
}

/// [`tex_coord`] of a corner at a fractional `offset` (in blocks, each coordinate 0 to 1) from
/// the block's minimum corner.
fn tex_coord_fraction(offset: [f32; 3], axis: [i32; 3]) -> f32 {
    let start = if axis.iter().sum::<i32>() < 0 {
        1.0
    } else {
        0.0
    };
    offset[0] * axis[0] as f32 + offset[1] * axis[1] as f32 + offset[2] * axis[2] as f32 + start
}

/// Whether the mesh of chunk `center` is empty, known from uniform storages alone, without
/// sampling or meshing it: all air without fluid (whatever its neighbours hold, since the
/// meshers skip air), one fluid throughout over air with each face neighbour full of the same
/// fluid (or, but above, where the surface shows, of a block hiding all its faces: the deep of
/// a sea), or a single block hiding all its faces (an opaque full cube) throughout with each of its 6
/// face neighbours such a block too (every face then looks into an opaque cell; edge and corner
/// neighbours only shade faces, and there are none). `face_neighbour` returns the chunk across
/// a face, `None` when it is missing (read as air). Conservative: `false` only means "mesh
/// it"; other chunks may still come out empty. Ids missing from `registry` are opaque, as in
/// the meshers. It knows blocks, not looks: the moving parts that would stick out of a chunk
/// filled by one opaque block and buried in others are not drawn.
#[must_use]
pub fn mesh_known_empty<'a>(
    center: ChunkCells<'_>,
    registry: &BlockRegistry,
    mut face_neighbour: impl FnMut(Face) -> Option<ChunkCells<'a>>,
) -> bool {
    // A uniform chunk of a block hiding all its faces: none shows (step B3-4: a uniform chunk
    // of bottom halves shows their tops, so `OPAQUE` alone no longer says it).
    let uniform_opaque = |chunk: &ChunkStorage| {
        matches!(*chunk, ChunkStorage::Uniform(block)
            if block != BlockId::AIR && occludes_all(registry, block)
                && !drawn_as_boxes(registry, block))
    };
    // The one fluid type filling a chunk, if one does.
    let uniform_fluid = |cells: &ChunkCells<'_>| match cells.fluids {
        Some(ChunkStorage::Uniform(fluid)) => fluid::fluid_type(registry, *fluid),
        _ => None,
    };
    match *center.blocks {
        ChunkStorage::Uniform(BlockId::AIR) => match center.fluids {
            None | Some(ChunkStorage::Uniform(BlockId::AIR)) => true,
            Some(_) => uniform_fluid(&center).is_some_and(|own| {
                FACES.iter().all(|axes| {
                    face_neighbour(axes.face).is_some_and(|cells| {
                        uniform_fluid(&cells) == Some(own)
                            || (axes.face != Face::PosY && uniform_opaque(cells.blocks))
                    })
                })
            }),
        },
        // No fluid lies in a full cube (`BlockRegistry::holds_fluid`).
        _ if uniform_opaque(center.blocks) => FACES.iter().all(|axes| {
            face_neighbour(axes.face).is_some_and(|cells| uniform_opaque(cells.blocks))
        }),
        _ => false,
    }
}

/// Meshes every non-air block of `padded`: as a cube, or as its selection boxes when it is not
/// a whole cell ([`push_boxes`], step B3-4). A face is hidden only by a neighbour that occludes
/// the face it touches (an opaque cube hides every face against it, a bottom half only the face
/// under its bottom), and only blocks occluding all their faces darken the AO, so a non-opaque
/// block shows the faces behind it. Ids missing from `registry` are opaque cubes. Each face
/// takes its texture from `appearances` (the missing texture for an id without one); a face
/// listed in its `random_rotation` gets [`FaceFlags::RANDOM_ROTATION`] and unrotated UVs:
/// the terrain shader turns it by [`random_quarter_turns`] of the block's world position
/// (ADR 0022, amendment of 2026-12-09), so the mesh does not depend on the position hash. The
/// moving parts of a look are only listed ([`ChunkMesh::moving`]), beside its shape or, when they
/// are the whole of it, in place of it.
///
/// [`random_quarter_turns`]: crate::random_quarter_turns
// ponytail: two touching non-opaque blocks keep their shared faces, but for a cutout block's
// (`culled_by_its_kind`) and those of looks that join without inner faces (`hidden_by_a_join`,
// a translucent block's default); fluids have their own rule (`mesher/fluid.rs`).
#[must_use]
pub fn mesh_naive(
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) -> ChunkMesh {
    let opaque = |p: [i32; 3]| hidden_faces(registry, padded, p) == crate::shape::ALL_FACES;
    let mut mesh = ChunkMesh::default();
    for local in LocalPos::all() {
        let p = [local.x(), local.y(), local.z()].map(i32::from);
        let cell = padded.cell(p);
        let block = cell.first;
        if block == BlockId::AIR {
            continue;
        }
        // A mixed cell: each part drawn as its own boxes, with its own look (step M6b).
        if cell.is_mixed() {
            for part in cell.parts() {
                let partner = if part == cell.first {
                    cell.second
                } else {
                    cell.first
                };
                push_boxes(
                    &mut mesh,
                    padded,
                    registry,
                    appearances,
                    p,
                    part,
                    Some(partner),
                );
            }
            continue;
        }
        moving::list(&mut mesh, padded, registry, appearances, p);
        if appearances.moving().is_alone(block) {
            continue;
        }
        if drawn_as_boxes(registry, block) {
            push_boxes(&mut mesh, padded, registry, appearances, p, block, None);
            continue;
        }
        let appearance = appearances.get(block);
        for axes in &FACES {
            let &FaceAxes {
                face,
                u,
                v,
                tex_u,
                tex_v,
            } = axes;
            let normal = face.offset();
            let front = add(p, normal);
            if hidden_faces(registry, padded, front) & (1 << face.opposite() as u8) != 0
                || culled_by_its_kind(registry, padded, p, normal, block)
                || hidden_by_a_join(registry, padded, appearances, p, normal, block)
            {
                continue;
            }
            // Corners c0..c3 = base, base+u, base+u+v, base+v.
            let (aos, lights) = corner_shading(axes, front, opaque, padded, None);
            let base = add(p, normal.map(|c| c.max(0)));
            let corners = [base, add(base, u), add(add(base, u), v), add(base, v)];

            // Fewer than 2^32 vertices per chunk (at most 6 faces × 4 × 32768).
            let first = mesh.positions.len() as u32;
            let texture = joined_texture(
                face_texture(&appearance, face),
                axes,
                padded,
                registry,
                appearances,
                p,
                block,
            );
            for ((corner, ao), light) in corners.into_iter().zip(aos).zip(lights) {
                let offset = [corner[0] - p[0], corner[1] - p[1], corner[2] - p[2]];
                mesh.positions.push(corner.map(|c| c as f32));
                mesh.normals.push(normal.map(|c| c as f32));
                mesh.uvs
                    .push([tex_coord(offset, tex_u), tex_coord(offset, tex_v)]);
                mesh.ao.push(ao);
                mesh.light.push(light);
                mesh.blocks.push(block);
                mesh.textures.push(texture);
            }
            mesh.indices
                .extend(quad_indices(aos, lights).map(|i| first + i));
        }
    }
    fluid::push_naive(&mut mesh, padded, registry, appearances);
    mesh
}

#[cfg(test)]
mod tests {
    use super::fixtures::{OPAQUE, dry, sample_blocks};
    use super::*;
    use crate::appearance::{BlockAppearance, random_quarter_turns};
    use crate::registry::BlockFlags;
    use std::collections::BTreeMap;

    const STONE: BlockId = BlockId(1);
    /// Not opaque: hides nothing behind it.
    const GLASS: BlockId = BlockId(2);
    /// Past the end of the test registry.
    const UNKNOWN: BlockId = BlockId(99);

    fn registry() -> BlockRegistry {
        super::fixtures::registry(&[("test:stone", OPAQUE), ("test:glass", BlockFlags::SOLID)])
    }

    /// A cell shown otherwise reads as if its chunk held that: in the chunk, on its border, in a
    /// layer the chunks do without; nothing past the border.
    #[test]
    fn a_shown_cell_reads_as_if_it_were_there() {
        let chunk = ChunkPos::new(0, -1, 0);
        let sample = |stones: &[BlockPos], lamp: Option<BlockPos>| {
            PaddedChunk::sample(chunk, |p| {
                if stones.contains(&p) {
                    STONE
                } else {
                    BlockId::AIR
                }
            })
            .with_light(chunk, |p| {
                if lamp == Some(p) {
                    [9, 0, 0, 0]
                } else {
                    [0; 4]
                }
            })
        };
        let (inside, border) = (BlockPos::new(3, -20, 4), BlockPos::new(-1, 0, 32));
        let shown = |pos, first, light| ShownCell {
            pos,
            cell: Cell::single(first),
            fluid: BlockId::AIR,
            light,
        };
        let padded = sample(&[inside], None).showing(
            chunk,
            &[
                shown(inside, BlockId::AIR, [9, 0, 0, 0]),
                shown(border, STONE, [0; 4]),
                shown(BlockPos::new(3, 1, 4), STONE, [0; 4]),
                shown(BlockPos::new(-2, -20, 4), STONE, [0; 4]),
            ],
        );
        assert!(padded == sample(&[border], Some(inside)));

        let mixed = ShownCell {
            cell: Cell {
                first: STONE,
                second: GLASS,
            },
            fluid: UNKNOWN,
            ..shown(inside, STONE, [0; 4])
        };
        let padded = sample(&[], None).showing(chunk, &[mixed]);
        let (there, beside) = ([3, 12, 4], [4, 12, 4]);
        assert_eq!(
            (padded.cell(there), padded.fluid(there)),
            (mixed.cell, UNKNOWN)
        );
        let air = Cell::single(BlockId::AIR);
        assert_eq!(
            (padded.cell(beside), padded.fluid(beside)),
            (air, BlockId::AIR)
        );
    }

    proptest::proptest! {
        // Each case checks thousands of faces: a few cases suffice.
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]
        /// The fused `corner_shading` gives exactly what `corner_aos` and `corner_lights`
        /// give, for every face of every cell of a random lit chunk (half the cells opaque,
        /// light levels 0 to 15 per channel), its borders included.
        #[test]
        fn fused_corner_shading_equals_the_reference(
            seed in proptest::prelude::any::<u64>(),
        ) {
            let hash = |p: BlockPos, salt: u64| {
                let mut h = seed ^ salt;
                for c in [p.x, p.y, p.z] {
                    h = (h ^ (c as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                    h ^= h >> 29;
                }
                h
            };
            let chunk = ChunkPos::new(0, 0, 0);
            let padded = PaddedChunk::sample(chunk, |p| {
                if hash(p, 1) % 2 == 0 { STONE } else { BlockId::AIR }
            })
            .with_light(chunk, |p| {
                let h = hash(p, 2);
                std::array::from_fn(|i| ((h >> (8 * i)) % 16) as u8)
            });
            let opaque = |p: [i32; 3]| padded.get(p) == STONE;
            // The same blocks, every open cell at one light, the stone cells at random ones.
            let even_padded = PaddedChunk::sample(chunk, |p| {
                if hash(p, 1) % 2 == 0 { STONE } else { BlockId::AIR }
            })
            .with_light(chunk, |p| {
                if hash(p, 1) % 2 == 0 {
                    let h = hash(p, 3);
                    std::array::from_fn(|i| ((h >> (8 * i)) % 16) as u8)
                } else {
                    [(seed % 16) as u8, 3, 9, 15]
                }
            });
            proptest::prop_assert!(even_padded.uniform_light(opaque).is_some());
            proptest::prop_assert!(padded.uniform_light(opaque).is_none());
            for axes in &FACES {
                for x in -1..=32 {
                    for y in [-1, 0, 7, 31, 32] {
                        for z in [-1, 0, 13, 32] {
                            let front = [x, y, z];
                            // Every corner cell must lie in the 34³ sample.
                            let inside = (-1..=1).all(|su| (-1..=1).all(|sv| {
                                let c = add(front, add(scale(axes.u, su), scale(axes.v, sv)));
                                c.iter().all(|&k| (-1..=32).contains(&k))
                            }));
                            if !inside {
                                continue;
                            }
                            let fused = corner_shading(axes, front, opaque, &padded, None);
                            // The uniform shortcut on a sample whose open cells share one light,
                            // for a face's front cell, which is never opaque (the face would be
                            // hidden).
                            if !opaque(front) {
                            let even = corner_shading(axes, front, opaque, &even_padded, even_padded.uniform_light(opaque));
                            proptest::prop_assert_eq!(
                                even,
                                (corner_aos(axes, front, opaque), corner_lights(axes, front, opaque, &even_padded)),
                                "uniform {:?} at {:?}", axes.face, front
                            );
                            }
                            let reference = (
                                corner_aos(axes, front, opaque),
                                corner_lights(axes, front, opaque, &padded),
                            );
                            proptest::prop_assert_eq!(fused, reference, "{:?} at {:?}", axes.face, front);
                        }
                    }
                }
            }
        }
    }

    /// The owned neighbourhood reads exactly what the world reads, at every cell of the
    /// padded sample (and air past it), around a chunk with negative coordinates and with one
    /// neighbour missing.
    #[test]
    fn neighbourhood_reads_like_the_world() {
        let center = ChunkPos::new(-1, 0, -3);
        let mut world: BTreeMap<ChunkPos, ChunkStorage> = BTreeMap::new();
        for (i, pos) in center.neighbourhood().into_iter().enumerate() {
            if i == 4 {
                continue; // one missing neighbour: air
            }
            let mut chunk = ChunkStorage::default();
            // A different block per chunk at its corners and centre, so a wrong index shows.
            for c in [
                [0, 0, 0],
                [31, 31, 31],
                [0, 31, 0],
                [31, 0, 31],
                [16, 16, 16],
            ] {
                let local = LocalPos::new(c[0], c[1], c[2]).unwrap();
                chunk.set(local, BlockId(1 + i as u16));
            }
            world.insert(pos, chunk);
        }
        let read_world = |p: BlockPos| {
            let (chunk, local) = p.split();
            world.get(&chunk).map_or(BlockId::AIR, |c| c.get(local))
        };
        let hood = Neighbourhood::collect(center, |pos| world.get(&pos).cloned());
        let borrowed = Neighbourhood::collect(center, |pos| world.get(&pos));
        let shared = Neighbourhood::collect(center, |pos| {
            world.get(&pos).cloned().map(std::sync::Arc::new)
        });
        assert_eq!(hood.center(), center);
        let origin = center.block(LocalPos::default());
        for y in -2..PADDED {
            for z in -2..PADDED {
                for x in -2..PADDED {
                    let p = BlockPos::new(origin.x + x, origin.y + y, origin.z + z);
                    assert_eq!(hood.block(p), read_world(p), "{p:?}");
                    assert_eq!(borrowed.block(p), read_world(p), "{p:?}");
                    assert_eq!(shared.block(p), read_world(p), "{p:?}");
                }
            }
        }
        let far = BlockPos::new(origin.x + 70, origin.y, origin.z);
        assert_eq!(hood.block(far), BlockId::AIR);
        // The non-generic sampling entry point, owned, shared or borrowed, reads what the
        // world reads.
        let expected = PaddedChunk::sample(center, read_world);
        assert!(PaddedChunk::from_neighbourhood(&hood.borrowed()) == expected);
        assert!(PaddedChunk::from_neighbourhood(&shared.borrowed()) == expected);
        assert!(PaddedChunk::from_neighbourhood(&borrowed) == expected);
    }

    /// `mesh_known_empty` on chunk (0,0,0) whose storage is `center`, with `faces` across its
    /// 6 faces and `others` in its 20 edge and corner neighbours, checked against meshing it.
    fn known_empty(center: ChunkStorage, faces: ChunkStorage, others: ChunkStorage) -> bool {
        let registry = registry();
        let origin = ChunkPos::new(0, 0, 0);
        let hood = Neighbourhood::collect(origin, |pos| {
            let manhattan = pos.x.abs() + pos.y.abs() + pos.z.abs();
            Some(match manhattan {
                0 => center.clone(),
                1 => faces.clone(),
                _ => others.clone(),
            })
        });
        let known = mesh_known_empty(dry(&center), &registry, |_| Some(dry(&faces)));
        let mesh = mesh_greedy(
            &PaddedChunk::from_neighbourhood(&hood.borrowed()),
            &registry,
            &appearances(&[]),
        );
        // Conservative: never "empty" for a chunk with faces.
        assert!(!known || mesh.is_empty(), "known empty but meshed");
        known
    }

    #[test]
    fn uniform_chunks_known_empty_without_meshing() {
        let (air, stone, glass) = (
            ChunkStorage::Uniform(BlockId::AIR),
            ChunkStorage::Uniform(STONE),
            ChunkStorage::Uniform(GLASS),
        );
        let mut pocket = stone.clone();
        pocket.set(LocalPos::new(16, 16, 16).unwrap(), BlockId::AIR);
        // All air: empty whatever the neighbours hold.
        assert!(known_empty(air.clone(), stone.clone(), stone.clone()));
        assert!(known_empty(air.clone(), glass.clone(), air.clone()));
        // Buried opaque: only the face neighbours matter.
        assert!(known_empty(stone.clone(), stone.clone(), stone.clone()));
        assert!(known_empty(stone.clone(), stone.clone(), air.clone()));
        assert!(!known_empty(stone.clone(), air.clone(), stone.clone()));
        // A non-opaque face neighbour shows the faces behind it.
        assert!(!known_empty(stone.clone(), glass.clone(), stone.clone()));
        // Not uniform, or not opaque: meshed (glass in stone happens to be empty: conservative).
        assert!(!known_empty(pocket, stone.clone(), stone.clone()));
        assert!(!known_empty(glass, stone.clone(), stone.clone()));
        // A missing face neighbour reads as air.
        assert!(!mesh_known_empty(dry(&stone), &registry(), |_| None));
        // Unknown ids are opaque, as in the meshers.
        let unknown = ChunkStorage::Uniform(UNKNOWN);
        assert!(mesh_known_empty(dry(&unknown), &registry(), |_| Some(dry(
            &unknown
        ))));
    }

    /// Meshes chunk (0,0,0) of a world made of the given blocks, air elsewhere.
    fn mesh_blocks(blocks: &[([i32; 3], BlockId)]) -> ChunkMesh {
        mesh_chunk(ChunkPos::new(0, 0, 0), blocks, &appearances(&[]))
    }

    /// Meshes `chunk` of a world made of the given blocks (world positions), air elsewhere.
    fn mesh_chunk(
        chunk: ChunkPos,
        blocks: &[([i32; 3], BlockId)],
        appearances: &BlockAppearances,
    ) -> ChunkMesh {
        mesh_naive(&sample_blocks(chunk, blocks), &registry(), appearances)
    }

    /// Stone: layer `10 + face index` on each face, only the top tinted, `rotating` faces
    /// randomly rotated. Glass: layer 1.
    fn appearances(rotating: &[Face]) -> BlockAppearances {
        let mut stone = BlockAppearance::MISSING;
        for &face in rotating {
            stone.random_rotation[face as usize] = true;
        }
        for (i, face) in stone.faces.iter_mut().enumerate() {
            face.layer = 10 + i as u16;
        }
        stone.faces[Face::PosY as usize].flags = FaceFlags::TINTED;
        let glass = BlockAppearance {
            faces: [FaceTexture {
                layer: 1,
                flags: FaceFlags::default(),
            }; 6],
            ..BlockAppearance::MISSING
        };
        BlockAppearances::new(vec![BlockAppearance::MISSING, stone, glass])
    }

    fn face_of(normal: [f32; 3]) -> Face {
        let n = normal.map(|c| c as i32);
        FACES
            .iter()
            .map(|axes| axes.face)
            .find(|face| face.offset() == n)
            .unwrap()
    }

    #[test]
    fn each_face_samples_its_own_layer_and_flags() {
        let mesh = mesh_of(&[[5, 5, 5]]);
        assert_eq!(mesh.textures.len(), mesh.positions.len());
        for (i, texture) in mesh.textures.iter().enumerate() {
            let face = face_of(mesh.normals[i]);
            assert_eq!(texture.layer, 10 + face as u16, "{face:?}");
            assert_eq!(
                texture.flags.contains(FaceFlags::TINTED),
                face == Face::PosY,
                "{face:?}"
            );
        }
    }

    #[test]
    fn unknown_ids_show_the_missing_texture() {
        let mesh = mesh_blocks(&[([5, 5, 5], UNKNOWN)]);
        assert!(!mesh.is_empty());
        assert!(
            mesh.textures
                .iter()
                .all(|&t| t == BlockAppearance::MISSING.faces[0])
        );
    }

    /// For every face of a lone block: UVs cover the unit square, the texture is not mirrored
    /// seen from outside (image right × image down points into the block), and side faces
    /// have image down = world down (upright textures).
    #[test]
    fn textures_are_upright_and_unmirrored_on_every_face() {
        let mesh = mesh_of(&[[5, 5, 5]]);
        assert_unmirrored(&mesh, true);
        // Up: image right is east (+X), image top is north (-Z).
        let top: Vec<_> = (0..mesh.positions.len())
            .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0])
            .map(|i| (mesh.uvs[i], mesh.positions[i]))
            .collect();
        assert!(top.contains(&([0.0, 0.0], [5.0, 6.0, 5.0])), "{top:?}");
        assert!(top.contains(&([1.0, 1.0], [6.0, 6.0, 6.0])), "{top:?}");
    }

    /// For every quad: UVs cover the unit square and the texture is not mirrored seen from
    /// outside; with `upright`, side faces also have image down = world down.
    fn assert_unmirrored(mesh: &ChunkMesh, upright: bool) {
        for quad in 0..quads(mesh) {
            let range = quad * 4..quad * 4 + 4;
            let at_uv = |uv: [f32; 2]| {
                let i = range.clone().find(|&i| mesh.uvs[i] == uv).unwrap();
                mesh.positions[i]
            };
            let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
            let origin = at_uv([0.0, 0.0]);
            let (right, down) = (
                sub(at_uv([1.0, 0.0]), origin),
                sub(at_uv([0.0, 1.0]), origin),
            );
            assert_eq!(
                sub(at_uv([1.0, 1.0]), origin),
                [right[0] + down[0], right[1] + down[1], right[2] + down[2]]
            );
            let cross = [
                right[1] * down[2] - right[2] * down[1],
                right[2] * down[0] - right[0] * down[2],
                right[0] * down[1] - right[1] * down[0],
            ];
            let normal = mesh.normals[quad * 4];
            let face = face_of(normal);
            assert_eq!(cross, normal.map(|c| -c), "{face:?} is mirrored");
            if upright && normal[1] == 0.0 {
                assert_eq!(down, [0.0, -1.0, 0.0], "{face:?} is not upright");
            }
        }
    }

    /// Random rotation is a flag for the shader (ADR 0022, amendment of 2026-12-09): the
    /// listed faces get [`FaceFlags::RANDOM_ROTATION`], and nothing else changes, UVs
    /// included (still upright and unmirrored).
    #[test]
    fn random_rotation_only_flags_the_listed_faces() {
        // Blocks in a negative chunk, a few apart (no shared faces or AO).
        let chunk = ChunkPos::new(-1, 0, 2);
        let origin = chunk.block(LocalPos::default());
        let blocks: Vec<_> = (0..8)
            .map(|i| {
                let p = [origin.x + 3 * i, origin.y + 4, origin.z + (5 * i) % 31];
                (p, STONE)
            })
            .collect();

        let rotating = [Face::PosY, Face::PosX];
        let plain = mesh_chunk(chunk, &blocks, &appearances(&[]));
        let turned = mesh_chunk(chunk, &blocks, &appearances(&rotating));
        // Only the flags change: same geometry, UVs, AO, diagonals and layers.
        assert_eq!(
            ChunkMesh {
                textures: plain.textures.clone(),
                ..turned.clone()
            },
            plain
        );
        assert!(
            plain
                .textures
                .iter()
                .all(|t| !t.flags.contains(FaceFlags::RANDOM_ROTATION))
        );
        for (i, (&before, &after)) in plain.textures.iter().zip(&turned.textures).enumerate() {
            let face = face_of(plain.normals[i]);
            let expected = if rotating.contains(&face) {
                before.flags.union(FaceFlags::RANDOM_ROTATION)
            } else {
                before.flags
            };
            assert_eq!(after.flags, expected, "{face:?}");
            assert_eq!(after.layer, before.layer, "{face:?}");
        }
        assert_unmirrored(&turned, true);
    }

    /// What lets a greedy mesher merge randomly rotated faces: two neighbouring top faces
    /// whose blocks have different quarter turns carry the same per-vertex data (UVs, layer,
    /// flags, AO) apart from their positions.
    #[test]
    fn neighbour_faces_with_different_turns_carry_the_same_vertex_data() {
        let (a, b) = ([5, 5, 5], [6, 5, 5]);
        let turns = |p: [i32; 3]| random_quarter_turns(BlockPos::new(p[0], p[1], p[2]));
        assert_ne!(turns(a), turns(b), "the test needs different quarter turns");
        let blocks = [(a, STONE), (b, STONE)];
        let mesh = mesh_chunk(ChunkPos::new(0, 0, 0), &blocks, &appearances(&[Face::PosY]));
        let top_of = |x: f32| {
            let first = (0..mesh.positions.len())
                .step_by(4)
                .find(|&i| {
                    mesh.normals[i] == [0.0, 1.0, 0.0]
                        && (i..i + 4).all(|j| (x..=x + 1.0).contains(&mesh.positions[j][0]))
                })
                .unwrap();
            let range = first..first + 4;
            (
                mesh.uvs[range.clone()].to_vec(),
                mesh.textures[range.clone()].to_vec(),
                mesh.ao[range].to_vec(),
            )
        };
        let (top_a, top_b) = (top_of(5.0), top_of(6.0));
        assert!(top_a.1[0].flags.contains(FaceFlags::RANDOM_ROTATION));
        assert_eq!(top_a, top_b);
    }

    /// Meshes chunk (0,0,0) of a world made of stone at the given positions.
    fn mesh_of(stone: &[[i32; 3]]) -> ChunkMesh {
        let blocks: Vec<_> = stone.iter().map(|&p| (p, STONE)).collect();
        mesh_blocks(&blocks)
    }

    fn quads(mesh: &ChunkMesh) -> usize {
        mesh.positions.len() / 4
    }

    /// Every triangle's geometric normal points along its vertices' normal: CCW from outside.
    fn assert_counter_clockwise(mesh: &ChunkMesh) {
        for tri in mesh.indices.chunks(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.positions[i as usize]);
            let (e1, e2) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let cross = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            assert_eq!(cross, mesh.normals[tri[0] as usize], "triangle {tri:?}");
        }
    }

    #[test]
    fn lone_block_has_six_open_faces() {
        let mesh = mesh_of(&[[5, 5, 5]]);
        assert_eq!(quads(&mesh), 6);
        assert_eq!(mesh.indices.len(), 36);
        assert!(mesh.ao.iter().all(|&ao| ao == 3));
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn touching_blocks_hide_shared_faces() {
        let mesh = mesh_of(&[[5, 5, 5], [6, 5, 5]]);
        assert_eq!(quads(&mesh), 10);
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn full_chunk_meshes_only_its_outside() {
        let all: Vec<[i32; 3]> = LocalPos::all()
            .map(|l| [l.x(), l.y(), l.z()].map(i32::from))
            .collect();
        let mesh = mesh_of(&all);
        assert_eq!(quads(&mesh), 6 * 32 * 32);
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn neighbour_chunk_blocks_cull_border_faces() {
        // (31,5,5) touches (32,5,5), which lives in the +X neighbour chunk.
        let alone = mesh_of(&[[31, 5, 5]]);
        let touching = mesh_of(&[[31, 5, 5], [32, 5, 5]]);
        assert_eq!(quads(&alone), 6);
        assert_eq!(quads(&touching), 5);
    }

    #[test]
    fn neighbour_blocks_only_ever_add_occlusion_not_faces() {
        // A block outside the chunk is never meshed itself.
        assert!(mesh_of(&[[-1, 5, 5], [32, 0, 0], [5, 32, 5]]).is_empty());
    }

    #[test]
    fn side_neighbour_darkens_the_two_nearest_top_corners() {
        // (6,6,5) sits above and beside (5,5,5): the top face of (5,5,5) gets AO 2 on its
        // two corners at x = 6, and stays open (3) at x = 5.
        let mesh = mesh_of(&[[5, 5, 5], [6, 6, 5]]);
        let top: Vec<([f32; 3], u8)> = (0..mesh.positions.len())
            .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
            .filter(|&i| (5.0..=6.0).contains(&mesh.positions[i][0]))
            .map(|i| (mesh.positions[i], mesh.ao[i]))
            .collect();
        assert_eq!(top.len(), 4, "{top:?}");
        for (pos, ao) in top {
            assert_eq!(ao, if pos[0] == 6.0 { 2 } else { 3 }, "corner {pos:?}");
        }
    }

    #[test]
    fn inner_corner_is_fully_occluded() {
        // Floor block with walls on two sides: the top-face corner where the walls meet is 0.
        let mesh = mesh_of(&[[5, 5, 5], [4, 6, 5], [5, 6, 4]]);
        let corner = (0..mesh.positions.len())
            .find(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i] == [5.0, 6.0, 5.0])
            .unwrap();
        assert_eq!(mesh.ao[corner], 0);
    }

    #[test]
    fn diagonal_follows_the_brighter_corners() {
        // One darkened corner: the split must not touch it twice.
        let mesh = mesh_of(&[[5, 5, 5], [4, 6, 4]]);
        assert_counter_clockwise(&mesh);
        let first = (0..mesh.positions.len())
            .step_by(4)
            .find(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
            .unwrap();
        let dark = (first..first + 4).find(|&i| mesh.ao[i] < 3).unwrap() as u32;
        let quad_start = mesh
            .indices
            .chunks(6)
            .find(|q| q.contains(&(first as u32)))
            .unwrap();
        let uses = quad_start.iter().filter(|&&i| i == dark).count();
        assert_eq!(
            uses, 1,
            "the dark corner should belong to a single triangle"
        );
    }

    #[test]
    fn non_opaque_block_does_not_hide_its_neighbour_face() {
        let mesh = mesh_blocks(&[([5, 5, 5], STONE), ([6, 5, 5], GLASS)]);
        // Stone keeps its six faces (glass hides nothing); glass loses the one against stone.
        let stone_faces = mesh.blocks.iter().filter(|&&b| b == STONE).count() / 4;
        let glass_faces = mesh.blocks.iter().filter(|&&b| b == GLASS).count() / 4;
        assert_eq!((stone_faces, glass_faces), (6, 5));
        // Nor does it darken the AO of the stone faces around it.
        let above = mesh_blocks(&[([5, 5, 5], STONE), ([6, 6, 5], GLASS)]);
        assert!(
            above
                .blocks
                .iter()
                .zip(&above.ao)
                .all(|(&b, &ao)| b != STONE || ao == 3)
        );
        assert_counter_clockwise(&mesh);
    }

    #[test]
    fn unknown_id_is_meshed_and_occludes_like_an_opaque_block() {
        let unknown = mesh_blocks(&[([5, 5, 5], STONE), ([6, 5, 5], UNKNOWN)]);
        assert_eq!(
            quads(&unknown),
            quads(&mesh_of(&[[5, 5, 5], [6, 5, 5]])),
            "shared face hidden on both sides"
        );
        assert!(unknown.blocks.contains(&UNKNOWN));
        let unknown_ao = mesh_blocks(&[([5, 5, 5], STONE), ([6, 6, 5], UNKNOWN)]);
        let stone_ao = mesh_of(&[[5, 5, 5], [6, 6, 5]]);
        assert_eq!(unknown_ao.ao, stone_ao.ao);
    }

    /// Step B3-4: blocks drawn as their selection boxes.
    mod boxes {
        use super::*;
        use crate::shape::Box16;

        const STONE: BlockId = BlockId(1);
        const SLAB: BlockId = BlockId(2);

        fn registry() -> BlockRegistry {
            super::super::fixtures::shaped_registry(&[
                ("test:stone", OPAQUE, None),
                (
                    "test:slab",
                    OPAQUE,
                    Some(vec![Box16 {
                        min: [0; 3],
                        max: [16, 8, 16],
                    }]),
                ),
            ])
        }

        fn mesh(blocks: &[([i32; 3], BlockId)]) -> ChunkMesh {
            let padded = sample_blocks(ChunkPos::new(0, 0, 0), blocks);
            mesh_naive(&padded, &registry(), &BlockAppearances::default())
        }

        /// The quads of `mesh` as (normal, the 4 positions).
        fn quads(mesh: &ChunkMesh) -> Vec<([f32; 3], [[f32; 3]; 4])> {
            (0..mesh.positions.len() / 4)
                .map(|q| {
                    (
                        mesh.normals[4 * q],
                        std::array::from_fn(|i| mesh.positions[4 * q + i]),
                    )
                })
                .collect()
        }

        #[test]
        fn a_lone_slab_is_its_half_box_with_the_textures_lower_half() {
            let mesh = mesh(&[([5, 5, 5], SLAB)]);
            let quads = quads(&mesh);
            assert_eq!(quads.len(), 6);
            for (normal, corners) in &quads {
                let ys: Vec<f32> = corners.iter().map(|c| c[1]).collect();
                match normal {
                    [0.0, 1.0, 0.0] => assert!(ys.iter().all(|&y| y == 5.5), "top at half"),
                    [0.0, -1.0, 0.0] => assert!(ys.iter().all(|&y| y == 5.0)),
                    _ => assert!(ys.iter().all(|&y| y == 5.0 || y == 5.5), "{ys:?}"),
                }
            }
            // A side face: v runs from 0.5 (its top) to 1 (its bottom), the image's lower half.
            let side = (0..mesh.positions.len())
                .filter(|&i| mesh.normals[i] == [1.0, 0.0, 0.0])
                .map(|i| (mesh.positions[i][1], mesh.uvs[i][1]));
            for (y, v) in side {
                assert_eq!(v, 1.0 - (y - 5.0), "y {y}");
            }
            assert!(mesh.ao.iter().all(|&ao| ao == 3), "no AO on boxes");
        }

        #[test]
        fn a_slab_on_a_cube_hides_only_the_faces_it_covers() {
            let mesh = mesh(&[([5, 5, 5], STONE), ([5, 6, 5], SLAB), ([6, 6, 5], STONE)]);
            let quads = quads(&mesh);
            // The stone's top under the slab and the slab's bottom: neither drawn.
            assert!(!quads.iter().any(|(n, c)| *n == [0.0, 1.0, 0.0]
                && c.iter().all(|p| p[1] == 6.0 && (5.0..=6.0).contains(&p[0]))));
            assert!(!quads.iter().any(|(n, c)| *n == [0.0, -1.0, 0.0]
                && c.iter().all(|p| p[1] == 6.0 && (5.0..=6.0).contains(&p[0]))));
            // The stone beside the slab shows its whole west face (the slab covers half).
            assert!(quads.iter().any(|(n, c)| *n == [-1.0, 0.0, 0.0]
                && c.iter().all(|p| p[0] == 6.0)
                && c.iter().any(|p| p[1] == 7.0)));
            // The slab's east side against the stone: hidden.
            assert!(!quads.iter().any(|(n, c)| *n == [1.0, 0.0, 0.0]
                && c.iter().all(|p| p[0] == 6.0 && (6.0..=6.5).contains(&p[1]))));
        }

        #[test]
        fn a_slab_darkens_no_neighbours_ao() {
            // A floor with a slab on it: the floor's top faces around it stay fully lit.
            let mut blocks: Vec<([i32; 3], BlockId)> = (3..8)
                .flat_map(|x| (3..8).map(move |z| ([x, 4, z], STONE)))
                .collect();
            blocks.push(([5, 5, 5], SLAB));
            let mesh = mesh(&blocks);
            let floor_top = (0..mesh.positions.len())
                .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 5.0);
            for i in floor_top {
                assert_eq!(mesh.ao[i], 3, "{:?}", mesh.positions[i]);
            }
        }

        #[test]
        fn a_chunk_full_of_slabs_is_not_known_empty() {
            let registry = registry();
            let slabs = ChunkStorage::Uniform(SLAB);
            let stone = ChunkStorage::Uniform(STONE);
            assert!(!mesh_known_empty(dry(&slabs), &registry, |_| Some(dry(
                &stone
            ))));
            assert!(mesh_known_empty(dry(&stone), &registry, |_| Some(dry(
                &stone
            ))));
        }
    }
}
