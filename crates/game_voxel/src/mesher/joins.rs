//! The texture of a face, and what joining blocks change of it: the tile their neighbours choose,
//! and the faces two of them hide between each other.

use super::{FaceAxes, PaddedChunk, add, direction_face, hidden_faces, scale};
use crate::appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture, Moved};
use crate::chunk::storage::BlockId;
use crate::registry::BlockRegistry;
use crate::spatial::raycast::Face;
use crate::tiles::{JoinedSides, Joins, SIDE_STEPS, Tiled};

/// Texture of `face` of a block drawn as `appearance`, with [`FaceFlags::RANDOM_ROTATION`]
/// added when the face is listed in its `random_rotation`.
pub(super) fn face_texture(appearance: &BlockAppearance, face: Face) -> FaceTexture {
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
pub(super) fn joined_texture(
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
pub(crate) fn hidden_by_a_join(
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
        &crate::shape::Box16::FULL,
    )
}

/// The same for the face along `normal` of `one`, a box of `block` that reaches its cell's side
/// there: hidden when a box of the joined block in front touches all of it. Never by a block whose
/// shape or place this does not read (one its neighbours shape, one drawn beside its place).
pub(super) fn covered_by_a_join(
    registry: &BlockRegistry,
    padded: &PaddedChunk,
    appearances: &BlockAppearances,
    p: [i32; 3],
    normal: [i32; 3],
    block: BlockId,
    one: &crate::shape::Box16,
) -> bool {
    let Some(joins) = appearances.joins(block).filter(|joins| !joins.inner_faces) else {
        return false;
    };
    let front = padded.cell(add(p, normal));
    if front.is_mixed() || !joins.joins(front.first) {
        return false;
    }
    // Its shape is not drawn, only its moving parts or its model are.
    if appearances.hides_shape(front.first) {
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
fn touches_all_of(other: &crate::shape::Shape, one: &crate::shape::Box16, face: Face) -> bool {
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
