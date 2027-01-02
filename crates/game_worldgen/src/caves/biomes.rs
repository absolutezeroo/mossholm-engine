//! What a cave biome puts in the caves carved: the covers and scatters of floors and ceilings,
//! the tapered stacks and the large formations, each cell chosen by a hash of its anchor.

use game_content::worldgen::CaveSurface;
use game_voxel::{BlockId, BlockPos, CHUNK_SIZE};

use super::{Biome, CaveChunk, Caves, ColumnDeco, Formation};
use crate::climate::Climate;
use crate::column::{COLUMNS, Column, ColumnData};
use crate::hash;
use crate::rocks::RockColumn;

/// What a cave biome asks of the land over a cell.
#[derive(Clone, Copy)]
pub(crate) struct Above<'a> {
    pub(crate) climate: &'a Climate,
    /// The column's top solid block.
    pub(crate) top: i32,
    pub(crate) biome: crate::Biome,
    /// `None` in a world without.
    pub(crate) province: Option<u8>,
}

impl<'a> Above<'a> {
    /// Over block column `i` of a chunk column, `rocks` its own.
    pub(super) fn of(column: &'a Column, rocks: Option<&RockColumn>, i: usize) -> Self {
        Self {
            climate: &column.climate,
            top: column.height,
            biome: column.biome,
            province: rocks.and_then(|rocks| rocks.province(i)),
        }
    }
}

impl Biome {
    /// Whether it says where it is.
    fn is_told(&self) -> bool {
        self.within.is_some() || self.provinces.is_some()
    }

    fn may_be_under(&self, above: &Above<'_>) -> bool {
        let biome = usize::from(above.biome.0);
        let province = above.province;
        (self.within.as_ref()).is_none_or(|within| within.get(biome) == Some(&true))
            && (self.provinces.as_ref())
                .is_none_or(|all| province.is_some_and(|own| all.contains(&own)))
    }
}

impl Caves {
    /// The large formations of the chunk at `origin`: each gap of cave air of each
    /// block column at least a formation's radius from its chunk column's sides gets the
    /// formation its floor's (rising) or ceiling's (hanging) biome grows there, chosen by a hash
    /// of the anchor cell, its height cut to the gap as a tapered stack's; a stepped cone, its
    /// foundation sunk, written only into cave air of this chunk column. Where two
    /// formations meet, each cell takes the larger key (the rule features merge by:
    /// commutative, so the order anchors are visited in never matters).
    pub(super) fn place_formations(
        &self,
        chunk: &CaveChunk,
        field: &[u64],
        origin: BlockPos,
        (columns, rocks): (&ColumnData, Option<&RockColumn>),
        blocks: &mut [BlockId],
    ) {
        if self.biomes.iter().all(|biome| biome.formations.is_empty()) {
            return;
        }
        let reach = chunk.reach;
        let window = CHUNK_SIZE + 2 * reach;
        let base = origin.y - reach;
        let side = CHUNK_SIZE as usize;
        let cave_air = |i: usize, y: i32| {
            let bit = y - base;
            (0..window).contains(&bit) && field.get(i).is_some_and(|bits| bits >> bit & 1 != 0)
        };
        // Per cell of this chunk a formation writes: the largest key and its block.
        let mut best: Vec<(u64, BlockId)> = Vec::new();
        for (i, &bits) in field.iter().enumerate() {
            let Some(column) = columns.columns.get(i).filter(|_| bits != 0) else {
                continue;
            };
            let (lx, lz) = ((i % side) as i32, (i / side) as i32);
            let (x, z) = (origin.x + lx, origin.z + lz);
            let above = Above::of(column, rocks, i);
            let mut y = base;
            while y < base + window {
                if !cave_air(i, y) {
                    y += 1;
                    continue;
                }
                let mut top = y;
                while cave_air(i, top + 1) {
                    top += 1;
                }
                let (floor, ceiling) = (y - 1, top + 1);
                y = top + 1;
                // A ceiling above the column's terrain top is the open sky over an entrance: no
                // ceiling, and a gap as long as an unseen one.
                let (floor_seen, ceiling_seen) = (
                    floor >= base,
                    ceiling < base + window && ceiling <= column.height,
                );
                let gap = if floor_seen && ceiling_seen {
                    top - floor
                } else {
                    i32::MAX / 2
                };
                for (anchor, seen, surface) in [
                    (floor, floor_seen, CaveSurface::Floor),
                    (ceiling, ceiling_seen, CaveSurface::Ceiling),
                ] {
                    let Some((formation, radius, height, key)) = seen
                        .then(|| self.formation_at(&above, anchor, x, z, surface))
                        .flatten()
                    else {
                        continue;
                    };
                    // Inside its chunk column.
                    let inside = |v: i32| radius <= v && v < CHUNK_SIZE - radius;
                    if !(inside(lx) && inside(lz)) {
                        continue;
                    }
                    let height = height.min(gap);
                    // Away from the anchor: up from a floor, down from a ceiling.
                    let step = if surface == CaveSurface::Floor { 1 } else { -1 };
                    // Its foundation is at level 0 and under it.
                    for level in -formation.sunk..=height {
                        let width = formation.width(level, radius, height);
                        let at = anchor + step * level;
                        let dy = at - origin.y;
                        if !(0..CHUNK_SIZE).contains(&dy) {
                            continue;
                        }
                        for dz in -width..=width {
                            for dx in -width..=width {
                                // A rounded square: no corner past radius 1.
                                if width > 1 && dx.abs() == width && dz.abs() == width {
                                    continue;
                                }
                                let j = ((lx + dx) + CHUNK_SIZE * (lz + dz)) as usize;
                                // Never into an entrance.
                                let in_tube =
                                    chunk.tube.as_ref().is_some_and(|t| t.contains(j, at));
                                if !cave_air(j, at) || in_tube {
                                    continue;
                                }
                                if best.is_empty() {
                                    best = vec![(0, BlockId::AIR); blocks.len()];
                                }
                                let index = j + dy as usize * COLUMNS;
                                if let Some(cell) = best.get_mut(index)
                                    && key > cell.0
                                {
                                    *cell = (key, formation.block);
                                }
                            }
                        }
                    }
                }
            }
        }
        for (cell, (key, block)) in blocks.iter_mut().zip(best) {
            if key != 0 && *cell == BlockId::AIR {
                *cell = block;
            }
        }
    }

