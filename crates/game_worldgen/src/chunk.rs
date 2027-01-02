//! One chunk generated: the early exits that prove it uniform (or plain rock and its veins), then
//! its terrain, features, caves, veins and fluids, in that order.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use game_voxel::{BlockId, BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, ChunkStorage, LocalPos};

use crate::caves::{Carved, CaveChunk};
use crate::column::{COLUMNS, ColumnData};
use crate::density::LatticeColumn;
use crate::features::{Anchor, FeatureView, Features};
use crate::rocks::{Pile, RockColumn, Rocks};
use crate::sea::{Beside, Seal, Wet};
use crate::veins::{Near, Over, SIGHT, UNDER_GROUND, Veins};
use crate::{Generated, WorldGenerator, sea, work};

impl WorldGenerator {
    /// The blocks of the chunk at `pos` alone, without the sea in it ([`Self::generate`]): for
    /// what reads blocks only (tops, maps, tests).
    #[must_use]
    pub fn generate_chunk(&self, pos: ChunkPos) -> ChunkStorage {
        self.generate(pos).blocks
    }

    /// The chunk at `pos`, each layer compacted (canonical bytes): its blocks, and its fluids if
    /// it holds any. Chunks outside the world are air.
    #[must_use]
    pub fn generate(&self, pos: ChunkPos) -> Generated {
        work::count(&self.work.chunks);
        // Wholly terrain air: the sea's up to its level.
        let air = || Generated {
            blocks: ChunkStorage::Uniform(BlockId::AIR),
            fluids: self.sea.as_ref().and_then(|sea| sea.over_air(pos)),
        };
        if !pos.is_in_world() {
            work::count(&self.work.uniform_by_world_bounds);
            return Generated::dry(ChunkStorage::Uniform(BlockId::AIR));
        }
        let y_min = pos.block(LocalPos::default()).y;
        let y_max = y_min + CHUNK_SIZE - 1;
        let depth = self.deepest_layers;
        let has_floor = self.blocks.floor.is_some_and(|b| y_min <= b.top);
        // Early exits from the global bounds, before touching any column. A block is rock
        // when it and the `deepest_layers` blocks above it are solid.
        // Nothing placed over ground at most this high reaches higher.
        let reached = |ground: i32| match &self.features {
            Some(features) => ground.max(self.sea_level) + features.up,
            None => ground,
        };
        if y_min > reached(self.max_height) {
            work::count(&self.work.uniform_by_world_bounds);
            return air();
        }
        // Below every surface and under the caves' band (or without caves): solid. A floor
        // cover lies one cell under the band's bottom (review of C6 to C8: a band bottom on a
        // chunk border lost it), hence the cell of margin.
        // A hollow vein keeps its air farther from both, and no column nor cave is known here.
        let is_hollow = self.veins.as_ref().is_some_and(Veins::may_open);
        let (under, far) = if is_hollow {
            (UNDER_GROUND, SIGHT)
        } else {
            (0, 1)
        };
        let below_caves = self
            .caves
            .as_ref()
            .is_none_or(|caves| y_max + far < caves.bottom());
        if !has_floor && y_max + depth + under <= self.min_height && below_caves {
            return self.deep(pos, None, &self.work.uniform_by_world_bounds);
        }

        // Same early exits with this chunk column's own bounds. A chunk without terrain air
        // holds no feature (they write into air only). A feature reaching this chunk column is
        // anchored in one of the 3×3 around it, on a column at most that one's highest.
        let columns = self.column_data(pos);
        // Only a chunk above its own terrain can be air for want of a feature: below its highest
        // top the bound is never passed, so the neighbours' columns are not sampled for it
        // (eight chunk columns' climate and density: the cold cost of features).
        if y_min > columns.highest {
            let highest_anchor_ground = if self.features.is_some() {
                pos.neighbourhood()
                    .into_iter()
                    .filter(|neighbour| neighbour.y == pos.y)
                    .map(|neighbour| self.column_data(neighbour).highest)
                    .max()
                    .unwrap_or(columns.highest)
            } else {
                columns.highest
            };
            if y_min > reached(highest_anchor_ground) {
                work::count(&self.work.uniform_by_column_bounds);
                return air();
            }
        }
        // Below its columns' terrain, solid unless a cave may be there (`caves` proves it).
        let cave = self.caves.as_ref().and_then(|caves| {
            work::count(&self.work.cave_fields);
            // The seals matter to a chunk that may meet fluid only. (Beside a cliff of more than
            // 16 cells a chunk above may carve what the one below seals: a cut cave, never wet.)
            let near_fluid = self.has_fluid() && y_min - 16 <= columns.level;
            let seals = if near_fluid && y_max + 16 >= self.min_height {
                self.seals(pos)
            } else {
                None
            };
            let seals = seals.as_ref().map(|seals| &***seals);
            caves.chunk(pos, &columns, true, self.entrance(pos).as_ref(), seals)
        });
        if !has_floor && y_max + depth <= columns.solid_up_to && cave.is_none() {
            return self.deep(pos, Some(&columns), &self.work.uniform_by_column_bounds);
        }
        // Features write only into terrain air, and every column is solid up to `solid_up_to`:
        // a chunk wholly below it holds no feature cell, so it never builds the features' view
        // (which samples the 3×3 chunk columns around).
        let view = if y_max <= columns.solid_up_to {
            None
        } else {
            self.feature_view(pos)
        };
        if y_min > view.as_ref().map_or(columns.highest, |view| view.highest) {
            work::count(&self.work.uniform_by_feature_view);
            return air();
        }
        work::count(&self.work.filled);
        self.fill_chunk(pos, &columns, view.as_deref(), cave.as_ref())
    }

