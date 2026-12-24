//! The faces of the fluid layer (ADR 0047, step W3), shared by both meshers: which faces
//! of a fluid cell show, what their vertices carry, and the reference that emits them one cell
//! at a time ([`push_naive`]; the greedy one is `greedy/fluid.rs`).
//!
//! - A face between two cells of the same fluid type is never drawn, whatever their levels.
//! - A side or the bottom is hidden by what hides a cube's face there (the neighbour block
//!   occluding the face it touches), and by the fluid's own cell when the block standing in the
//!   fluid occludes that side: its own face is drawn on the same plane.
//! - The top lies inside the cell, at the fluid's [surface](crate::FluidState::surface): only
//!   the same fluid above, or a block of its own cell occluding the top, hides it. Under
//!   another block the gap over the surface is seen from the side, so it stays drawn, unless the
//!   fluid fills its cell up to it ([`FluidFace::is_against`]).
//! - Fluids neither darken the AO of the blocks around nor take any: their corners are open.
//! - Light is smooth, read in front of the face like a cube's (so a surface takes the open
//!   air's light, not its own cell's capped sky), or the fluid's own cell's when the cell in
//!   front is closed; never below what the fluid itself emits.
//! - A surface leans between its corners' heights and its texture runs along its flow (step W8,
//!   `fluid/slope.rs`), a side ends at the two corners over it. A leaning face is one cell's
//!   quad in both meshers: only level ones merge.

mod slope;

pub(super) use slope::Body;

use super::boxes::{axis_index, tex_coord_fraction};
use super::joins::face_texture;
use super::mesh::quad_indices;
use super::{
    ChunkMesh, FACES, FaceAxes, PaddedChunk, add, corner_shading, hidden_faces, scale, vertex_light,
};
use crate::appearance::{BlockAppearances, FaceTexture};
use crate::chunk::storage::BlockId;
use crate::light::Light;
use crate::registry::{BlockRegistry, BlockType};
use crate::shape::GRID;
use crate::spatial::coords::LocalPos;
use crate::spatial::raycast::Face;

/// Everything a fluid face's vertices carry apart from their place in the plane: the greedy
/// mesher merges the faces of one fluid type with equal keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) struct FluidFace {
    texture: FaceTexture,
    tint: [u8; 3],
    lights: [[u8; 4]; 4],
    /// Where each corner of the face ends in its cell, in sixteenths from its bottom, in the
    /// quad's order: 0 for a corner at the bottom, [`GRID`] at the top of a full cell.
    heights: [u8; 4],
}

impl FluidFace {
    /// Whether it is the surface of a fluid that fills its cell: hidden by a block that covers it.
    pub fn is_against(&self, face: Face) -> bool {
        face == Face::PosY && self.heights == [GRID; 4]
    }

    /// Whether its upper edge, or its whole surface, is level: only then may it merge.
    pub fn is_level(&self) -> bool {
        let mut upper = self.heights.iter().filter(|&&height| height > 0);
        let first = upper.next();
        upper.all(|height| Some(height) == first)
    }
}

/// The fluid type of `fluid` when the mesher draws it: a fluid state of a typed registry.
pub(super) fn fluid_type(registry: &BlockRegistry, fluid: BlockId) -> Option<BlockType> {
    if fluid == BlockId::AIR {
        return None;
    }
    registry.fluid(fluid)?;
    registry.block_type(fluid)
}

/// What the face `axes` of the `fluid` cell `p` of `body` carries; `opaque` and `uniform` as [`corner_shading`] takes them.
pub(super) fn fluid_face(
    body: Body<'_>,
    appearances: &BlockAppearances,
    axes: &FaceAxes,
    p: [i32; 3],
    fluid: BlockId,
    opaque: impl Fn([i32; 3]) -> bool,
    uniform: Option<Light>,
) -> FluidFace {
    let Body {
        padded, registry, ..
    } = body;
    let appearance = appearances.get(fluid);
    let front = add(p, axes.face.offset());
    let mut lights = if opaque(front) {
        [vertex_light(padded.light(p)); 4]
    } else {
        corner_shading(axes, front, opaque, padded, uniform).1
    };
    let [r, g, b] = registry.emission(fluid).channels();
    let own = vertex_light([r, g, b, 0]);
    for light in &mut lights {
        for (channel, own) in light.iter_mut().zip(own) {
            *channel = (*channel).max(own);
        }
    }
    let mut texture = face_texture(&appearance, axes.face);
    let still = axes.face == Face::PosY && body.is_still(p);
    // The sides run down, as the texture stands; a surface runs only where it flows.
    let runs = match axes.face {
        Face::NegY => None,
        Face::PosY if still => None,
        Face::PosY => body.flow(p),
        _ => Some(0),
    };
    if let (Some(layer), Some(direction)) = (appearances.fluid(fluid).flow, runs) {
        texture.layer = layer;
        if axes.face == Face::PosY {
            texture.flags = texture.flags.with_flow(direction);
        }
    }
    let heights = if axes.face == Face::NegY {
        [0; 4]
    } else if still {
        [body.level(p).unwrap_or(GRID); 4]
    } else {
        let corners = body.corners(p);
        quad_corners(axes, [1, 1]).map(|[x, y, z]| {
            if y == 0 {
                0
            } else {
                corners[usize::from(x > 0)][usize::from(z > 0)]
            }
        })
    };
    FluidFace {
        texture,
        tint: appearance.tint,
        lights,
        heights,
    }
}

