//! The cells whose look has a free model (ADR 0076): both meshers list them beside the mesh, with
//! how each stands and which of its sides its neighbours cover, and the client draws their quads
//! in a mesh of their own.

use std::convert::Infallible;

use super::moving::cell_light;
use super::{ChunkMesh, PaddedChunk, add, hidden_faces, vertex_light};
use crate::BlockId;
use crate::appearance::{BlockAppearances, MAX_CHUNK_MODEL_QUADS, Moved};
use crate::registry::{BlockRegistry, Links};
use crate::shape::ALL_FACES;
use crate::spatial::coords::LocalPos;
use crate::spatial::face::Face;

/// A cell that shows its block's model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModelCell {
    pub cell: LocalPos,
    pub block: BlockId,
    /// Red, green, blue block light and sky light, as a vertex's.
    pub light: [u8; 4],
    /// Moved and turned by its position; a turn finer than a quarter's is in the model's own
    /// quads already, never here.
    pub moved: Moved,
    /// The sides its neighbours cover, a bit each (`1 << Face as u8`).
    pub hidden: u8,
    /// How a wire goes to its sides (ADR 0075), and by which others carry into a block that carries
    /// ([`BlockRegistry::drawn_links`]); none of any other block.
    pub links: Links,
}

/// The models a chunk shows.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ChunkModels {
    /// In their order in the chunk.
    pub cells: Vec<ModelCell>,
    /// The quads drawn of them, at most [`MAX_CHUNK_MODEL_QUADS`].
    pub quads: usize,
    /// A block that shows its selection boxes for want of room, when there is one.
    pub left_out: Option<BlockId>,
}

/// Lists the cell at chunk-local `p` when its block has a model, unless nothing is seen of it (the
/// six cells beside it hide it) or it is a mixed cell, whose two parts are drawn as they stand.
/// `false`: the chunk has no room left for it, and its boxes are to be drawn instead.
pub(super) fn list(
    mesh: &mut ChunkMesh,
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    p: [i32; 3],
) -> bool {
    let cell = padded.cell(p);
    let (block, looks) = (cell.first, appearances.models());
    if cell.is_mixed() || !looks.has(block) {
        return true;
    }
    let moved = Moved {
        sixteenths: 0,
        ..appearances.moved(block, padded.block_pos(p))
    };
    let hidden = Face::ALL
        .into_iter()
        .filter(|face| {
            let beside = hidden_faces(registry, padded, add(p, face.offset()));
            beside & 1 << face.opposite() as u8 != 0
        })
        .fold(0, |bits, face| bits | 1 << face as u8);
    if hidden == ALL_FACES && looks.is_inside(block, moved) {
        return true;
    }
    let around = |offset| Ok::<_, Infallible>(Some(padded.cell(add(p, offset))));
    let Ok(links) = registry.drawn_links(block, around);
    let quads = looks.faces(block, moved, hidden, links).count();
    let models = &mut mesh.models;
    if models.quads + quads > MAX_CHUNK_MODEL_QUADS {
        models.left_out.get_or_insert(block);
        return false;
    }
    // A cell of the chunk: 0 to 31.
    let [x, y, z] = p.map(|c| c as u16);
    if let Some(local) = LocalPos::new(x, y, z) {
        models.quads += quads;
        models.cells.push(ModelCell {
            cell: local,
            block,
            light: vertex_light(cell_light(padded, registry, p)),
            moved,
            hidden,
            links,
        });
    }
    true
}
