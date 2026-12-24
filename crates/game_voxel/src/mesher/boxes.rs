//! Draws the blocks that are not whole cells: the faces of the boxes of their selection shape,
//! those a neighbour or the branch itself hides left out.

use super::joins::{covered_by_a_join, face_texture, joined_texture};
use super::mesh::{ChunkMesh, quad_indices};
use super::{FACES, PaddedChunk, add, hidden_faces, vertex_light};
use crate::appearance::{BlockAppearances, Moved};
use crate::chunk::storage::BlockId;
use crate::registry::BlockRegistry;
use crate::shape::ShapeVariant;
use crate::spatial::raycast::Face;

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
pub(crate) fn push_boxes(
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
pub(super) fn inside_the_branch(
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
pub(super) fn axis_index(v: [i32; 3]) -> usize {
    v.iter().position(|&c| c != 0).unwrap_or(0)
}

/// [`tex_coord`](super::tex_coord) of a corner at a fractional `offset` (in blocks, each coordinate 0 to 1) from
/// the block's minimum corner.
pub(super) fn tex_coord_fraction(offset: [f32; 3], axis: [i32; 3]) -> f32 {
    let start = if axis.iter().sum::<i32>() < 0 {
        1.0
    } else {
        0.0
    };
    offset[0] * axis[0] as f32 + offset[1] * axis[1] as f32 + offset[2] * axis[2] as f32 + start
}
