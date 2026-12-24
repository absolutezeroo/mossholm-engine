//! One feature drawn: its program turned, pruned where a higher feature stands, thickened by the
//! pipe model and covered, cell by cell.

use std::collections::BTreeMap;

use game_content::{ProgramCell, cover_offsets};
use game_voxel::{BlockId, CHUNK_SIZE};

use super::{Anchor, Features, Kind, Shape, key, splitmix, unit};

/// The smallest whole number whose square is at least `area`.
pub(super) fn ceil_sqrt(area: u64) -> u64 {
    let mut root = (area as f64).sqrt() as u64;
    while root * root > area {
        root -= 1;
    }
    while root * root < area {
        root += 1;
    }
    root
}

/// `pos` turned `turns` quarter turns counter-clockwise seen from above (north to west, as
/// `game_content::decode_program_turned` turns a program's steps).
pub(super) fn turned(pos: [i16; 3], turns: u8) -> [i32; 3] {
    let (mut x, mut z) = (i32::from(pos[0]), i32::from(pos[2]));
    for _ in 0..turns % 4 {
        (x, z) = (z, -x);
    }
    [x, i32::from(pos[1]), z]
}

impl Features {
    /// The decoded program of `anchor`, `None` for one its kind does not have.
    fn program(&self, anchor: &Anchor) -> Option<(&Kind, &[ProgramCell])> {
        let kind = self.kinds.get(usize::from(anchor.kind))?;
        let cells = kind
            .classes
            .get(usize::from(anchor.class))?
            .get(usize::from(anchor.program))?;
        Some((kind, cells))
    }

