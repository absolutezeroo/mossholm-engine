//! The free models of blocks' looks (ADR 0076, `model` in an appearance file): thin sheets and
//! boxes turned by any angle. A chunk's are a mesh of their own, drawn with the cutout material,
//! so that they may stop being drawn far away ([`DrawnUntil`]) without its cubes being meshed
//! again. A vertex names one corner in a table of every model's ([`table`]), which the terrain's
//! vertex shader puts in its cell: it is as small as a cube's.
//!
//! A look alone, as `moving` is; the far view draws none.

pub mod table;

use bevy::math::Vec3A;
use bevy::prelude::*;
use bevy::shape::Aabb3d;
use game_voxel::{
    ChunkPos,
    appearance::{BlockAppearances, MODEL_UNITS, ModelCorner, Moved},
    mesher::{ChunkModels, ModelCell},
};

use super::chunks::packed_mesh;
use super::moving::quads::CORNER_ORDER;
use super::vertex::model::ModelVertex;

/// How many chunks away from the camera's a chunk's models are drawn; `None`: as far as the chunk
/// is. Written with their mesh, read by `terrain::sight`.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct DrawnUntil(pub Option<u16>);

impl DrawnUntil {
    /// Whether what is in `chunk` is still drawn for a camera in `camera`.
    #[must_use]
    pub fn reaches(self, chunk: ChunkPos, camera: ChunkPos) -> bool {
        let Self(Some(until)) = self else {
            return true;
        };
        let away = [
            (chunk.x, camera.x),
            (chunk.y, camera.y),
            (chunk.z, camera.z),
        ]
        .map(|(a, b)| u64::from(a.abs_diff(b)).pow(2));
        away.into_iter().fold(0, u64::saturating_add) <= u64::from(until).pow(2)
    }
}

/// The models of a chunk, ready for the scene.
#[derive(Debug)]
pub struct ModelMesh {
    pub mesh: Mesh,
    /// As far as the farthest of them.
    pub until: DrawnUntil,
}

impl ModelMesh {
    /// The mesh of `models`, listed with `looks`; `None` without a quad to draw.
    #[must_use]
    pub fn new(models: &ChunkModels, looks: &BlockAppearances) -> Option<Self> {
        let mut quads = ModelQuads::with_room_for(models.quads);
        // One that says nothing is drawn everywhere: `None` before the farthest. One nothing is drawn of,
        // as what is around it goes, asks for nothing.
        let mut until = Some(0);
        for cell in &models.cells {
            let before = quads.vertices.len();
            quads.push(cell, looks);
            if quads.vertices.len() > before {
                let own = looks.models().until(cell.block);
                until = until.zip(own).map(|(farthest, own)| farthest.max(own));
            }
        }
        let bounds = quads.bounds?;
        Some(Self {
            mesh: packed_mesh(quads.vertices, quads.indices, Some(bounds)),
            until: DrawnUntil(until),
        })
    }
}

/// The quads of some models: four vertices each, and the two triangles of each side drawn.
#[derive(Default, Debug)]
struct ModelQuads {
    vertices: Vec<[u32; 3]>,
    indices: Vec<u32>,
    /// All they cover, in blocks from the chunk's corner.
    bounds: Option<Aabb3d>,
}

impl ModelQuads {
    fn with_room_for(quads: usize) -> Self {
        Self {
            vertices: Vec::with_capacity(4 * quads),
            // Nearly all are seen from both sides.
            indices: Vec::with_capacity(12 * quads),
            bounds: None,
        }
    }

    fn push(&mut self, cell: &ModelCell, looks: &BlockAppearances) {
        let models = looks.models();
        let tint = looks.tint_number(cell.block);
        for face in models.faces(cell.block, cell.moved, cell.hidden, cell.links) {
            let Some(quad) = models.quads().get(usize::from(face.quad)) else {
                continue;
            };
            // At most `MAX_CHUNK_MODEL_QUADS` quads.
            let first = self.vertices.len() as u32;
            for (corner, number) in quad.corners.iter().zip(4 * face.quad..) {
                let vertex = ModelVertex {
                    cell: cell.cell,
                    corner: number,
                    texture: face.texture,
                    tint,
                    light: cell.light,
                    moved: cell.moved,
                };
                self.vertices.push(vertex.pack());
                self.cover(drawn_at(cell, corner));
            }
            self.indices.extend(CORNER_ORDER.map(|at| first + at));
            if face.both_sides {
                let back = CORNER_ORDER.iter().rev();
                self.indices.extend(back.map(|at| first + at));
            }
        }
    }

    fn cover(&mut self, at: Vec3A) {
        self.bounds = Some(
            self.bounds
                .map_or(Aabb3d { min: at, max: at }, |bounds| Aabb3d {
                    min: bounds.min.min(at),
                    max: bounds.max.max(at),
                }),
        );
    }
}

/// Where `corner` of the model in `cell` is drawn, in blocks from the chunk's corner:
/// `terrain.wesl`'s `place_model`.
fn drawn_at(cell: &ModelCell, corner: &ModelCorner) -> Vec3A {
    let Moved {
        by, quarter_turns, ..
    } = cell.moved;
    let mut at = Vec3A::from_array(corner.at.map(|at| f32::from(at) / f32::from(MODEL_UNITS)));
    for _ in 0..quarter_turns % 4 {
        at = Vec3A::new(at.z, at.y, 1.0 - at.x);
    }
    let cell = [cell.cell.x(), cell.cell.y(), cell.cell.z()].map(f32::from);
    Vec3A::from_array(cell) + at + Vec3A::from_array(by.map(f32::from)) / 16.0
}

#[cfg(test)]
mod tests;
