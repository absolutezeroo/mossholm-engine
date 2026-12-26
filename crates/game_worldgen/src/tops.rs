//! The highest sky blocker and the highest block of each column of a chunk column, terrain and
//! features; under a cave entrance, found in the chunks generated.

use std::sync::Arc;

use game_voxel::{BlockId, CHUNK_SIZE, ChunkPos, LocalPos, WORLD_MIN_Y};

use crate::caves::Tube;
use crate::column::{COLUMNS, ColumnData};
use crate::{WorldGenerator, work};

impl WorldGenerator {
    /// The highest generated sky blocker of each column of chunk column `(x, z)` (in
    /// chunks), indexed `x + 32 z` like [`LocalPos::index`] in a layer: what the server's sky
    /// predicts for a chunk never saved (ADR 0042, the open sky). Every terrain solid stops
    /// the sky, and so does a feature's block that hides a vertical face (an opaque one; a
    /// cutout block that lets light through does not, ADR 0042 amendment of 2026-12-20).
    /// A column a cave entrance breaches has its top where the generated chunks
    /// put it: found by generating them, down from its terrain top.
    #[must_use]
    pub fn column_tops(&self, x: i32, z: i32) -> Vec<i32> {
        self.final_tops(x, z).0.to_vec()
    }

    /// The highest generated block of each column of chunk column `(x, z)` (in chunks),
    /// terrain or feature (its cutout blocks included), indexed like [`Self::column_tops`]: a
    /// column whose value is its terrain top (`Column::height`) holds no feature above it.
    /// A column a cave entrance breaches never equals its terrain top: neither features nor the
    /// spawn take it.
    #[must_use]
    pub fn feature_tops(&self, x: i32, z: i32) -> Vec<i32> {
        self.final_tops(x, z).1.to_vec()
    }

    /// The sky and the feature tops of chunk column `(x, z)`, breached columns found in the
    /// generated chunks (cached per chunk column).
    pub(crate) fn final_tops(&self, x: i32, z: i32) -> Arc<(Box<[i32]>, Box<[i32]>)> {
        self.tops.get(x, z, || {
            let chunk = ChunkPos::new(x, 0, z);
            let columns = self.column_data(chunk);
            let (mut sky, mut any): (Vec<i32>, Vec<i32>) = match self.feature_view(chunk) {
                Some(view) => (view.sky_tops.to_vec(), view.tops.to_vec()),
                None => {
                    let heights: Vec<i32> = columns.columns.iter().map(|c| c.height).collect();
                    (heights.clone(), heights)
                }
            };
            if let Some(tube) = self.entrance(chunk) {
                work::count(&self.work.breached_tops);
                self.breached_tops(chunk, &columns, &tube, &mut sky, &mut any);
            }
            (sky.into_boxed_slice(), any.into_boxed_slice())
        })
    }

    /// Lowers `sky` and `any` for each column `tube` breaches to its highest generated sky
    /// blocker and block (a feature above the terrain top, a stem or its cover, stays the top),
    /// generating the chunks down from the highest breached top until each is found.
    fn breached_tops(
        &self,
        chunk: ChunkPos,
        columns: &ColumnData,
        tube: &Tube,
        sky: &mut [i32],
        any: &mut [i32],
    ) {
        // (column, its terrain top, sky still to find, any still to find)
        let mut open: Vec<(usize, i32, bool, bool)> = (0..COLUMNS)
            .filter(|&i| tube.breaches(i))
            .filter_map(|i| {
                let height = columns.columns.get(i)?.height;
                let sky_open = sky.get(i).is_some_and(|&top| top <= height);
                let any_open = any.get(i).is_some_and(|&top| top <= height);
                (sky_open || any_open).then_some((i, height, sky_open, any_open))
            })
            .collect();
        for &(i, _, sky_open, any_open) in &open {
            // Nothing found: below the world.
            if sky_open && let Some(top) = sky.get_mut(i) {
                *top = WORLD_MIN_Y - 1;
            }
            if any_open && let Some(top) = any.get_mut(i) {
                *top = WORLD_MIN_Y - 1;
            }
        }
        let Some(highest) = open.iter().map(|&(_, height, _, _)| height).max() else {
            return;
        };
        let mut layer = highest.div_euclid(CHUNK_SIZE);
        while !open.is_empty() && layer >= WORLD_MIN_Y.div_euclid(CHUNK_SIZE) {
            let pos = ChunkPos::new(chunk.x, layer, chunk.z);
            let storage = self.generate_chunk(pos);
            let y_min = layer * CHUNK_SIZE;
            open.retain_mut(|(i, height, sky_open, any_open)| {
                let local = (*i % CHUNK_SIZE as usize) as i32;
                let local_z = (*i / CHUNK_SIZE as usize) as i32;
                for y in (y_min..=(*height).min(y_min + CHUNK_SIZE - 1)).rev() {
                    let Some(at) = LocalPos::new(local as u16, (y - y_min) as u16, local_z as u16)
                    else {
                        continue;
                    };
                    let block = storage.get(at);
                    if *any_open && block != BlockId::AIR {
                        if let Some(top) = any.get_mut(*i) {
                            *top = y;
                        }
                        *any_open = false;
                    }
                    let blocks_sky = self
                        .sky_blockers
                        .get(usize::from(block.0))
                        .copied()
                        .unwrap_or(true);
                    if *sky_open && blocks_sky {
                        if let Some(top) = sky.get_mut(*i) {
                            *top = y;
                        }
                        *sky_open = false;
                    }
                    if !*sky_open && !*any_open {
                        return false;
                    }
                }
                true
            });
            layer -= 1;
        }
    }
}
