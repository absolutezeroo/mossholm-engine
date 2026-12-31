//! Chunk meshers, with 0fps per-vertex ambient occlusion and per-face texture coordinates
//! (ADR 0022).
//!
//! [`mesh_naive`] emits one quad per visible block face: it is the reference implementation.
//! [`mesh_greedy`] (`mesher/greedy.rs`) draws the same visible surface with merged quads,
//! checked against it face by face (`mesher/unit_faces.rs`). Output is plain vertex arrays;
//! `game_client` turns them into a Bevy `Mesh`.

mod boxes;
mod buried;
mod cost;
#[cfg(test)]
mod fixtures;
mod fluid;
#[cfg(test)]
mod fluid_tests;
mod greedy;
#[cfg(test)]
mod join_tests;
mod joins;
mod mesh;
#[cfg(test)]
mod model_tests;
mod models;
mod moving;
#[cfg(test)]
mod moving_tests;
mod naive;
mod neighbourhood;
#[cfg(test)]
mod offset_tests;
mod surface;
pub use cost::most_box_faces;
pub use surface::{SeenBottom, SurfaceSlice, mesh_surface_tile};
#[cfg(test)]
mod unit_faces;

pub use greedy::{BlockTriangles, Merging, census, mesh_greedy};
pub use models::{ChunkModels, ModelCell};
pub use moving::MovingCell;

use std::sync::Arc;

use crate::appearance::BlockAppearances;
use crate::chunk::storage::ChunkStorage;
use crate::emission::MAX_LIGHT_LEVEL;
use crate::light::{ChunkCells, Light, LightHood};
use crate::registry::BlockRegistry;
use crate::spatial::coords::{BlockPos, ChunkPos, LocalPos};
use crate::spatial::raycast::Face;
use crate::{BlockId, Cell};

pub(super) use boxes::push_boxes;
pub(super) use joins::hidden_by_a_join;
pub use mesh::{ChunkBuckets, ChunkMesh};
pub use naive::mesh_naive;
pub use neighbourhood::Neighbourhood;

