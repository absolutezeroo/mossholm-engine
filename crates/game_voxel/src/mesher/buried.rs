//! What a chunk drawn with its holes closed ([`PaddedChunk::from_afar`]) hides inside: thin shapes,
//! and the air between them, with blocks hiding all their faces on every side. None of it is ever
//! seen, nor the faces that look at it.
//!
//! A flood over the cells that do not hide all their faces, from those of the sample's border: what
//! it does not reach is buried. Cells of a chunk alone are asked: what goes on in the next one is
//! reached, so drawn, and a chunk's mesh still depends on the sample alone. Rays do not pass where
//! the flood does not: two cells that touch by an edge or a corner have none of their inside in
//! common.

use super::greedy::{COLUMNS, SIDE, column};
use super::{PaddedChunk, drawn_as_boxes, hidden_faces};
use crate::appearance::BlockAppearances;
use crate::registry::BlockRegistry;
use crate::spatial::coords::LocalPos;

/// Every bit of a column of the sample.
const WHOLE: u64 = (1 << SIDE) - 1;
/// The bits of a column that are on the sample's border.
const ENDS: u64 = 1 | (1 << (SIDE - 1));

/// The buried cells of a sample, as bit columns along each axis (`greedy::Columns`).
#[derive(Debug)]
pub(super) struct Buried([Vec<u64>; 3]);

impl Buried {
    /// The buried cells, `None` when there are none. `closed`: the columns along x of the cells
    /// that hide all their faces; `boxed`: the chunk's own cells drawn as boxes.
    ///
    /// `inhabited`: the player may be in the chunk, walled in. The air of two cells one over the
    /// other, where a player stands, is then never buried.
    pub(super) fn find(closed: &[u64], boxed: &[[i32; 3]], inhabited: bool) -> Option<Self> {
        let open: Vec<u64> = closed.iter().map(|closed| !closed & WHOLE).collect();
        let is_end = |c: usize| c == 0 || c == SIDE - 1;
        let mut reached: Vec<u64> = open
            .iter()
            .enumerate()
            .map(|(i, open)| {
                let on_border = is_end(i % SIDE) || is_end(i / SIDE);
                open & if on_border { WHOLE } else { ENDS }
            })
            .collect();
        let at = |columns: &[u64], i: usize| columns.get(i).copied().unwrap_or(0);
        if inhabited {
            let mut airy = open.clone();
            for &p in boxed {
                let q = p.map(|c| (c + 1) as usize);
                if let Some(column) = airy.get_mut(column(0, q)) {
                    *column &= !(1 << q[0]);
                }
            }
            // The next column is the one above: y is the first of the two other axes. The last
            // cell of a stack and the first of the next are both on the border: reached already.
            for (i, reached) in reached.iter_mut().enumerate() {
                let beside = at(&airy, i.wrapping_sub(1)) | at(&airy, i + 1);
                *reached |= at(&airy, i) & beside;
            }
        }
        // To and fro until nothing changes: a few times, unless the cells make a maze.
        loop {
            let mut changed = false;
            for i in (0..COLUMNS).chain((0..COLUMNS).rev()) {
                let around = [i.wrapping_sub(1), i + 1, i.wrapping_sub(SIDE), i + SIDE]
                    .into_iter()
                    .fold(at(&reached, i), |bits, beside| bits | at(&reached, beside));
                let now = spread(around & at(&open, i), at(&open, i));
                if let Some(reached) = reached.get_mut(i)
                    && *reached != now
                {
                    *reached = now;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        if open == reached {
            return None;
        }
        let mut buried: [Vec<u64>; 3] = std::array::from_fn(|_| vec![0; COLUMNS]);
        for (i, (open, reached)) in open.iter().zip(&reached).enumerate() {
            let mut cells = open & !reached;
            while cells != 0 {
                let q = [cells.trailing_zeros() as usize, i % SIDE, i / SIDE];
                cells &= cells - 1;
                for (axis, columns) in buried.iter_mut().enumerate() {
                    columns[column(axis, q)] |= 1 << q[axis];
                }
            }
        }
        Some(Self(buried))
    }

    /// Those of `padded`, asked cell by cell: for `mesh_naive`. `None` for a chunk drawn with its
    /// holes.
    pub(super) fn of(
        padded: &PaddedChunk,
        registry: &BlockRegistry,
        appearances: &BlockAppearances,
    ) -> Option<Self> {
        if !padded.is_from_afar() {
            return None;
        }
        let mut closed = vec![0; COLUMNS];
        for (i, column) in closed.iter_mut().enumerate() {
            for x in 0..SIDE {
                let p = [x, i % SIDE, i / SIDE].map(|c| c as i32 - 1);
                if hidden_faces(registry, padded, p) == crate::shape::ALL_FACES {
                    *column |= 1 << x;
                }
            }
        }
        let boxed: Vec<[i32; 3]> = LocalPos::all()
            .map(|local| [local.x(), local.y(), local.z()].map(i32::from))
            .filter(|&p| {
                let cell = padded.cell(p);
                cell.is_mixed()
                    || (!appearances.hides_shape(cell.first)
                        && drawn_as_boxes(registry, cell.first))
            })
            .collect();
        Self::find(&closed, &boxed, padded.is_inhabited())
    }

    /// Column `index` along `axis`.
    pub(super) fn column(&self, axis: usize, index: usize) -> u64 {
        self.0[axis][index]
    }

    /// Whether the cell at chunk-local `p` (each coordinate in `-1..=32`) is buried.
    pub(super) fn holds(&self, p: [i32; 3]) -> bool {
        let q = p.map(|c| (c + 1) as usize);
        self.column(0, column(0, q)) >> q[0] & 1 != 0
    }
}

/// The bits of `open` that touch `bits`, one after the other.
fn spread(mut bits: u64, open: u64) -> u64 {
    loop {
        let wider = bits | (((bits << 1) | (bits >> 1)) & open);
        if wider == bits {
            return bits;
        }
        bits = wider;
    }
}
