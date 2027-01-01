//! Where features stand: at most one anchor per grid cell of each placement, kept or refused by
//! its own block column alone (level one of [`super`]).

use game_content::worldgen::ClimateFit;
use game_voxel::{BlockId, CHUNK_SIZE};

use super::{Anchor, Features, Kind, Placement, splitmix, unit};
use crate::biome::Biome;
use crate::climate::Climate;
use crate::column::Column;
use crate::hash;

/// Hashed into a candidate's jitter for its dithered biome lookup, apart from the
/// draws that existed before it (a placement without `dither` draws exactly as before).
const DITHER_SALT: u64 = 0x6469_7468_6572_6564;

/// What the terrain of one block column needs from the features' resolver: its biome, the
/// column itself, the block a feature would stand on there.
pub(crate) trait Surface {
    /// The land's biome in the climate of block column `(x, z)`, whatever covers it (cheap: a few
    /// 2D noises).
    fn land_biome(&self, x: i32, z: i32) -> Biome;
    /// Whether [`Self::land_biome`] is one of `biomes`, by biome index: what nearly every candidate ends with,
    /// for less than knowing which one it is.
    fn land_is_of(&self, x: i32, z: i32, biomes: &[bool]) -> bool {
        biomes.get(usize::from(self.land_biome(x, z).0)) == Some(&true)
    }
    /// Which biomes [`Self::land_biome`] may give from `from` to `to`, by biome index: never one too few. `None`
    /// where it is not known.
    fn land_biomes_in(&self, _from: (i32, i32), _to: (i32, i32)) -> Option<Box<[bool]>> {
        None
    }
    /// The biome of block column `(x, z)`, the sea's where it lies under it: its 2D height too.
    fn biome(&self, x: i32, z: i32) -> Biome;
    /// The climate of block column `(x, z)` (2D noises: the fits).
    fn climate(&self, x: i32, z: i32) -> Climate;
    /// Block column `(x, z)` exactly as its chunk column's terrain gives it.
    fn column(&self, x: i32, z: i32) -> Column;
    /// The height of [`Self::column`] alone.
    fn height(&self, x: i32, z: i32) -> i32 {
        self.column(x, z).height
    }
    /// The block at `column.height` in block column `(x, z)`.
    fn surface_block(&self, column: &Column, x: i32, z: i32) -> BlockId;
    /// Whether a cave entrance carves block column `(x, z)`'s top (no feature there).
    fn breached(&self, x: i32, z: i32) -> bool;
}

impl Features {
    /// The features anchored in chunk column `(cx, cz)` (level one): every candidate tested on
    /// its own column alone, read through `surface`.
    pub(crate) fn anchors(
        &self,
        seed: u64,
        cx: i32,
        cz: i32,
        surface: &impl Surface,
    ) -> Box<[Anchor]> {
        let mut found = Vec::new();
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        // Most placements are of biomes far from here: they are left out before any of their cells is asked its climate.
        let dithers = self.placements.iter().map(|placement| placement.dither);
        let far = dithers.max().unwrap_or(0);
        let last = CHUNK_SIZE - 1 + far;
        let around = surface.land_biomes_in((x0 - far, z0 - far), (x0 + last, z0 + last));
        let may_grow = |placement: &&Placement| {
            let Some(around) = around.as_ref().filter(|_| !placement.under) else {
                return true;
            };
            let mut both = placement.biomes.iter().zip(around);
            both.any(|(&grows, &may_be)| grows && may_be)
        };
        for placement in self.placements.iter().filter(may_grow) {
            let cells = CHUNK_SIZE / placement.cell;
            for (i, j) in (0..cells).flat_map(|j| (0..cells).map(move |i| (i, j))) {
                let (ox, oz) = (x0 + i * placement.cell, z0 + j * placement.cell);
                let cell = hash::column(
                    seed,
                    placement.salt,
                    ox.div_euclid(placement.cell),
                    oz.div_euclid(placement.cell),
                );
                if let Some(anchor) = self.candidate(placement, cell, ox, oz, x0, z0, surface) {
                    found.push(anchor);
                }
            }
        }
        found.into_boxed_slice()
    }