    /// The formation the biome of anchor cell `(x, y, z)` grows from that `surface`, with its
    /// radius, height and merge key: the first of its formations from that surface whose hash
    /// falls under its chance.
    pub(super) fn formation_at(
        &self,
        above: &Above<'_>,
        y: i32,
        x: i32,
        z: i32,
        surface: CaveSurface,
    ) -> Option<(&Formation, i32, i32, u64)> {
        let biome = self.biome_at(above, y)?;
        biome
            .formations
            .iter()
            .filter(|formation| formation.from == surface)
            .find_map(|formation| {
                let cell = hash::splitmix64(
                    hash::column(self.seed, formation.salt, x, z) ^ u64::from(y as u32),
                );
                let roll = (cell >> 40) as f32 / 16_777_216.0;
                let pick = |(low, high): (i32, i32), bits: u64| {
                    low + ((bits & 0xFFFF) % (high - low + 1).max(1) as u64) as i32
                };
                // Never 0 (an empty cell's key): the top bit set.
                let key = cell | 1 << 63;
                (roll < formation.chance).then(|| {
                    (
                        formation,
                        pick(formation.radius, cell),
                        pick(formation.height, cell >> 16),
                        key,
                    )
                })
            })
    }

    /// The tapered stacks of the chunk at `origin`: in each block column, every gap
    /// of cave air the field holds whole (a ceiling and a floor of rock inside its reach) gets
    /// the stack its ceiling's biome hangs there, then the stack its floor's biome raises in
    /// what is left; each chosen by a hash of its anchor cell, its length cut to the gap.
    /// Pure: every chunk the gap crosses writes its own cells of the same stacks.
    pub(crate) fn place_columns(
        &self,
        chunk: &CaveChunk,
        field: &[u64],
        origin: BlockPos,
        (columns, rocks): (&ColumnData, Option<&RockColumn>),
        blocks: &mut [BlockId],
    ) {
        if self
            .biomes
            .iter()
            .all(|biome| biome.columns.is_empty() && biome.formations.is_empty())
        {
            return;
        }
        let reach = chunk.reach;
        let window = CHUNK_SIZE + 2 * reach;
        let base = origin.y - reach;
        for (i, &bits) in field.iter().enumerate() {
            let Some(column) = columns.columns.get(i).filter(|_| bits != 0) else {
                continue;
            };
            let (x, z) = (
                origin.x + (i % CHUNK_SIZE as usize) as i32,
                origin.z + (i / CHUNK_SIZE as usize) as i32,
            );
            let above = Above::of(column, rocks, i);
            let air = |y: i32| {
                let bit = y - base;
                (0..window).contains(&bit) && bits >> bit & 1 != 0
            };
            let mut y = base;
            while y < base + window {
                if !air(y) {
                    y += 1;
                    continue;
                }
                // A gap from `y` up to `top`; whole only if both ends are inside the window.
                let mut top = y;
                while air(top + 1) {
                    top += 1;
                }
                let (floor, ceiling) = (y - 1, top + 1);
                y = top + 1;
                // An end outside the window: its stack cannot reach this chunk, and the gap is
                // at least twice the longest stack (the window reaches that far), so nothing
                // is cut: every chunk the stacks cross computes them alike.
                // A ceiling above the column's terrain top is the open sky over an entrance: no
                // ceiling, and a gap as long as an unseen one.
                let (floor_seen, ceiling_seen) = (
                    floor >= base,
                    ceiling < base + window && ceiling <= column.height,
                );
                let gap = if floor_seen && ceiling_seen {
                    top - floor
                } else {
                    i32::MAX / 2
                };
                let hang = ceiling_seen
                    .then(|| self.column_at(&above, ceiling, x, z, CaveSurface::Ceiling))
                    .flatten()
                    .map(|(deco, length)| (deco.top, length.min(gap)));
                let hung = hang.map_or(0, |(_, length)| length);
                let rise = floor_seen
                    .then(|| self.column_at(&above, floor, x, z, CaveSurface::Floor))
                    .flatten()
                    .map(|(deco, length)| (deco.bottom, length.min(gap - hung)));
                // Into the air the formations left.
                let mut write = |at: i32, block: BlockId| {
                    let dy = at - origin.y;
                    if (0..CHUNK_SIZE).contains(&dy)
                        && let Some(cell) = blocks.get_mut(i + dy as usize * COLUMNS)
                        && *cell == BlockId::AIR
                    {
                        *cell = block;
                    }
                };
                // A stack stops where an entrance passes: it never plugs one, and
                // what it keeps still stands on its rock.
                let in_tube = |y: i32| chunk.tube.as_ref().is_some_and(|t| t.contains(i, y));
                if let Some((block, length)) = hang {
                    for k in (1..=length).take_while(|&k| !in_tube(ceiling - k)) {
                        write(ceiling - k, block);
                    }
                }
                if let Some((block, length)) = rise {
                    for k in (1..=length).take_while(|&k| !in_tube(floor + k)) {
                        write(floor + k, block);
                    }
                }
            }
        }
    }