/// The corners of a face of `[w, h]` cells from its first cell's lower corner, in the quad's
/// order.
fn quad_corners(axes: &FaceAxes, [w, h]: [i32; 2]) -> [[i32; 3]; 4] {
    let base = axes.face.offset().map(|c| c.max(0));
    let (du, dv) = (scale(axes.u, w), scale(axes.v, h));
    [base, add(base, du), add(base, add(du, dv)), add(base, dv)]
}

/// Appends the quad of `size` = (w, h) cells along the face's (u, v) axes, whose first cell
/// (minimum u and v) is `origin`, corners in the cube faces' order. The top edge of a side and
/// the plane of a top follow the face's heights; texture coordinates stay the position in the
/// cells, so a side cut at its surface shows its texture's lower part.
pub(super) fn push_fluid_quad(
    mesh: &mut ChunkMesh,
    axes: &FaceAxes,
    origin: [i32; 3],
    [w, h]: [i32; 2],
    fluid: BlockId,
    face: FluidFace,
) {
    let normal = axes.face.offset();
    let extent = add(scale(axes.u, w), scale(axes.v, h));
    // Cells the quad spans upward (1 for a top or a bottom), so its surface is in the last one.
    let layers = extent[1].max(1);
    // Fewer than 2^32 vertices per chunk (at most 6 faces × 4 × 32768, twice).
    let first = mesh.positions.len() as u32;
    let corners = quad_corners(axes, [w, h]).into_iter().zip(face.heights);
    for ((corner, height), light) in corners.zip(face.lights) {
        let mut offset = corner.map(|c| c as f32);
        if corner[1] > 0 {
            offset[1] = (layers - 1) as f32 + f32::from(height) / f32::from(GRID);
        }
        mesh.positions
            .push(std::array::from_fn(|i| origin[i] as f32 + offset[i]));
        mesh.normals.push(normal.map(|c| c as f32));
        let along = |axis: [i32; 3]| {
            // A negative axis enters at the quad's far side: whole cells more than one cell's.
            let cells = extent[axis_index(axis)].max(1) - 1;
            let far = axis.iter().sum::<i32>() < 0;
            tex_coord_fraction(offset, axis) + if far { cells as f32 } else { 0.0 }
        };
        mesh.uvs.push([along(axes.tex_u), along(axes.tex_v)]);
        mesh.ao.push(3);
        mesh.light.push(light);
        mesh.blocks.push(fluid);
        mesh.textures.push(face.texture);
    }
    mesh.indices
        .extend(quad_indices([3; 4], face.lights).map(|i| first + i));
}

/// The reference: every visible face of every fluid cell as its own quad, read cell by cell.
pub(super) fn push_naive(
    mesh: &mut ChunkMesh,
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) {
    if padded.fluids.is_empty() {
        return;
    }
    let opaque = |p: [i32; 3]| hidden_faces(registry, padded, p) == crate::shape::ALL_FACES;
    for local in LocalPos::all() {
        let p = [local.x(), local.y(), local.z()].map(i32::from);
        let fluid = padded.fluid(p);
        let Some(own_type) = fluid_type(registry, fluid) else {
            continue;
        };
        let same = |at: [i32; 3]| fluid_type(registry, padded.fluid(at)) == Some(own_type);
        let body = Body {
            padded,
            registry,
            kind: own_type,
        };
        let own_cover = hidden_faces(registry, padded, p);
        for axes in &FACES {
            let front = add(p, axes.face.offset());
            let covered = axes.face != Face::PosY
                && hidden_faces(registry, padded, front) & (1 << axes.face.opposite() as u8) != 0;
            if same(front) || covered || own_cover & (1 << axes.face as u8) != 0 {
                continue;
            }
            let face = fluid_face(body, appearances, axes, p, fluid, opaque, None);
            if face.is_against(axes.face) && body.is_covered(p) {
                continue;
            }
            push_fluid_quad(mesh, axes, p, [1, 1], fluid, face);
        }
    }
}