    /// The feature of one grid cell (origin `(ox, oz)`, hash `cell`), if the cell grows one.
    #[expect(
        clippy::too_many_arguments,
        reason = "one cell's inputs, called from one place"
    )]
    fn candidate(
        &self,
        placement: &Placement,
        cell: u64,
        ox: i32,
        oz: i32,
        x0: i32,
        z0: i32,
        surface: &impl Surface,
    ) -> Option<Anchor> {
        // At least one column from the cell's sides: the four neighbours of the slope test are in
        // the same chunk column.
        let (x, z, jitter) = placement.anchor_in(cell, ox, oz);
        // A block column of this chunk column, `None` outside it (never wrapped into a row).
        let local = |x: i32, z: i32| {
            let (lx, lz) = (x - x0, z - z0);
            let inside = |v: i32| (0..CHUNK_SIZE).contains(&v);
            (inside(lx) && inside(lz)).then(|| (lx + CHUNK_SIZE * lz) as usize)
        };
        local(x, z)?;
        // The cheapest first: a hash, then the groves' noise, before the climate behind the biome,
        // or the whole land for what stands in the sea.
        let roll = splitmix(jitter);
        // Written so a chance that is not a number keeps nothing.
        let kept = |chance: f32| unit(roll) < chance;
        if !kept(placement.chance) {
            return None;
        }
        let chance = placement.chance_in_groves(x, z);
        if !kept(chance) {
            return None;
        }
        // The biome read a hashed offset away from the anchor, so neighbouring
        // biomes' features interleave along their border (the surface keeps it sharp).
        let (bx, bz) = if placement.dither > 0 {
            let bits = splitmix(jitter ^ DITHER_SALT);
            let span = (2 * placement.dither + 1) as u64;
            let shift = |bits: u64| (bits % span) as i32 - placement.dither;
            (x + shift(bits & 0xFFFF), z + shift((bits >> 16) & 0xFFFF))
        } else {
            (x, z)
        };
        let grows = if placement.under {
            let biome = surface.biome(bx, bz);
            placement.biomes.get(usize::from(biome.0)) == Some(&true)
        } else {
            surface.land_is_of(bx, bz, &placement.biomes)
        };
        if !grows {
            return None;
        }
        if !kept(placement.suited(chance, || surface.climate(x, z))) {
            return None;
        }
        let column = surface.column(x, z);
        // Nothing stands in a course: what flows there is exact, cell by cell.
        if column.course {
            return None;
        }
        // The land's climate goes on under the sea, not what grows there.
        let under = self.under.get(usize::from(column.biome.0)) == Some(&true);
        if under != placement.under {
            return None;
        }
        // The block last: finding it costs the most.
        if !placement.at_height(&column)
            || !placement
                .ground
                .contains(&surface.surface_block(&column, x, z))
        {
            return None;
        }
        let steep = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
            local(x + dx, z + dz).is_none()
                || (surface.height(x + dx, z + dz) - column.height).abs() > placement.max_slope
        });
        if steep || surface.breached(x, z) {
            return None;
        }
        let chosen = self.choose(placement, roll, || surface.climate(x, z))?;
        let kind = self.kinds.get(usize::from(chosen.kind))?;
        Some(Anchor {
            x,
            y: kind.anchor_height(&column),
            z,
            kind: chosen.kind,
            class: u8::try_from(chosen.class).ok()?,
            program: u16::try_from(chosen.program).ok()?,
            turns: chosen.turns,
            reach: kind.reach,
            hash: cell,
        })
    }

    /// The kind, size class, program and turns of the feature `placement` keeps with `roll`, where
    /// `climate` is its anchor's.
    pub(super) fn choose(
        &self,
        placement: &Placement,
        roll: u64,
        climate: impl FnOnce() -> Climate,
    ) -> Option<Chosen> {
        let choice = splitmix(roll);
        let kind_index = if placement.kinds.iter().any(|&(_, _, fit)| fit.is_some()) {
            // Each weight times its kind's fit at the anchor's climate; nothing
            // grows where every kind's weight fell to 0.
            let climate = climate();
            let weight = |&(_, weight, fit): &(u16, u32, Option<ClimateFit>)| {
                weight as f32 * fit.map_or(1.0, |fit| fit.at(climate.temperature, climate.humidity))
            };
            let total: f32 = placement.kinds.iter().map(weight).sum();
            // Written so a total that is not a number grows nothing.
            if total.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                return None;
            }
            let mut left = unit(choice) * total;
            let mut chosen = None;
            for entry in placement.kinds.iter() {
                let w = weight(entry);
                if w > 0.0 {
                    chosen = Some(entry.0);
                    if left < w {
                        break;
                    }
                    left -= w;
                }
            }
            chosen?
        } else {
            let mut left = (choice % u64::from(placement.total)) as u32;
            placement
                .kinds
                .iter()
                .find(|&&(_, weight, _)| {
                    if left < weight {
                        true
                    } else {
                        left -= weight;
                        false
                    }
                })?
                .0
        };
        let kind = self.kinds.get(usize::from(kind_index))?;
        let picks = splitmix(choice ^ kind.salt);
        let class = (picks & 0xFFFF) as usize % kind.classes.len().max(1);
        let programs = kind.classes.get(class)?.len();
        if programs == 0 {
            return None;
        }
        let program = ((picks >> 16) & 0xFFFF) as usize % programs;
        Some(Chosen {
            kind: kind_index,
            class,
            program,
            turns: ((picks >> 32) & 3) as u8,
        })
    }
}

