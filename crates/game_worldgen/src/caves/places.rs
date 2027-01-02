//! Where a part of the caves is told to be (`where`, `also`): a field read at the corners of squares of 16 blocks,
//! aligned on the world as the rocks' (`crate::rocks`), and straight between. A block column has one answer, whichever
//! chunk asks.

use game_voxel::CHUNK_SIZE;

use crate::density::lerp;
use crate::fields::{Mask, holds};

/// Side of a square, in blocks; a chunk's is a multiple of it.
const SQUARE: i32 = 16;

/// What `sample` gives at the corners of the squares of `step` blocks around an area, straight between them: by block
/// column, row by row. The area is `side` columns wide and begins `first` blocks from `corner` along x and z; `corner`
/// is a square's own, and `step` a power of two.
pub(super) fn straight(
    corner: (i32, i32),
    first: i32,
    side: usize,
    step: i32,
    sample: impl FnOnce(&[(i32, i32)]) -> Vec<f32>,
) -> Vec<f32> {
    let low = first.div_euclid(step);
    // The corner past the last column.
    let high = (first + side as i32 - 1).div_euclid(step) + 1;
    let nodes = (high - low + 1) as usize;
    let places: Vec<(i32, i32)> = (low..=high)
        .flat_map(|iz| (low..=high).map(move |ix| (ix, iz)))
        .map(|(ix, iz)| (corner.0 + ix * step, corner.1 + iz * step))
        .collect();
    let sampled = sample(&places);
    let at = |ix: usize, iz: usize| sampled.get(ix + nodes * iz).copied().unwrap_or(-1.0);
    // The square a column is in, and how far across it.
    let along = |of: usize| {
        let from_node = first + of as i32 - low * step;
        // Halves, quarters..: exact.
        let share = (from_node % step) as f32 / step as f32;
        ((from_node / step) as usize, share)
    };
    (0..side * side)
        .map(|i| {
            let ((ix, fx), (iz, fz)) = (along(i % side), along(i / side));
            let near = lerp(at(ix, iz), at(ix + 1, iz), fx);
            let far = lerp(at(ix, iz + 1), at(ix + 1, iz + 1), fx);
            lerp(near, far, fz)
        })
        .collect()
}

/// Which columns of that area `mask` holds, `None` when it holds them all without being asked.
pub(super) fn held(
    mask: &Mask,
    corner: (i32, i32),
    first: i32,
    side: usize,
) -> Option<Box<[bool]>> {
    match mask {
        Mask::Everywhere => None,
        Mask::Nowhere => Some(vec![false; side * side].into()),
        Mask::Where(field) => {
            let values = straight(corner, first, side, SQUARE, |places| {
                let values = field.over(places).into_iter();
                values.map(|[value]| value).collect()
            });
            Some(values.into_iter().map(holds).collect())
        }
    }
}

/// [`held`] over the chunk column whose corner is `corner`: by block column, `x + 32 z`.
pub(super) fn held_in_chunk(mask: &Mask, corner: (i32, i32)) -> Option<Box<[bool]>> {
    held(mask, corner, 0, CHUNK_SIZE as usize)
}

/// [`held`] over the block columns from `from` to `to`, both in it, row by row: the same answers, whatever the area.
pub(super) fn held_between(mask: &Mask, from: (i32, i32), to: (i32, i32)) -> Option<Box<[bool]>> {
    let corner = (
        from.0.div_euclid(SQUARE) * SQUARE,
        from.1.div_euclid(SQUARE) * SQUARE,
    );
    let (first, last) = (
        (from.0 - corner.0, from.1 - corner.1),
        (to.0 - corner.0, to.1 - corner.1),
    );
    let side = last.0.max(last.1).max(0) as usize + 1;
    let all = held(mask, corner, 0, side)?;
    let columns = (first.1..=last.1).flat_map(|z| (first.0..=last.0).map(move |x| (x, z)));
    let of = |(x, z): (i32, i32)| all.get(x as usize + side * z as usize) == Some(&true);
    Some(columns.map(of).collect())
}

#[cfg(test)]
mod tests;