    /// A chunk proved to hold rock alone, by the bounds `proof` counts: uniform, unless it holds several rocks or
    /// a vein takes some of it. `columns`: those over it, `None` when it is below all there may be.
    fn deep(&self, pos: ChunkPos, columns: Option<&ColumnData>, proof: &AtomicU64) -> Generated {
        let y_min = pos.block(LocalPos::default()).y;
        let rocks = self.rocks_under(pos);
        let only = match &rocks {
            None => Some(self.blocks.default_block),
            Some((rocks, column)) => rocks.only(column, y_min, y_min + CHUNK_SIZE - 1),
        };
        let near = self.veins_near(pos);
        if let (Some(rock), None) = (only, &near) {
            work::count(proof);
            return Generated::dry(ChunkStorage::Uniform(rock));
        }
        let mut blocks = vec![only.unwrap_or(BlockId::AIR); CHUNK_VOLUME];
        if let (Some((rocks, column)), None) = (&rocks, only) {
            for i in 0..COLUMNS {
                let mut pile = rocks.under(column, i);
                for y in (0..CHUNK_SIZE).rev() {
                    blocks[i + y as usize * COLUMNS] = pile.at(y_min + y);
                }
            }
        }
        let veined = near.is_some_and(|near| self.lay(pos, &near, columns, None, &mut blocks));
        if let (Some(rock), false) = (only, veined) {
            work::count(proof);
            return Generated::dry(ChunkStorage::Uniform(rock));
        }
        work::count(&self.work.veined);
        Generated::dry(ChunkStorage::from_fn(|at| blocks[at.index()]))
    }

    /// The rocks under chunk column `pos`, `None` where the default block is alone.
    pub(crate) fn rocks_under(&self, pos: ChunkPos) -> Option<(&Rocks, Arc<RockColumn>)> {
        let rocks = self.rocks.as_ref()?;
        let column = self.rock_columns.get(pos.x, pos.z, || {
            work::count(&self.work.rock_columns);
            rocks.column(pos.x, pos.z)
        });
        Some((rocks, column))
    }

