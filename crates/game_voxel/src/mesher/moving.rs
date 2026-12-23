//! The cells whose look has moving parts (ADR 0059): both meshers list them beside the mesh, and
//! draw nothing of those parts. The client puts each part's boxes where they are, so the mesh of a
//! chunk stays as it is while they move.

use super::{ChunkMesh, PaddedChunk, add, hidden_faces, vertex_light};
use crate::appearance::{BlockAppearances, moving_phase};
use crate::chunk::storage::BlockId;
use crate::registry::{BlockFlags, BlockRegistry};
use crate::spatial::coords::LocalPos;
use crate::spatial::raycast::Face;

/// A cell whose block has moving parts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MovingCell {
    pub cell: LocalPos,
    pub block: BlockId,
    /// Red, green, blue block light and sky light, as a vertex's.
    pub light: [u8; 4],
    /// Its share of a scattered clip, below [`MOVING_PHASES`](crate::MOVING_PHASES).
    pub phase: u8,
}

/// Lists the cell at chunk-local `p` when its block has moving parts, unless none is seen (the
/// six cells beside it hide them) or it is a mixed cell: its two parts are drawn as they stand.
/// Lit as a box is, by its own cell; a block that is dark inside, by the brightest cell beside it,
/// where its parts come out.
pub(super) fn list(
    mesh: &mut ChunkMesh,
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    p: [i32; 3],
) {
    let cell = padded.cell(p);
    if cell.is_mixed() || appearances.moving().of(cell.first).is_empty() {
        return;
    }
    if appearances.moving().is_inner(cell.first)
        && Face::ALL.into_iter().all(|face| {
            let beside = hidden_faces(registry, padded, add(p, face.offset()));
            beside & (1 << face.opposite() as u8) != 0
        })
    {
        return;
    }
    let mut light = padded.light(p);
    if registry.is(cell.first, BlockFlags::OPAQUE) {
        for face in Face::ALL {
            let beside = padded.light(add(p, face.offset()));
            for (channel, level) in light.iter_mut().zip(beside) {
                *channel = (*channel).max(level);
            }
        }
    }
    // A cell of the chunk: 0 to 31.
    let [x, y, z] = p.map(|c| c as u16);
    if let Some(local) = LocalPos::new(x, y, z) {
        mesh.moving.push(MovingCell {
            cell: local,
            block: cell.first,
            light: vertex_light(light),
            phase: moving_phase(padded.block_pos(p)),
        });
    }
}