    /// The tapered stack the biome of anchor cell `(x, y, z)` grows from that `surface`, and its
    /// length: the first of its columns from that surface whose hash falls under its chance.
    pub(super) fn column_at(
        &self,
        above: &Above<'_>,
        y: i32,
        x: i32,
        z: i32,
        surface: CaveSurface,
    ) -> Option<(&ColumnDeco, i32)> {
        let biome = self.biome_at(above, y)?;
        biome
            .columns
            .iter()
            .filter(|deco| deco.from == surface)
            .find_map(|deco| {
                let cell = hash::splitmix64(
                    hash::column(self.seed, deco.salt, x, z) ^ u64::from(y as u32),
                );
                // 24 bits: exact in `f32`, in [0, 1).
                let roll = (cell >> 40) as f32 / 16_777_216.0;
                let width = (deco.length.1 - deco.length.0 + 1).max(1) as u64;
                let length = deco.length.0 + ((cell & 0xFFFF) % width) as i32;
                (roll < deco.chance).then_some((deco, length))
            })
    }

    /// The cave biome of cell `y` of `column`: the nearest climate point among the biomes that
    /// may be under that land and whose depth window (below the column's top) holds it, those that say where they are
    /// before the others; on a tie, the first listed.
    pub(super) fn biome_at(&self, above: &Above<'_>, y: i32) -> Option<&Biome> {
        self.biomes.get(self.biome_index(above, y)?)
    }

    /// Whether a biome asks for that of the land, and for the province.
    pub(crate) fn ask(&self) -> (bool, bool) {
        let any = |asks: fn(&Biome) -> bool| self.biomes.iter().any(asks);
        (
            any(|biome| biome.within.is_some()),
            any(|biome| biome.provinces.is_some()),
        )
    }

    /// [`Self::biome_at`] by its index in the settings' table.
    pub(crate) fn biome_index(&self, above: &Above<'_>, y: i32) -> Option<usize> {
        let depth = above.top - y;
        let (t, h) = (above.climate.temperature, above.climate.humidity);
        // Whether it says where it is, how far its climate is, which it is.
        let mut best: Option<(bool, f32, usize)> = None;
        for (i, biome) in self.biomes.iter().enumerate() {
            if !(biome.depth.0..=biome.depth.1).contains(&depth) || !biome.may_be_under(above) {
                continue;
            }
            let (dt, dh) = (biome.climate.0 - t, biome.climate.1 - h);
            let (is_told, distance) = (biome.is_told(), dt * dt + dh * dh);
            if best.is_none_or(|(told, nearest, _)| {
                (is_told && !told) || (is_told == told && distance < nearest)
            }) {
                best = Some((is_told, distance, i));
            }
        }
        best.map(|(_, _, i)| i)
    }

    /// What `biome` puts on cell `(x, y, z)` of a cave `surface`: a scatter's block where its
    /// hash falls under its chance (the first that does), else the surface's cover where its
    /// patches allow, else nothing (the rock stays).
    pub(super) fn surface_block(
        &self,
        biome: &Biome,
        surface: CaveSurface,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<BlockId> {
        for scatter in biome.scatter.iter().filter(|scatter| scatter.on == surface) {
            let cell = hash::column(self.seed, scatter.salt, x, z) ^ u64::from(y as u32);
            // 24 bits: exact in `f32`, in [0, 1).
            let roll = (hash::splitmix64(cell) >> 40) as f32 / 16_777_216.0;
            if roll < scatter.chance {
                return Some(scatter.block);
            }
        }
        let cover = match surface {
            CaveSurface::Floor => biome.floor.as_ref(),
            CaveSurface::Ceiling => biome.ceiling.as_ref(),
        }?;
        let patched = cover
            .patches
            .as_ref()
            .is_none_or(|(noise, threshold)| noise.sample(x, z) > *threshold);
        patched.then_some(cover.block)
    }
}
