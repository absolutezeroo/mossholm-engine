//! Where a part of the caves is told to be (`where`, `also`): a field read at the corners of squares of 16 blocks,
//! aligned on the world as the rocks' (`crate::rocks`), and straight between. A block column has one answer, whichever
//! chunk asks.

use game_voxel::CHUNK_SIZE;

use crate::density::{SQUARE, between};
use crate::fields::{Mask, holds};

/// What `sample` gives at the corners of the squares of `step` blocks around the block columns from `from` to `to`,
/// straight between them: both in it, row by row. The squares are aligned on the world, `step` a power of two.
pub(super) fn straight(
    from: (i32, i32),
    to: (i32, i32),
    step: i32,
    sample: impl FnOnce(&[(i32, i32)]) -> Vec<f32>,
) -> Vec<f32> {
    let low = (
        from.0 - from.0.rem_euclid(step),
        from.1 - from.1.rem_euclid(step),
    );
    // To the corner past the last column.
    let corners = ((to.0 - low.0) / step + 2, (to.1 - low.1) / step + 2);
    let places: Vec<(i32, i32)> = (0..corners.1)
        .flat_map(|iz| (0..corners.0).map(move |ix| (low.0 + ix * step, low.1 + iz * step)))
        .collect();
    let sampled = sample(&places);
    let at = |ix: usize, iz: usize| {
        let of = ix + corners.0 as usize * iz;
        sampled.get(of).copied().unwrap_or(-1.0)
    };
    // The square a column is in, and how far across it: halves, quarters.., exact.
    let along = |v: i32| ((v / step) as usize, (v % step) as f32 / step as f32);
    (from.1..=to.1)
        .flat_map(|z| (from.0..=to.0).map(move |x| (x, z)))
        .map(|(x, z)| {
            let ((ix, fx), (iz, fz)) = (along(x - low.0), along(z - low.1));
            let around = [(0, 0), (1, 0), (0, 1), (1, 1)];
            between(around.map(|(dx, dz)| at(ix + dx, iz + dz)), (fx, fz))
        })
        .collect()
}

/// Which block columns from `from` to `to` `mask` holds, both in it, row by row; `None` when it holds them all without
/// being asked.
pub(super) fn held(mask: &Mask, from: (i32, i32), to: (i32, i32)) -> Option<Box<[bool]>> {
    match mask {
        Mask::Everywhere => None,
        Mask::Nowhere => {
            let columns = (to.0 - from.0 + 1) * (to.1 - from.1 + 1);
            Some(vec![false; columns.max(0) as usize].into())
        }
        Mask::Where(field) => {
            let values = straight(from, to, SQUARE, |places| {
                let values = field.over(places).into_iter();
                values.map(|[value]| value).collect()
            });
            Some(values.into_iter().map(holds).collect())
        }
    }
}

/// [`held`] over the chunk column whose corner is `corner`: by block column, `x + 32 z`.
pub(super) fn held_in_chunk(mask: &Mask, corner: (i32, i32)) -> Option<Box<[bool]>> {
    let last = CHUNK_SIZE - 1;
    held(mask, corner, (corner.0 + last, corner.1 + last))
}

#[cfg(test)]
mod tests;
