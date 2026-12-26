//! The naive mesher, one quad per visible face: the reference the greedy one is checked against.

use super::boxes::push_boxes;
use super::buried::Buried;
use super::joins::{face_texture, hidden_by_a_join, joined_texture};
use super::mesh::{ChunkMesh, quad_indices};
use super::{
    FACES, FaceAxes, PaddedChunk, add, corner_shading, culled_by_its_kind, drawn_as_boxes, fluid,
    hidden_faces, models, moving, tex_coord,
};
use crate::appearance::BlockAppearances;
use crate::chunk::storage::BlockId;
use crate::registry::BlockRegistry;
use crate::spatial::coords::LocalPos;

/// Meshes every non-air block of `padded`: as a cube, or as its selection boxes when it is not
/// a whole cell ([`push_boxes`]). A face is hidden only by a neighbour that occludes
/// the face it touches (an opaque cube hides every face against it, a bottom half only the face
/// under its bottom), and only blocks occluding all their faces darken the AO, so a non-opaque
/// block shows the faces behind it. Ids missing from `registry` are opaque cubes. Each face
/// takes its texture from `appearances` (the missing texture for an id without one); a face
/// listed in its `random_rotation` gets [`FaceFlags::RANDOM_ROTATION`](crate::appearance::FaceFlags::RANDOM_ROTATION) and unrotated UVs:
/// the terrain shader turns it by [`random_quarter_turns`] of the block's world position
/// (ADR 0022, amendment of 2026-12-09), so the mesh does not depend on the position hash. The
/// moving parts of a look and its free model are only listed ([`ChunkMesh::moving`],
/// [`ChunkMesh::models`]), beside its shape or, when they are the whole of it, in place of it.
///
/// [`random_quarter_turns`]: crate::appearance::random_quarter_turns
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
    let mut mesh = ChunkMesh {
        from_afar: padded.is_from_afar(),
        ..ChunkMesh::default()
    };
    let buried = Buried::of(padded, registry, appearances);
    let is_buried = |p| buried.as_ref().is_some_and(|buried| buried.holds(p));
    for local in LocalPos::all() {
        let p = [local.x(), local.y(), local.z()].map(i32::from);
        let cell = padded.cell(p);
        let block = cell.first;
        if block == BlockId::AIR {
            continue;
        }
        // A mixed cell: each part drawn as its own boxes, with its own look.
        if cell.is_mixed() {
            if is_buried(p) {
                continue;
            }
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
        let has_room = models::list(&mut mesh, padded, registry, appearances, p);
        let hides_shape = appearances.hides_shape(block);
        if hides_shape && has_room {
            continue;
        }
        if !hides_shape && is_buried(p) {
            continue;
        }
        if hides_shape || drawn_as_boxes(registry, block) {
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
                || is_buried(front)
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
