//! Where features stand: at most one anchor per grid cell of each placement, kept or refused by
//! its own block column alone (level one of [`super`]).

use game_content::ClimateFit;
use game_voxel::{BlockId, CHUNK_SIZE};

use super::{Anchor, Features, Placement, splitmix, unit};
use crate::biome::Biome;
use crate::climate::Climate;
use crate::column::Column;
use crate::hash;

/// Hashed into a candidate's jitter for its dithered biome lookup (stage F6), apart from the
/// draws that existed before it (a placement without `dither` draws exactly as before).
const DITHER_SALT: u64 = 0x6469_7468_6572_6564;

/// What the terrain of one block column needs from the features' resolver: its biome, the
/// column itself, the block a feature would stand on there.
pub(crate) trait Surface {
    /// The land's biome in the climate of block column `(x, z)`, whatever covers it (cheap: a few
    /// 2D noises).
    fn land_biome(&self, x: i32, z: i32) -> Biome;
    /// The biome of block column `(x, z)`, the sea's where it lies under it: its 2D height too.
    fn biome(&self, x: i32, z: i32) -> Biome;
    /// The climate of block column `(x, z)` (2D noises: stage F6's fits).
    fn climate(&self, x: i32, z: i32) -> Climate;
    /// Block column `(x, z)` exactly as its chunk column's terrain gives it.
    fn column(&self, x: i32, z: i32) -> Column;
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
        for placement in &self.placements {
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
        // The anchor: `cell / 2 - spread` to `cell / 2 + spread - 1` from the cell's origin, so
        // at least one column from its sides (validated `spread <= cell / 2 - 1`): the four
        // neighbours of the slope test are in the same chunk column.
        let jitter = splitmix(cell);
        let offset = |bits: u64| {
            let base = placement.cell / 2 - placement.spread;
            if placement.spread == 0 {
                placement.cell / 2
            } else {
                base + ((bits & 0xFFFF) % (2 * placement.spread) as u64) as i32
            }
        };
        let (x, z) = (ox + offset(jitter), oz + offset(jitter >> 32));
        // A block column of this chunk column, `None` outside it (never wrapped into a row).
        let local = |x: i32, z: i32| {
            let (lx, lz) = (x - x0, z - z0);
            let inside = |v: i32| (0..CHUNK_SIZE).contains(&v);
            (inside(lx) && inside(lz)).then(|| (lx + CHUNK_SIZE * lz) as usize)
        };
        local(x, z)?;
        // Stage F6: the biome read a hashed offset away from the anchor, so neighbouring
        // biomes' features interleave along their border (the surface keeps it sharp).
        let (bx, bz) = if placement.dither > 0 {
            let bits = splitmix(jitter ^ DITHER_SALT);
            let span = (2 * placement.dither + 1) as u64;
            let shift = |bits: u64| (bits % span) as i32 - placement.dither;
            (x + shift(bits & 0xFFFF), z + shift((bits >> 16) & 0xFFFF))
        } else {
            (x, z)
        };
        let biome = if placement.under {
            surface.biome(bx, bz)
        } else {
            surface.land_biome(bx, bz)
        };
        if biome != placement.biome {
            return None;
        }
        let roll = splitmix(jitter);
        let mut chance = placement.chance;
        if let Some(groves) = &placement.groves {
            let n = groves.noise.sample(x, z);
            chance *= ((n - groves.low) / (groves.high - groves.low)).clamp(0.0, 1.0);
        }
        // Stage F6: denser where the anchor's climate suits the placement.
        if let Some(fit) = placement.density {
            let climate = surface.climate(x, z);
            chance *= fit.at(climate.temperature, climate.humidity);
        }
        // Written so a chance that is not a number keeps nothing.
        let kept = unit(roll) < chance;
        if !kept {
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
        if placement
            .above_sea
            .is_some_and(|(low, high)| !(low..=high).contains(&(column.height - column.level)))
        {
            return None;
        }
        if !placement
            .ground
            .contains(&surface.surface_block(&column, x, z))
        {
            return None;
        }
        let steep = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
            local(x + dx, z + dz).is_none()
                || (surface.column(x + dx, z + dz).height - column.height).abs()
                    > placement.max_slope
        });
        if steep || surface.breached(x, z) {
            return None;
        }
        let choice = splitmix(roll);
        let kind_index = if placement.kinds.iter().any(|&(_, _, fit)| fit.is_some()) {
            // Stage F6: each weight times its kind's fit at the anchor's climate; nothing
            // grows where every kind's weight fell to 0.
            let climate = surface.climate(x, z);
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
        let stands_on = if kind.lift > 0 {
            column.height.max(column.level) + kind.lift
        } else {
            column.height
        };
        Some(Anchor {
            x,
            y: stands_on + 1,
            z,
            kind: kind_index,
            class: u8::try_from(class).ok()?,
            program: u16::try_from(program).ok()?,
            turns: ((picks >> 32) & 3) as u8,
            reach: kind.reach,
            hash: cell,
        })
    }
}
