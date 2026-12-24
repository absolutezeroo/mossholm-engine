//! The features reaching one chunk column (level two of [`super`]): drawn from the anchors
//! around it, what is strewn between them, the tops they give its block columns, and their merge
//! into a chunk's blocks.

use game_voxel::{BlockId, CHUNK_SIZE, ChunkPos, LocalPos};

use super::scatter::Stack;
use super::shapes::Within;
use super::{Anchor, Features, Shape, Surface};
use crate::column::{COLUMNS, Column, ColumnData};

/// The features reaching one chunk column and its block columns' tops (level two).
pub(crate) struct FeatureView {
    /// The features whose box meets the chunk column, drawn (pruned and thickened), in
    /// priority order: the order never changes a chunk (the merge is a maximum), but a fixed
    /// one keeps every walk reproducible.
    pub(crate) shapes: Box<[Shape]>,
    /// What is strewn over the block columns, in cells no feature takes.
    pub(crate) stacks: Box<[Stack]>,
    /// Per block column (`x + 32 z`): the terrain top, which roots stop at.
    pub(crate) ground: Box<[i32]>,
    /// Per block column: the highest cell a course fills, `i32::MIN` outside any. No feature is
    /// written there or lower.
    pub(crate) filled: Box<[i32]>,
    /// Per block column (`x + 32 z`): the highest generated block, terrain or feature.
    pub(crate) tops: Box<[i32]>,
    /// Per block column: the highest generated sky blocker (the terrain top or a stem cell of
    /// radius 8).
    pub(crate) sky_tops: Box<[i32]>,
    /// The lowest cell its features may take (`i32::MAX` for none).
    pub(crate) lowest: i32,
    /// The highest of `tops`.
    pub(crate) highest: i32,
}

