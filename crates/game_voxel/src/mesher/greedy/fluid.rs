//! The fluid layer's faces merged (ADR 0047, step W3): the surface `mesher/fluid.rs`
//! defines, found with bit columns and merged slice by slice as the blocks' faces are, one
//! fluid type at a time. A still sea's top is then one quad a chunk under even light, where a
//! quad per cell would be 1,024.
//!
//! Why equal keys draw what the reference draws: a side cut at its surface never has the same
//! fluid above, so it merges along the horizontal only; faces merge only when level and at one
//! height (the key holds it), a leaning one is pushed alone; and the smooth light of coplanar faces agrees on the corners they share, as in
//! `greedy.rs`.

use super::{
    COLUMNS, ChunkMesh, Columns, FACES, INTERIOR, OTHER_AXES, PaddedChunk, SIDE, SIZE, axis_of,
    column, merge_slice,
};
use crate::appearance::BlockAppearances;
use crate::chunk::storage::BlockId;
use crate::light::Light;
use crate::mesher::fluid::{Body, FluidFace, fluid_face, fluid_type, push_fluid_quad};
use crate::registry::{BlockRegistry, BlockType};
use crate::spatial::raycast::Face;

/// Appends the faces of `padded`'s fluids to `mesh`, merged. `columns` and `uniform` as the
/// blocks' faces use them.
pub(super) fn push_greedy(
    mesh: &mut ChunkMesh,
    padded: &PaddedChunk,
    columns: &Columns,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
    uniform: Option<Light>,
) {
    for (kind, cells) in fluid_columns(padded, registry) {
        let body = Body {
            padded,
            registry,
            kind,
        };
        for axes in &FACES {
            let normal = axes.face.offset();
            let n = axis_of(normal);
            let (ua, va) = (axis_of(axes.u), axis_of(axes.v));
            let [a, b] = OTHER_AXES[n];
            let mut visible = vec![0_u64; SIZE * SIZE];
            let mut any = 0_u64;
            for qb in 1..=SIZE {
                for qa in 1..=SIZE {
                    let mut q = [0; 3];
                    (q[a], q[b]) = (qa, qb);
                    let index = column(n, q);
                    // What hides a face from the cell in front: the same fluid, and but for a
                    // top (inside its cell) a block occluding the face it touches.
                    let mut hiding = cells[n][index];
                    if axes.face != Face::PosY {
                        hiding |= columns.covering[axes.face.opposite() as usize][index];
                    }
                    let front = if normal[n] > 0 {
                        hiding >> 1
                    } else {
                        hiding << 1
                    };
                    let own = columns.covering[axes.face as usize][index];
                    let bits = cells[n][index] & !front & !own & INTERIOR;
                    visible[(qb - 1) * SIZE + (qa - 1)] = bits;
                    any |= bits;
                }
            }
            let mut keys = vec![FluidFace::default(); SIZE * SIZE];
            while any != 0 {
                let bit = any.trailing_zeros() as usize;
                any &= any - 1;
                let mut rows = [0_u32; SIZE];
                for qb in 1..=SIZE {
                    for qa in 1..=SIZE {
                        if visible[(qb - 1) * SIZE + (qa - 1)] >> bit & 1 == 0 {
                            continue;
                        }
                        let mut q = [0; 3];
                        (q[a], q[b], q[n]) = (qa, qb, bit);
                        let p = q.map(|c| c as i32 - 1);
                        let (u, v) = (q[ua] - 1, q[va] - 1);
                        let fluid = padded.fluid(p);
                        let opaque = |c| columns.is_opaque(c);
                        let face = fluid_face(body, appearances, axes, p, fluid, opaque, uniform);
                        if face.is_against(axes.face) && body.is_covered(p) {
                            continue;
                        }
                        if face.is_level() {
                            rows[v] |= 1 << u;
                            keys[v * SIZE + u] = face;
                        } else {
                            push_fluid_quad(mesh, axes, p, [1, 1], fluid, face);
                        }
                    }
                }
                merge_slice(&mut rows, &keys, |[u, v], size, key| {
                    let mut origin = [0; 3];
                    origin[n] = bit as i32 - 1;
                    origin[ua] = u as i32;
                    origin[va] = v as i32;
                    push_fluid_quad(mesh, axes, origin, size, padded.fluid(origin), key);
                });
            }
        }
    }
}

/// Each fluid type of the sample (the order they are met in) with its cells as bit columns
/// along each axis, laid out as [`Columns`]'. Usually one type, or none.
fn fluid_columns(
    padded: &PaddedChunk,
    registry: &BlockRegistry,
) -> Vec<(BlockType, [Vec<u64>; 3])> {
    let mut found: Vec<(BlockType, [Vec<u64>; 3])> = Vec::new();
    // Runs of one fluid (or of none) are the rule: one lookup per run.
    let mut last: (BlockId, Option<usize>) = (BlockId::AIR, None);
    for (i, &fluid) in padded.fluids.iter().enumerate() {
        if last.0 != fluid {
            let slot = fluid_type(registry, fluid).map(|kind| {
                found
                    .iter()
                    .position(|(known, _)| *known == kind)
                    .unwrap_or_else(|| {
                        found.push((kind, std::array::from_fn(|_| vec![0; COLUMNS])));
                        found.len() - 1
                    })
            });
            last = (fluid, slot);
        }
        let Some((_, cells)) = last.1.and_then(|slot| found.get_mut(slot)) else {
            continue;
        };
        // `PaddedChunk` order: x fastest, then z, then y.
        let q = [i % SIDE, i / COLUMNS, i / SIDE % SIDE];
        for (axis, columns) in cells.iter_mut().enumerate() {
            columns[column(axis, q)] |= 1 << q[axis];
        }
    }
    found
}