/// Edge of the padded sample: the chunk plus one block of each neighbour.
const PADDED: i32 = 34;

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
    /// The second parts of the same cells (ADR 0036 amendment: mixed cells),
    /// in the same order; empty when none of the 27 chunks has a second layer (the rule: no
    /// cost for a world without mixed cells).
    seconds: Vec<BlockId>,
    /// The fluids of the same cells (ADR 0047), in the same order; empty when none of the 27
    /// chunks has a fluid layer.
    fluids: Vec<BlockId>,
    /// The light of the same cells (ADR 0042), in the same order; empty: every cell fully lit
    /// (no light given, what every mesh was before light).
    light: Vec<Light>,
    /// By block id, those whose holes are closed ([`Self::from_afar`]); empty for none.
    filled: Arc<[bool]>,
    /// Those of the chunks around too ([`Self::filled_everywhere`]).
    filled_around: bool,
    /// Each face has one light and no occlusion ([`Self::with_flat_light`]).
    flat_light: bool,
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
            filled: Arc::default(),
            filled_around: false,
            flat_light: false,
        }
    }

    /// This chunk with one light for each face of a cube or of a fluid, that of the cell it looks
    /// into, and no corner darkened by what stands beside it: fewer faces differ, so more of them
    /// merge. The faces of boxes, models and moving parts have one light always.
    #[must_use]
    pub fn with_flat_light(mut self) -> Self {
        self.flat_light = true;
        self
    }

    /// This chunk as it is seen from afar: the blocks `looks` closes the holes of there
    /// ([`BlockAppearances::with_filled_afar`]) are opaque cubes, so a mass of them draws its
    /// hull alone, without what it holds inside (`buried`).
    ///
    /// But for those past the chunk's border, which hide nothing: the chunk beside may be drawn
    /// with its holes, and what is behind them would be missing. So a chunk's mesh never depends
    /// on how its neighbours are drawn.
    #[must_use]
    pub fn from_afar(mut self, looks: &BlockAppearances) -> Self {
        self.filled = Arc::clone(looks.filled_afar());
        self
    }

    /// This chunk where the same blocks have their holes closed at every distance, so in the
    /// chunks around too: a mass of them shows nothing on a chunk's border. A player may be in the
    /// chunk: a place they could stand in keeps its walls, closed as it may be.
    #[must_use]
    pub fn filled_everywhere(self, looks: &BlockAppearances) -> Self {
        Self {
            filled_around: true,
            ..self.from_afar(looks)
        }
    }

    /// Whether a player may be in the chunk while it is drawn so.
    const fn is_inhabited(&self) -> bool {
        self.filled_around
    }

    /// Whether any block's holes are closed ([`Self::from_afar`]).
    fn is_from_afar(&self) -> bool {
        !self.filled.is_empty()
    }

    /// Whether the holes of `block`, at chunk-local `p`, are closed: it then hides all that
    /// touches it.
    #[inline]
    fn is_filled(&self, block: BlockId, p: [i32; 3]) -> bool {
        self.filled
            .get(usize::from(block.0))
            .is_some_and(|&filled| filled)
            && (self.filled_around || p.iter().all(|c| (0..32).contains(c)))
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

    /// This sample with the same `light` in every cell.
    #[must_use]
    pub fn with_one_light(mut self, light: Light) -> Self {
        self.light = vec![light; self.blocks.len()];
        self
    }

    /// Adds the light of every cell of the sample from the 27 chunks'. Not generic, unlike
    /// [`Self::with_light`], for the reason [`Self::from_neighbourhood`] gives: 39,304 cells that a
    /// development build would write unoptimised in the client.
    #[must_use]
    pub fn with_light_hood(mut self, hood: &LightHood) -> Self {
        self.light = hood.sample();
        self
    }

    /// The one light every cell `opaque` leaves out has, when they all have the same (no light
    /// sampled: full light), else `None`: a face's corners then all take it, without reading
    /// or averaging a cell (the corners read only such cells). Not looked for under a flat light,
    /// where a face reads one cell.
    pub(crate) fn uniform_light(&self, opaque: impl Fn([i32; 3]) -> bool) -> Option<Light> {
        if self.flat_light {
            return None;
        }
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

    /// The first blocks of the three cells along x around chunk-local `p`, as
    /// [`Self::fluids_across`].
    fn blocks_across(&self, p: [i32; 3]) -> &[BlockId] {
        let [x, y, z] = p.map(|c| c + 1);
        let index = (x + z * PADDED + y * PADDED * PADDED) as usize;
        self.blocks.get(index - 1..index + 2).unwrap_or_default()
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
/// image down), as the mesher draws it (an oriented block's appearance turns its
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
///
/// Under a flat light ([`PaddedChunk::with_flat_light`]), open corners in the light of `front`.
fn corner_shading(
    axes: &FaceAxes,
    front: [i32; 3],
    opaque: impl Fn([i32; 3]) -> bool,
    padded: &PaddedChunk,
    uniform: Option<Light>,
) -> ([u8; 4], [[u8; 4]; 4]) {
    if padded.flat_light {
        return ([3; 4], [vertex_light(padded.light(front)); 4]);
    }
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

/// Whether `block` is drawn as the boxes of its selection shape rather than as a cube (ADR 0034):
/// any block but air whose selection is not the whole cell (a half, a corner).
/// Its faces come from [`push_boxes`], in both meshers; the greedy mesher then merges them.
pub(super) fn drawn_as_boxes(registry: &BlockRegistry, block: BlockId) -> bool {
    block != BlockId::AIR && !registry.selection(block).is_full()
}

/// Whether the face of cutout `block` at chunk-local cell `p` looking along `normal` is culled
/// by its own kind (ADR 0022 amendment of 2026-12-21: the owner's choice,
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
/// half its bottom) hides the faces those touch, never AO.
pub(super) fn occludes_all(registry: &BlockRegistry, block: BlockId) -> bool {
    registry.occluded_faces(block) == crate::shape::ALL_FACES
}

/// The faces of the cell at `p` that hide the neighbour face they touch: its block's (all six
/// when its holes are closed, [`PaddedChunk::from_afar`]), or a mixed cell's parts together (two
/// halves filling the cell hide all six).
pub(super) fn hidden_faces(registry: &BlockRegistry, padded: &PaddedChunk, p: [i32; 3]) -> u8 {
    let cell = padded.cell(p);
    if cell.is_mixed() {
        registry.cell_occluded_faces(cell)
    } else if padded.is_filled(cell.first, p) {
        crate::shape::ALL_FACES
    } else {
        registry.occluded_faces(cell.first)
    }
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
    // A uniform chunk of a block hiding all its faces: none shows (a uniform chunk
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

#[cfg(test)]
mod tests;