    /// The veins that may reach the chunk at `pos`, `None` without any.
    fn veins_near(&self, pos: ChunkPos) -> Option<Near<'_>> {
        let veins = self.veins.as_ref()?;
        work::count(&self.work.vein_draws);
        veins.near(self.seed, pos, &self.sampler, self.caves.as_ref())
    }

    /// Lays the veins `near` the chunk at `pos` in its `blocks`, `columns` over it and `caves` carved in it. Whether a
    /// block changed.
    fn lay(
        &self,
        pos: ChunkPos,
        near: &Near<'_>,
        columns: Option<&ColumnData>,
        caves: Option<&Carved<'_>>,
        blocks: &mut [BlockId],
    ) -> bool {
        let y_max = pos.block(LocalPos::default()).y + CHUNK_SIZE - 1;
        // Fluid lies in terrain air, and none is lower than `min_height`.
        let may_wet = near.is_hollow() && columns.is_some() && y_max >= self.min_height;
        let seals = may_wet.then(|| self.seals(pos)).flatten();
        let over = Over {
            columns,
            seals: seals.as_ref().map(|seals| &***seals),
            caves,
            layers: self.deepest_layers,
        };
        near.lay(&over, blocks)
    }

    /// The features reaching chunk column `pos` and its tops, `None` without features.
    pub(super) fn feature_view(&self, pos: ChunkPos) -> Option<Arc<FeatureView>> {
        let features = self.features.as_ref()?;
        Some(self.views.get(pos.x, pos.z, || {
            work::count(&self.work.feature_views);
            let columns = self.column_data(pos);
            features.view(self.seed, pos, &columns, self, |cx, cz| {
                self.anchors_in(features, cx, cz)
            })
        }))
    }

    /// The anchors of `features` in chunk column `(cx, cz)`.
    pub(super) fn anchors_in(&self, features: &Features, cx: i32, cz: i32) -> Arc<Box<[Anchor]>> {
        self.anchors.get(cx, cz, || {
            work::count(&self.work.feature_anchor_draws);
            features.anchors(self.seed, cx, cz, self)
        })
    }

    /// Every voxel of the chunk, without early exits: the terrain, the features of `view` into its
    /// air, then the caves of `cave` (carved after stratification: a cave floor keeps the rock
    /// the layers gave it; feature cells never reach the band, written above each column's band),
    /// then the veins in the rock that is left.
    pub(super) fn fill_chunk(
        &self,
        pos: ChunkPos,
        columns: &ColumnData,
        view: Option<&FeatureView>,
        cave: Option<&CaveChunk>,
    ) -> Generated {
        // Written column by column, top down, then built in one pass: never `set` (a palette
        // search per write) and `compact` (a pass over every voxel) on a growing storage.
        let mut blocks = vec![BlockId::AIR; CHUNK_VOLUME];
        let y_min = pos.block(LocalPos::default()).y;
        let y_max = y_min + CHUNK_SIZE - 1;
        // Fluid fills terrain air, never a cave's: marked before anything else is written.
        let mut wet = self
            .has_fluid()
            .then(|| Wet::new(y_min, columns.level))
            .flatten();
        let rocks = self.rocks_under(pos);
        let mut noise = LatticeColumn::default();
        for local in LocalPos::all().take(COLUMNS) {
            let i = local.index();
            let BlockPos { x, z, .. } = pos.block(local);
            let ground = self.ground(&columns.columns[i]);
            let course = columns.courses.as_ref().and_then(|of| *of.get(i)?);
            let fluid = self.fluid_of(course.is_some());
            let own = course.is_some() && self.course_fluid.is_some();
            // The highest cell of the chunk its still fluid may fill.
            let still = match fluid {
                Some(_) => {
                    y_max.min(course.map_or(columns.columns[i].level, |course| course.still))
                }
                None => i32::MIN,
            };
            if let (Some(course), Some(fluid), Some(wet)) = (&course, fluid, &mut wet) {
                wet.flow(i, y_min, course, fluid);
            }
            let shape = columns.shapes[i];
            // Starting as many blocks above the chunk as this column's layers are deep sees every air
            // block that decides a layer inside it.
            let y_top = y_max + ground.depth;
            let (lo, hi) = (y_min.max(shape.band_bottom()), y_top.min(shape.band_top()));
            if lo <= hi {
                columns.lattice.column(x, z, lo, hi, &mut noise);
            }
            let mut pile = match &rocks {
                Some((rocks, column)) => rocks.under(column, i),
                None => Pile::of_one(self.blocks.default_block),
            };
            // Solid blocks counted down from the last air block above (the layers' depth when
            // there is none within reach).
            let mut depth = ground.depth;
            for y in (y_min..=y_top).rev() {
                if !shape.is_solid(y, || noise.sample(y)) {
                    depth = 0;
                    if let Some(wet) = &mut wet
                        && y <= still
                    {
                        wet.set(local.index(), y - y_min, own);
                    }
                    continue;
                }
                depth = (depth + 1).min(ground.depth + 1);
                if y > y_max {
                    continue;
                }
                let block = match self.blocks.floor {
                    Some(b) if y <= b.top && y <= b.top_at(self.seed, x, z) => b.block,
                    _ => ground.at(depth).unwrap_or_else(|| pile.at(y)),
                };
                // `y - y_min` is in 0..32 and `local` is in the y = 0 layer.
                let index = local.index() + (y - y_min) as usize * COLUMNS;
                if let Some(cell) = blocks.get_mut(index) {
                    *cell = block;
                }
            }
        }
        if let (Some(features), Some(view)) = (&self.features, view) {
            let origin = pos.block(LocalPos::default());
            features.paste(view, origin.x, origin.y, origin.z, &mut blocks);
        }
        let mut carved = None;
        if let (Some(caves), Some(cave)) = (&self.caves, cave) {
            // No terrain air anywhere is as low as `min_height`, and the caves are read at most 16
            // cells above the chunk.
            let beside =
                (caves.have_pools() && y_max + 16 >= self.min_height).then(|| self.beside(pos));
            carved = Some(caves.apply(
                cave,
                pos.block(LocalPos::default()),
                (columns, rocks.as_ref().map(|(_, column)| &**column)),
                beside.as_ref().map(|beside| &***beside),
                &mut blocks,
                true,
            ));
        }
        if y_min <= columns.highest
            && let Some(near) = self.veins_near(pos)
        {
            self.lay(pos, &near, Some(columns), carved.as_ref(), &mut blocks);
        }
        // The sea and the courses lie in terrain air, each in its own columns, and the pools in
        // caves: no cell is marked twice.
        let mut marked: Vec<(&sea::Fluid, &[u32])> = Vec::new();
        if let (Some(sea), Some(wet)) = (&self.sea, &wet) {
            marked.push((sea.fluid(), wet.columns()));
        }
        if let (Some(fluid), Some(own)) = (&self.course_fluid, wet.as_ref().and_then(Wet::own)) {
            marked.push((fluid, own));
        }
        if let Some(pooled) = carved.as_ref().and_then(|carved| carved.pooled.as_ref()) {
            marked.extend(pooled.0.iter().map(|(fluid, cells)| (*fluid, &**cells)));
        }
        let fluids = sea::layer(&marked, wet.as_ref(), &blocks);
        Generated {
            blocks: ChunkStorage::from_fn(|at| blocks[at.index()]),
            fluids,
        }
    }

    /// The highest cave cell each block column of chunk column `pos` may hold in a world with
    /// fluid on its land, `None` without any ([`sea::seal`]): from its own and its side
    /// neighbours' terrain bands and levels.
    pub(super) fn seals(&self, pos: ChunkPos) -> Option<Arc<Box<[Seal]>>> {
        if !self.has_fluid() {
            return None;
        }
        Some(self.seals.get(pos.x, pos.z, || {
            let columns = self.column_data(pos);
            let beside = self.beside(pos);
            (0..COLUMNS)
                .zip(beside.iter())
                .filter_map(|(i, &beside)| Some(sea::seal(columns.beside(i)?, beside)))
                .collect()
        }))
    }

    /// What the four side neighbours of each block column of chunk column `pos` may hold, from 2D
    /// noises alone but beside a course.
    fn beside(&self, pos: ChunkPos) -> Arc<Box<[Beside]>> {
        self.besides.get(pos.x, pos.z, || {
            let columns = self.column_data(pos);
            let origin = ChunkPos::new(pos.x, 0, pos.z).block(LocalPos::default());
            // Beside a course no column stands alone: its whole chunk column gives it.
            let around = [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(dx, dz)| {
                let chunk = ChunkPos::new(pos.x + dx, 0, pos.z + dz);
                let course = self.sampler.may_meet_course(chunk.x, chunk.z);
                (dx, dz, course.then(|| self.column_data(chunk)))
            });
            // A column of this chunk column, or one just beside it.
            let at = |lx: i32, lz: i32| {
                let (dx, dz) = (lx.div_euclid(CHUNK_SIZE), lz.div_euclid(CHUNK_SIZE));
                let i =
                    (lx.rem_euclid(CHUNK_SIZE) + CHUNK_SIZE * lz.rem_euclid(CHUNK_SIZE)) as usize;
                let held = if (dx, dz) == (0, 0) {
                    Some(&columns)
                } else {
                    around
                        .iter()
                        .find(|side| (side.0, side.1) == (dx, dz))
                        .and_then(|side| side.2.as_ref())
                };
                held.and_then(|columns| columns.beside(i))
                    .unwrap_or_else(|| self.sampler.beside(origin.x + lx, origin.z + lz))
            };
            (0..COLUMNS as i32)
                .map(|i| {
                    let (lx, lz) = (i % CHUNK_SIZE, i / CHUNK_SIZE);
                    let [a, b, c, d] =
                        [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(dx, dz)| at(lx + dx, lz + dz));
                    a.and(b).and(c).and(d)
                })
                .collect()
        })
    }
}