impl Features {
    /// The features reaching the chunk column of `pos`, drawn from the anchors of the 3×3 chunk
    /// columns around it (`anchors_of(cx, cz)`), what is strewn over its `columns`, read through
    /// `surface`, and the tops of its block columns (level two).
    pub(crate) fn view(
        &self,
        seed: u64,
        pos: ChunkPos,
        columns: &ColumnData,
        surface: &impl Surface,
        anchors_of: impl Fn(i32, i32) -> std::sync::Arc<Box<[Anchor]>>,
    ) -> FeatureView {
        let (cx, cz) = (pos.x, pos.z);
        let origin = ChunkPos::new(cx, 0, cz).block(LocalPos::default());
        let (x0, z0) = (origin.x, origin.z);
        let mut all: Vec<Anchor> = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)))
            .flat_map(|(dx, dz)| {
                anchors_of(cx + dx, cz + dz)
                    .iter()
                    .copied()
                    .collect::<Vec<_>>()
            })
            .collect();
        all.sort_unstable_by_key(|anchor| (anchor.priority(), anchor.kind));
        let raws: Vec<Vec<[i32; 3]>> = all.iter().map(|anchor| self.raw_stem(anchor)).collect();
        // Per cell of a raw stem, the two highest priorities taking it and the first's feature.
        type Owners = ((u64, i32, i32), usize, Option<(u64, i32, i32)>);
        #[expect(
            clippy::disallowed_types,
            reason = "looked up, never iterated: its order never shows"
        )]
        type ByCell = std::collections::HashMap<[i32; 3], Owners>;
        let mut owners = ByCell::with_capacity(raws.iter().map(Vec::len).sum());
        for (index, (anchor, raw)) in all.iter().zip(&raws).enumerate() {
            let p = anchor.priority();
            for &at in raw {
                owners
                    .entry(at)
                    .and_modify(|(best, who, second)| {
                        if *who == index {
                            return;
                        }
                        if p > *best {
                            *second = Some(*best);
                            (*best, *who) = (p, index);
                        } else if second.is_none_or(|s| p > s) {
                            *second = Some(p);
                        }
                    })
                    .or_insert((p, index, None));
            }
        }
        let mut shapes: Vec<Shape> = Vec::new();
        for (index, anchor) in all.iter().enumerate() {
            if !anchor.meets(x0, z0) {
                continue;
            }
            let higher = |at: [i32; 3]| {
                owners.get(&at).and_then(
                    |&(best, who, second)| {
                        if who == index { second } else { Some(best) }
                    },
                )
            };
            if let Some(shape) = self.shape(anchor, &self.program_cells(anchor), higher) {
                shapes.push(shape);
            }
        }
        // Every cell above its column's terrain top: there the terrain is air, so the cell's
        // winner (largest key) is what the chunk holds.
        let mut above = Vec::new();
        for shape in &shapes {
            self.cells(
                shape,
                Within::column(x0, z0),
                |x, y, z, key, blocks_sky, _| {
                    let (lx, lz) = (x - x0, z - z0);
                    if !(0..CHUNK_SIZE).contains(&lx) || !(0..CHUNK_SIZE).contains(&lz) {
                        return;
                    }
                    let i = (lx + CHUNK_SIZE * lz) as usize;
                    let free = |c: &Column| y > c.height && (!c.course || y > c.level);
                    if columns.columns.get(i).is_some_and(free) {
                        above.push((i, y, key, blocks_sky));
                    }
                },
            );
        }
        // Per cell, the winner first.
        above.sort_unstable_by(|a, b| (a.0, a.1, b.2).cmp(&(b.0, b.1, a.2)));
        above.dedup_by_key(|&mut (i, y, ..)| (i, y));
        let mut tops: Box<[i32]> = columns.columns.iter().map(|c| c.height).collect();
        let mut sky_tops = tops.clone();
        // Per block column, the lowest and the highest cell a feature takes.
        let mut taken: Vec<Option<(i32, i32)>> = vec![None; COLUMNS];
        for &(i, y, _, blocks_sky) in &above {
            if let Some(top) = tops.get_mut(i) {
                *top = (*top).max(y);
            }
            if blocks_sky && let Some(top) = sky_tops.get_mut(i) {
                *top = (*top).max(y);
            }
            if let Some(taken) = taken.get_mut(i) {
                let (lowest, highest) = taken.unwrap_or((y, y));
                *taken = Some((lowest.min(y), highest.max(y)));
            }
        }
        let stacks = self
            .scatters
            .stacks(seed, (x0, z0), columns, surface, &taken);
        for stack in stacks.iter() {
            if let Some(top) = tops.get_mut(usize::from(stack.column)) {
                *top = (*top).max(stack.top);
            }
            if let (Some(top), Some(sky)) =
                (sky_tops.get_mut(usize::from(stack.column)), stack.sky_top())
            {
                *top = (*top).max(sky);
            }
        }
        // The terrain's highest is a course's fluid at times.
        let highest = tops.iter().copied().fold(columns.highest, i32::max);
        let lowest = shapes
            .iter()
            .map(|shape| shape.bottom)
            .chain(stacks.iter().map(|stack| stack.bottom))
            .min()
            .unwrap_or(i32::MAX);
        FeatureView {
            shapes: shapes.into_boxed_slice(),
            stacks,
            ground: columns.columns.iter().map(|c| c.height).collect(),
            filled: columns
                .columns
                .iter()
                .map(|c| if c.course { c.level } else { i32::MIN })
                .collect(),
            tops,
            sky_tops,
            lowest,
            highest,
        }
    }

    /// Writes the features of `view` into one chunk's terrain, `blocks` (indexed like
    /// `LocalPos::index`, from block `(x0, y_min, z0)`): each cell of terrain air takes the
    /// candidate of largest key.
    pub(crate) fn paste(
        &self,
        view: &FeatureView,
        x0: i32,
        y_min: i32,
        z0: i32,
        blocks: &mut [BlockId],
    ) {
        let y_max = y_min + CHUNK_SIZE - 1;
        if view.highest < y_min || view.lowest > y_max {
            return;
        }
        // In cells no feature takes: whichever is written first.
        for stack in view.stacks.iter() {
            for y in stack.bottom.max(y_min)..=stack.top.min(y_max) {
                let i = usize::from(stack.column) + COLUMNS * (y - y_min) as usize;
                if let Some(cell) = blocks.get_mut(i)
                    && *cell == BlockId::AIR
                {
                    *cell = stack.at(y);
                }
            }
        }
        // 0: terrain (or nothing yet); a feature's key otherwise.
        let mut keys = vec![0_u64; blocks.len()];
        for shape in view.shapes.iter() {
            if shape.bottom > y_max || shape.top < y_min {
                continue;
            }
            self.cells(
                shape,
                Within::chunk(x0, y_min, z0),
                |x, y, z, key, _, block| {
                    let (lx, ly, lz) = (x - x0, y - y_min, z - z0);
                    let inside = |v: i32| (0..CHUNK_SIZE).contains(&v);
                    if !(inside(lx) && inside(ly) && inside(lz)) {
                        return;
                    }
                    let i = (lx + CHUNK_SIZE * lz + CHUNK_SIZE * CHUNK_SIZE * ly) as usize;
                    // A root ends on the ground: the cells under it are another place's air.
                    let ground = view.ground.get(i % COLUMNS);
                    if shape.rooted && ground.is_none_or(|&ground| y <= ground) {
                        return;
                    }
                    if view
                        .filled
                        .get(i % COLUMNS)
                        .is_none_or(|&filled| y <= filled)
                    {
                        return;
                    }
                    let (Some(cell), Some(owner)) = (blocks.get_mut(i), keys.get_mut(i)) else {
                        return;
                    };
                    if (*owner != 0 || *cell == BlockId::AIR) && key > *owner {
                        *owner = key;
                        *cell = block;
                    }
                },
            );
        }
    }
}