/// What a kept candidate is.
pub(super) struct Chosen {
    pub(super) kind: u16,
    pub(super) class: usize,
    pub(super) program: usize,
    /// Quarter turns counter-clockwise seen from above.
    pub(super) turns: u8,
}

impl Placement {
    /// The lowest and the highest distance, along x and along z, from a cell's origin to its
    /// anchor: at least one column from its sides (validated `spread <= cell / 2 - 1`).
    pub(super) fn jitter_span(&self) -> (i32, i32) {
        let low = self.cell / 2 - self.spread;
        (low, low + (2 * self.spread - 1).max(0))
    }

    /// The block column of the anchor in the cell of origin `(ox, oz)` and hash `cell`, and the
    /// hash its later draws come from.
    pub(super) fn anchor_in(&self, cell: u64, ox: i32, oz: i32) -> (i32, i32, u64) {
        let jitter = splitmix(cell);
        let (low, high) = self.jitter_span();
        let offset = |bits: u64| low + ((bits & 0xFFFF) % (high - low + 1) as u64) as i32;
        (ox + offset(jitter), oz + offset(jitter >> 32), jitter)
    }

    /// The share of its cells that keep their feature at block column `(x, z)`, of climate
    /// `climate`.
    pub(super) fn chance_at(&self, x: i32, z: i32, climate: impl FnOnce() -> Climate) -> f32 {
        self.suited(self.chance_in_groves(x, z), climate)
    }

    /// What the groves leave of its chance at block column `(x, z)`: never more than all of it.
    fn chance_in_groves(&self, x: i32, z: i32) -> f32 {
        self.groves.as_ref().map_or(self.chance, |groves| {
            let n = groves.noise.sample(x, z);
            self.chance * ((n - groves.low) / (groves.high - groves.low)).clamp(0.0, 1.0)
        })
    }

    /// What `climate` leaves of `chance`: denser where it suits the placement, never more than all
    /// of it.
    fn suited(&self, chance: f32, climate: impl FnOnce() -> Climate) -> f32 {
        self.density.map_or(chance, |fit| {
            let climate = climate();
            chance * fit.at(climate.temperature, climate.humidity)
        })
    }

    /// Whether `column` is as high from the sea as its features ask.
    pub(super) fn at_height(&self, column: &Column) -> bool {
        self.above_sea
            .is_none_or(|(low, high)| (low..=high).contains(&(column.height - column.level)))
    }
}

impl Kind {
    /// The cell its anchor takes over `column`: just above the ground, or its lift above the
    /// ground or the sea.
    pub(super) fn anchor_height(&self, column: &Column) -> i32 {
        let stands_on = if self.lift > 0 {
            column.height.max(column.level) + self.lift
        } else {
            column.height
        };
        stands_on + 1
    }
}