    /// `anchor`'s program cells in world positions (each after its parent), before any
    /// pruning.
    pub(super) fn program_cells(&self, anchor: &Anchor) -> Vec<[i32; 3]> {
        self.program(anchor)
            .map(|(_, cells)| {
                cells
                    .iter()
                    .map(|cell| {
                        let at = turned(cell.pos, anchor.turns);
                        [anchor.x + at[0], anchor.y + at[1], anchor.z + at[2]]
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `anchor`'s raw stem: its program cells and, for a kind that widens, the 2×2 column of
    /// every cell whose unpruned area reaches its `widen` (a superset of every cell it may
    /// draw: what lower features yield to).
    pub(super) fn raw_stem(&self, anchor: &Anchor) -> Vec<[i32; 3]> {
        let mut raw = self.program_cells(anchor);
        if let Some((kind, cells)) = self.program(anchor)
            && let Some(widen) = kind.widen
        {
            let area = areas(kind, cells, |_| true);
            let wide: Vec<[i32; 3]> = raw
                .iter()
                .zip(&area)
                .filter(|&(_, &a)| a >= widen)
                .flat_map(|(at, _)| FOOTPRINT.map(|d| [at[0] + d[0], at[1], at[2] + d[2]]))
                .collect();
            raw.extend(wide);
        }
        raw
    }

    /// `anchor` drawn: its stem pruned where it would touch or take a cell of a higher feature's
    /// raw stem (`higher(pos)`: the highest priority among the other features' raw stem cells
    /// at `pos`), every pruned cell's descendants with it, then thickened by the pipe model.
    pub(super) fn shape(
        &self,
        anchor: &Anchor,
        raw: &[[i32; 3]],
        higher: impl Fn([i32; 3]) -> Option<(u64, i32, i32)>,
    ) -> Option<Shape> {
        let (kind, cells) = self.program(anchor)?;
        let own = anchor.priority();
        let conflicts = |at: [i32; 3]| {
            std::iter::once([0, 0, 0]).chain(NEIGHBOURS).any(|d| {
                higher([at[0] + d[0], at[1] + d[1], at[2] + d[2]]).is_some_and(|p| p > own)
            })
        };
        let parent = |i: usize| cells.get(i).and_then(|cell| cell.parent).map(usize::from);
        let mut keep = vec![false; cells.len()];
        for (i, &at) in raw.iter().enumerate() {
            let parent_kept = parent(i).is_none_or(|p| keep.get(p).copied().unwrap_or(false));
            if let Some(slot) = keep.get_mut(i) {
                *slot = parent_kept && !conflicts(at);
            }
        }
        let area = areas(kind, cells, |i| keep.get(i).copied().unwrap_or(false));
        let mut radius = vec![0_u8; cells.len()];
        let mut stem = Vec::new();
        let mut top = i32::MIN;
        let cover_height = kind.cover.as_ref().map_or(0, |cover| {
            cover.offsets.iter().map(|(o, _)| o[1]).max().unwrap_or(0)
        });
        for (i, &at) in raw.iter().enumerate() {
            if !keep.get(i).copied().unwrap_or(false) {
                continue;
            }
            let mut r = ceil_sqrt(area.get(i).copied().unwrap_or(1)).clamp(1, 8) as u8;
            if let Some(p) = parent(i) {
                let from = raw.get(p).copied().unwrap_or(at);
                if from[1] == at[1] {
                    r = r.min(kind.limb_radius);
                }
                r = r.min(radius.get(p).copied().unwrap_or(8));
            }
            // A thick stem: the 2×2 column it starts, when none of it touches a higher
            // feature (else the cell stays one wide).
            let wide = kind.widen.is_some_and(|widen| {
                area.get(i).is_some_and(|&a| a >= widen)
                    && FOOTPRINT
                        .iter()
                        .all(|d| !conflicts([at[0] + d[0], at[1], at[2] + d[2]]))
            });
            if wide {
                r = 8;
                for d in FOOTPRINT {
                    stem.push(([at[0] + d[0], at[1], at[2] + d[2]], 8));
                }
            }
            if let Some(slot) = radius.get_mut(i) {
                *slot = r;
            }
            stem.push((at, r));
            top = top.max(at[1] + cover_height);
        }
        Some(Shape {
            anchor: *anchor,
            stem: stem.into_boxed_slice(),
            top,
            bottom: anchor.y + kind.bottom - cover_height,
            rooted: kind.lift > 0,
        })
    }

    /// Calls `f(x, y, z, key, blocks_sky, block)` for every cell of `shape`: its stem, then
    /// its cover. The one definition of a feature's cells: the chunk fill and the tops both
    /// read it.
    pub(super) fn cells(
        &self,
        shape: &Shape,
        within: Within,
        mut f: impl FnMut(i32, i32, i32, u64, bool, BlockId),
    ) {
        let Some(kind) = self.kinds.get(usize::from(shape.anchor.kind)) else {
            return;
        };
        for &(at, r) in shape.stem.iter() {
            if !within.holds(at, [0; 3]) {
                continue;
            }
            let Some(part) = kind.stem.get(usize::from(r.saturating_sub(1))) else {
                continue;
            };
            f(
                at[0],
                at[1],
                at[2],
                key(*part, shape.anchor.hash),
                part.blocks_sky,
                part.block,
            );
        }
        let Some(cover) = &kind.cover else {
            return;
        };
        let cover_key = key(cover.part, shape.anchor.hash);
        // The last stem cell with a cover: when it is a face neighbour of the next one, the
        // next stamps only what its disc adds (`Cover::steps`). Exact whatever the order: the
        // cells written are a union, a rim cell's draw is the cell's own, and a neighbour whose
        // disc misses the box only leaves out cells outside it.
        let mut previous: Option<[i32; 3]> = None;
        for &(at, r) in shape.stem.iter() {
            // Roots are bare.
            if r > cover.around || at[1] < shape.anchor.y {
                continue;
            }
            let offsets = previous
                .and_then(|p| {
                    let d = [at[0] - p[0], at[1] - p[1], at[2] - p[2]];
                    FACES.iter().position(|&face| face == d)
                })
                .and_then(|face| cover.steps.get(face))
                .unwrap_or(&cover.offsets);
            previous = Some(at);
            // A stem cell whose disc cannot reach the box stamps nothing there.
            if !within.holds(at, cover.reach) {
                continue;
            }
            for &(offset, rim) in offsets.iter() {
                let (x, y, z) = (at[0] + offset[0], at[1] + offset[1], at[2] + offset[2]);
                if !within.holds([x, y, z], [0; 3]) {
                    continue;
                }
                if rim && cover.skip > 0.0 {
                    // By the cell, so stamps of two stem cells agree on it.
                    let cell = (x as u32 as u64) | (z as u32 as u64) << 32;
                    let mixed = splitmix(
                        shape.anchor.hash ^ kind.salt ^ cell ^ (y as u32 as u64).rotate_left(17),
                    );
                    if unit(mixed) < cover.skip {
                        continue;
                    }
                }
                f(x, y, z, cover_key, cover.part.blocks_sky, cover.part.block);
            }
        }
    }

    /// [`Self::cells`] the plain way (tests: the oracle's reference): every stem cell, then
    /// every offset of every covered stem cell's disc, nothing clipped, nothing left out.
    #[cfg(test)]
    pub(super) fn cells_reference(
        &self,
        shape: &Shape,
        mut f: impl FnMut(i32, i32, i32, u64, BlockId),
    ) {
        let Some(kind) = self.kinds.get(usize::from(shape.anchor.kind)) else {
            return;
        };
        for &(at, r) in shape.stem.iter() {
            if let Some(part) = kind.stem.get(usize::from(r.saturating_sub(1))) {
                f(
                    at[0],
                    at[1],
                    at[2],
                    key(*part, shape.anchor.hash),
                    part.block,
                );
            }
        }
        let Some(cover) = &kind.cover else {
            return;
        };
        for &(at, r) in shape.stem.iter() {
            // Roots are bare.
            if r > cover.around || at[1] < shape.anchor.y {
                continue;
            }
            for &(offset, rim) in cover.offsets.iter() {
                let (x, y, z) = (at[0] + offset[0], at[1] + offset[1], at[2] + offset[2]);
                let cell = (x as u32 as u64) | (z as u32 as u64) << 32;
                let mixed = splitmix(
                    shape.anchor.hash ^ kind.salt ^ cell ^ (y as u32 as u64).rotate_left(17),
                );
                if rim && cover.skip > 0.0 && unit(mixed) < cover.skip {
                    continue;
                }
                f(
                    x,
                    y,
                    z,
                    key(cover.part, shape.anchor.hash),
                    cover.part.block,
                );
            }
        }
    }
}

/// The six face directions, in `Cover::steps`' order.
pub(super) const FACES: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

/// The offsets (with their rim flag) a stem cell's cover stamps when the stem cell at `-d`
/// from it stamps its own: an offset its neighbour writes inside its disc's interior is left
/// out, and so is a rim offset on its neighbour's rim (the same cell, the same draw); an
/// interior offset on its neighbour's rim stays (the neighbour may have skipped it).
pub(super) fn step_offsets(radius: i32, height: i32, d: [i32; 3]) -> Box<[([i32; 3], bool)]> {
    let all = cover_offsets(radius, height);
    let theirs: BTreeMap<[i32; 3], bool> = all.iter().copied().collect();
    all.iter()
        .copied()
        .filter(
            |&(o, rim)| match theirs.get(&[o[0] + d[0], o[1] + d[1], o[2] + d[2]]) {
                None => true,
                Some(&their_rim) => their_rim && !rim,
            },
        )
        .collect()
}

/// The box [`Features::cells`] emits into (inclusive): only what lands there is drawn, so a
/// feature mostly outside a chunk costs little there.
#[derive(Clone, Copy)]
pub(super) struct Within {
    min: [i32; 3],
    max: [i32; 3],
}

impl Within {
    /// Everywhere.
    #[cfg(test)]
    pub(super) const ALL: Self = Self {
        min: [i32::MIN; 3],
        max: [i32::MAX; 3],
    };

    /// The block columns of the chunk column at `(x0, z0)`, every height.
    pub(super) const fn column(x0: i32, z0: i32) -> Self {
        Self {
            min: [x0, i32::MIN, z0],
            max: [x0 + CHUNK_SIZE - 1, i32::MAX, z0 + CHUNK_SIZE - 1],
        }
    }

    /// The chunk whose lowest corner is `(x0, y0, z0)`.
    pub(super) const fn chunk(x0: i32, y0: i32, z0: i32) -> Self {
        Self {
            min: [x0, y0, z0],
            max: [
                x0 + CHUNK_SIZE - 1,
                y0 + CHUNK_SIZE - 1,
                z0 + CHUNK_SIZE - 1,
            ],
        }
    }

    /// Whether `at`, grown by `reach` on each axis, meets the box.
    fn holds(&self, at: [i32; 3], reach: [i32; 3]) -> bool {
        (0..3).all(|axis| {
            at[axis].saturating_add(reach[axis]) >= self.min[axis]
                && at[axis].saturating_sub(reach[axis]) <= self.max[axis]
        })
    }
}

/// The cells a thick stem cell adds: east, south and south-east of it (world axes).
const FOOTPRINT: [[i32; 3]; 3] = [[1, 0, 0], [0, 0, 1], [1, 0, 1]];

/// The pipe model's area of every cell of `cells` that `kept` keeps (bottom-up: a cell's
/// area is its kind's taper plus its kept children's; children come after their parents);
/// 0 for the others.
fn areas(kind: &Kind, cells: &[ProgramCell], kept: impl Fn(usize) -> bool) -> Vec<u64> {
    let mut area = vec![0_u64; cells.len()];
    for i in (0..cells.len()).rev() {
        if !kept(i) {
            continue;
        }
        let own = area.get(i).copied().unwrap_or(0) + kind.taper;
        if let Some(slot) = area.get_mut(i) {
            *slot = own;
        }
        if let Some(p) = cells.get(i).and_then(|cell| cell.parent).map(usize::from)
            && let Some(slot) = area.get_mut(p)
        {
            *slot += own;
        }
    }
    area
}

/// The six face neighbours of a cell.
pub(super) const NEIGHBOURS: [[i32; 3]; 6] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];
