//! Veins: lodes of a block laid in the rock, from the `veins` of the settings
//! (`game_content::worldgen::VeinSettings`, `docs/specs/veins.md`).
//!
//! **Pulled, never pushed.** Space is cut in cubes; each kind tries one vein in each of its cubes,
//! and everything about it (whether it is there, its middle, its size, its way) is drawn from a
//! hash of the seed, the kind's salt and the cube. A chunk asks every cube a vein could reach it
//! from and writes its own cells alone, so two chunks agree on a vein that crosses both without
//! either reading the other.
//!
//! **Order.** Kinds are laid one after the other in the order of the settings, and a cell is taken
//! only where it holds a block of the kind's `into`, and takes the look that rock has of it: a vein across two
//! rocks wears both. Two veins of one kind that meet write the
//! same block: the order of the cubes changes nothing.
//!
//! **After the caves, in the rock alone.** What is written is a full cube in the place of another
//! (validated), so it opens nothing, holds what stood on the rock, and moves no top; the block at
//! the top of a column stays, so the land seen from above is what its columns say.
//!
//! **Hollow ones** are air inside their block, a wall around it, and open nothing either. What a cell is comes from
//! the vein alone, so its wall closes it across chunks; then a cell stays wall where air would be wrong ([`Over`]):
//! near the ground, whose loose blocks would fall and whose fluid would run in; over and under cave air, where
//! what grows in the caves hangs. A cave so opens one from its sides. None is where a pool of the caves may be.
//!
//! **What a chunk without any costs.** [`Veins::near`] is asked before a deep chunk is filled: most
//! kinds are out by their heights or their regions, and a chunk no vein reaches stays uniform.

use std::collections::BTreeMap;

use game_content::worldgen::{
    BiomeSettings, FieldGraph, RockSettings, VeinHeights, VeinSettings, VeinShare,
};
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, Face, LocalPos};

use crate::caves::{Carved, Caves};
use crate::column::{COLUMNS, ColumnData, ColumnSampler};
use crate::fields::Mask;
use crate::noise::Noise2d;
use crate::sea::Seal;
use crate::{Biome, WorldGenError, block_id, hash};

/// The kinds of veins of a generator, resolved.
pub(crate) struct Veins(Box<[Kind]>);

struct Kind {
    /// What it takes the place of, each with what it lays there.
    into: Box<[(BlockId, BlockId)]>,
    /// Hash of its salt.
    salt: u64,
    cell: i32,
    chance: f32,
    heights: Heights,
    length: (i32, i32),
    radius: (f32, f32),
    taper: f32,
    rise: f32,
    y_scale: f32,
    fill: f32,
    /// What lies around its block, from the outside in, each with how deep in the vein it ends.
    shells: Box<[(BlockId, f32)]>,
    hollow: Option<Hollow>,
    region: Option<(Noise2d, f32)>,
    /// Where its middle may be.
    mask: Mask,
    /// The biomes it lies under; every one when empty.
    biomes: Box<[Biome]>,
    /// The farthest one of its blocks is from its middle, along any axis.
    reach: i32,
}

/// The air inside a vein.
struct Hollow {
    /// How deep in the vein its wall begins, and ends.
    wall: (f32, f32),
    /// What stands on its floor, and the chance of it.
    floor: Option<(BlockId, f32)>,
}

/// What a vein is in one of its cells.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Shell(BlockId),
    /// Its own block.
    Own,
    Air,
}

/// How far over the air of a hollow the caves are known, and under it: a cave, and what lies on its floor.
pub(crate) const SIGHT: i32 = 2;
/// The blocks between that air and the ground's lowest layer: what lies under a layer, then one of rock.
pub(crate) const UNDER_GROUND: i32 = 2;

/// What a hollow must not open: the land over a chunk, and its caves.
#[derive(Default)]
pub(crate) struct Over<'a> {
    /// `None` far below every top.
    pub(crate) columns: Option<&'a ColumnData>,
    /// How high air may be for the fluid of each block column, `None` where there is none near.
    pub(crate) seals: Option<&'a [Seal]>,
    /// `None` where no cave is.
    pub(crate) caves: Option<&'a Carved<'a>>,
    /// The most blocks the ground is made of, over the rock.
    pub(crate) layers: i32,
}

/// How the chance changes with the height, or the depth under the ground.
struct Heights {
    under_ground: bool,
    points: Box<[VeinShare]>,
}

impl Heights {
    /// The share at `at`: on a straight line between two points, theirs beyond the ends.
    fn share(&self, at: i32) -> f32 {
        let after = self.points.partition_point(|point| point.at <= at);
        let before = after.checked_sub(1).and_then(|i| self.points.get(i));
        match (before, self.points.get(after)) {
            (Some(low), Some(high)) => {
                // `at` goes up from one point to the next (validated): never a division by 0.
                let along = (at - low.at) as f32 / (high.at - low.at) as f32;
                low.share + (high.share - low.share) * along
            }
            (Some(end), None) | (None, Some(end)) => end.share,
            (None, None) => 0.0,
        }
    }

    /// Whether a middle between the heights `low` and `high` may have a share above 0. Of depths,
    /// always: the ground is not known.
    fn may_hold(&self, low: i32, high: i32) -> bool {
        self.under_ground
            || self.share(low) > 0.0
            || self.share(high) > 0.0
            || (self.points.iter()).any(|p| (low..=high).contains(&p.at) && p.share > 0.0)
    }
}

/// One vein: a spindle around its middle.
struct Vein<'a> {
    kind: &'a Kind,
    middle: BlockPos,
    /// From its middle to one of its ends, its height scaled as its section is.
    half: [f32; 3],
    /// 1 over the squared length of `half`; 0 for a lump.
    per_square: f32,
    radius: f32,
    /// The farthest its blocks are from its middle, along each axis: at most its kind's `reach`.
    far: [i32; 3],
}

impl Vein<'_> {
    /// How far the cell `at` is from its axis, squared, and how thick it is there.
    fn off(&self, at: BlockPos) -> (f32, f32) {
        let to = [
            (at.x - self.middle.x) as f32,
            (at.y - self.middle.y) as f32 * self.kind.y_scale,
            (at.z - self.middle.z) as f32,
        ];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        // Along the axis: -1 at one end, 1 at the other.
        let along = (dot(to, self.half) * self.per_square).clamp(-1.0, 1.0);
        let off = [
            to[0] - self.half[0] * along,
            to[1] - self.half[1] * along,
            to[2] - self.half[2] * along,
        ];
        let radius = self.radius * (1.0 - self.kind.taper * along * along);
        (dot(off, off), radius)
    }

    /// Whether the cell `at` lies in the spindle, the rock left in it included.
    #[cfg(test)]
    fn holds(&self, at: BlockPos) -> bool {
        self.part(at).is_some()
    }

    /// What it is in the cell `at`, `None` outside.
    fn part(&self, at: BlockPos) -> Option<Part> {
        let (square, radius) = self.off(at);
        if square > radius * radius {
            return None;
        }
        if self.kind.shells.is_empty() && self.kind.hollow.is_none() {
            return Some(Part::Own);
        }
        let depth = radius - square.sqrt();
        if let Some(&(shell, _)) = self.kind.shells.iter().find(|(_, end)| depth < *end) {
            return Some(Part::Shell(shell));
        }
        Some(match &self.kind.hollow {
            Some(hollow) if depth >= hollow.wall.1 && self.is_walled(at, hollow.wall.0) => {
                Part::Air
            }
            _ => Part::Own,
        })
    }

    /// Whether a pool of `caves` may be in it or just beside.
    fn may_meet(&self, caves: &Caves) -> bool {
        let [x, y, z] = self.far.map(|far| far + 1);
        let BlockPos {
            x: mx,
            y: my,
            z: mz,
        } = self.middle;
        caves.may_pool(
            BlockPos::new(mx - x, my - y, mz - z),
            BlockPos::new(mx + x, my + y, mz + z),
        )
    }

    /// Whether every cell beside `at` is as deep as its wall at the least: no thin end, no flat side lets the air out.
    fn is_walled(&self, at: BlockPos, wall: f32) -> bool {
        Face::ALL.into_iter().all(|face| {
            let (square, radius) = self.off(face.neighbor(at));
            radius - square.sqrt() >= wall
        })
    }
}

/// A draw of `bits` in `0..1`: its 24 highest bits, exact in an `f32`.
fn unit(bits: u64) -> f32 {
    (bits >> 40) as f32 / 16_777_216.0
}

/// The draws of a vein, each by its number: another one never moves the others.
#[derive(Clone, Copy)]
struct Draws(u64);

impl Draws {
    const CHANCE: u64 = 0;
    const X: u64 = 1;
    const Y: u64 = 2;
    const Z: u64 = 3;
    const LENGTH: u64 = 4;
    const RADIUS: u64 = 5;
    const EAST: u64 = 6;
    const SOUTH: u64 = 7;
    const RISE: u64 = 8;

    fn bits(self, number: u64) -> u64 {
        hash::splitmix64(self.0 ^ hash::splitmix64(number))
    }

    /// In `0..1`.
    fn unit(self, number: u64) -> f32 {
        unit(self.bits(number))
    }

    /// In `-1..1`.
    fn signed(self, number: u64) -> f32 {
        self.unit(number) * 2.0 - 1.0
    }

    /// In `0..below`, `below` above 0.
    fn under(self, number: u64, below: i32) -> i32 {
        // The remainder is under an `i32`.
        (self.bits(number) % u64::from(below.unsigned_abs().max(1))) as i32
    }
}

impl Kind {
    /// The vein of the cube `cube`, if it has one. `sampler` gives the land above it.
    fn vein(&self, seed: u64, cube: [i32; 3], sampler: &ColumnSampler) -> Option<Vein<'_>> {
        let [cx, cy, cz] = cube;
        let draws = Draws(hash::cell(seed, self.salt, cx, cy, cz));
        let chance = draws.unit(Draws::CHANCE);
        if chance >= self.chance {
            return None;
        }
        let middle = BlockPos::new(
            cx * self.cell + draws.under(Draws::X, self.cell),
            cy * self.cell + draws.under(Draws::Y, self.cell),
            cz * self.cell + draws.under(Draws::Z, self.cell),
        );
        let there = |share: f32| chance < self.chance * share;
        if !self.heights.under_ground && !there(self.heights.share(middle.y)) {
            return None;
        }
        if let Some((noise, threshold)) = &self.region
            && noise.sample(middle.x, middle.z) <= *threshold
        {
            return None;
        }
        if !self.mask.is_at(middle.x, middle.z) {
            return None;
        }
        // The land above last: the costliest to ask, and only of those that depend on it.
        if self.heights.under_ground || !self.biomes.is_empty() {
            let above = sampler.estimate(middle.x, middle.z);
            let depth = (above.surface - middle.y).max(0);
            if self.heights.under_ground && !there(self.heights.share(depth)) {
                return None;
            }
            if !self.biomes.is_empty() && !self.biomes.contains(&above.biome) {
                return None;
            }
        }
        let (shortest, longest) = self.length;
        let length = shortest + draws.under(Draws::LENGTH, longest - shortest + 1);
        let (thin, thick) = self.radius;
        let radius = (thin + (thick - thin) * draws.unit(Draws::RADIUS)).min(thick);
        // Which way it runs: a point of a square around it, brought to a length of 1. Too near the
        // middle for that, it runs east.
        let (east, south) = (draws.signed(Draws::EAST), draws.signed(Draws::SOUTH));
        let long = (east * east + south * south).sqrt();
        let (east, south) = if long < 0.01 {
            (1.0, 0.0)
        } else {
            (east / long, south / long)
        };
        let up = self.rise * draws.signed(Draws::RISE);
        let step = length as f32 * 0.5 / (1.0 + up * up).sqrt();
        let half = [east * step, up * step * self.y_scale, south * step];
        let square = half[0] * half[0] + half[1] * half[1] + half[2] * half[2];
        // Rounded once for the vein, whoever asks: two chunks cut it alike.
        let far = |half: f32, scale: f32| {
            let far = ((half.abs() + radius) / scale).ceil() as i32;
            far.min(self.reach)
        };
        Some(Vein {
            kind: self,
            middle,
            half,
            per_square: if square > 0.0 { 1.0 / square } else { 0.0 },
            radius,
            far: [
                far(half[0], 1.0),
                far(half[1], self.y_scale),
                far(half[2], 1.0),
            ],
        })
    }

    /// Whether the cell `at` of a vein is there: `fill` of them are.
    fn is_filled(&self, seed: u64, at: BlockPos) -> bool {
        // Never the draw of a cube: the salt is mixed once more.
        let salt = hash::splitmix64(self.salt);
        self.fill >= 1.0 || unit(hash::cell(seed, salt, at.x, at.y, at.z)) < self.fill
    }
}

impl Over<'_> {
    /// Whether the cell at height `y` of block column `i` is the top of its column.
    fn is_top(&self, i: usize, y: i32) -> bool {
        let column = self.columns.and_then(|all| all.columns.get(i));
        column.is_some_and(|column| column.height == y)
    }

    /// Whether the rock there may be air.
    fn may_open(&self, i: usize, y: i32) -> bool {
        let shape = self.columns.and_then(|all| all.shapes.get(i));
        let limit = shape.map_or(i32::MAX, |shape| {
            shape.band_bottom() - UNDER_GROUND - self.layers
        });
        let seal = (self.seals.and_then(|seals| seals.get(i))).map_or(i32::MAX, |seal| seal.top);
        let is_cave = |y| self.caves.is_some_and(|caves| caves.is_air(i, y));
        // Nor right under what lies on a cave's floor: it may be a block that falls.
        y <= limit.min(seal) && !(1..=SIGHT).any(|up| is_cave(y + up)) && !is_cave(y - 1)
    }
}

/// The veins that may reach a chunk, in the order they are laid.
pub(crate) struct Near<'a> {
    veins: Vec<Vein<'a>>,
    seed: u64,
    /// The chunk's first block.
    origin: BlockPos,
}

impl Veins {
    /// Whether a kind is hollow.
    pub(crate) fn may_open(&self) -> bool {
        self.0.iter().any(|kind| kind.hollow.is_some())
    }

    /// `None` without any kind. `land`: every block the rock may be, which a kind that says nothing of it goes
    /// into; `rocks`: what veins become in some of them; `graph`: the settings' own.
    pub(crate) fn new(
        seed: u64,
        veins: &[VeinSettings],
        land: &[BlockId],
        rocks: &[RockSettings],
        graph: &FieldGraph,
        biomes: &[BiomeSettings],
        registry: &BlockRegistry,
    ) -> Result<Option<Self>, WorldGenError> {
        // By rock, what each vein's block is there.
        let id = |name: &String| block_id(registry, name);
        let mut looks: BTreeMap<BlockId, BTreeMap<BlockId, BlockId>> = BTreeMap::new();
        for rock in rocks {
            let veins = rock.veins.iter();
            let veins = veins.map(|(block, look)| Ok((id(block)?, id(look)?)));
            looks.insert(
                id(&rock.block)?,
                veins.collect::<Result<_, WorldGenError>>()?,
            );
        }
        let kinds = veins
            .iter()
            .map(|vein| {
                let own = id(&vein.block)?;
                let named = vein.into.iter().map(id);
                let named = named.collect::<Result<Vec<_>, _>>()?;
                let goes_everywhere = named.is_empty();
                let taken = if goes_everywhere { land } else { &named };
                let mut into = Vec::with_capacity(taken.len());
                for &rock in taken {
                    match looks.get(&rock).map(|veins| veins.get(&own)) {
                        Some(Some(&look)) => into.push((rock, look)),
                        // It goes round this one.
                        Some(None) if goes_everywhere => {}
                        Some(None) | None => into.push((rock, own)),
                    }
                }
                let under = |(i, biome): (usize, &BiomeSettings)| {
                    // At most 256 biomes (validated), so the index fits.
                    let number = Biome(u8::try_from(i).unwrap_or(u8::MAX));
                    let is_named = vein.biomes.iter().any(|name| biome.is_named(name));
                    is_named.then_some(number)
                };
                let mut deep = 0.0;
                let shells = vein.shells.iter().map(|shell| {
                    deep += shell.thick;
                    Ok((id(&shell.block)?, deep))
                });
                let shells = shells.collect::<Result<Box<[_]>, WorldGenError>>()?;
                let hollow = vein.hollow.as_ref().map(|hollow| {
                    let floor = hollow.floor.as_ref();
                    let floor = floor
                        .map(|floor| Ok::<_, WorldGenError>((id(&floor.block)?, floor.chance)));
                    Ok::<_, WorldGenError>(Hollow {
                        wall: (deep, deep + hollow.lining),
                        floor: floor.transpose()?,
                    })
                });
                Ok(Kind {
                    shells,
                    hollow: hollow.transpose()?,
                    into: into.into(),
                    salt: hash::salt(&vein.salt),
                    cell: vein.cell,
                    chance: vein.chance,
                    heights: Heights {
                        under_ground: matches!(vein.heights, VeinHeights::Depth(_)),
                        points: vein.heights.points().into(),
                    },
                    length: (vein.length.min, vein.length.max),
                    radius: (vein.radius.min, vein.radius.max),
                    taper: vein.taper,
                    rise: vein.rise,
                    y_scale: vein.y_scale,
                    fill: vein.fill,
                    region: vein
                        .region
                        .as_ref()
                        .map(|region| (Noise2d::new(seed, &region.noise), region.threshold)),
                    mask: Mask::new(seed, graph, vein.mask.as_deref()),
                    biomes: biomes.iter().enumerate().filter_map(under).collect(),
                    reach: vein.reach(),
                })
            })
            .collect::<Result<Box<[Kind]>, WorldGenError>>()?;
        Ok((!kinds.is_empty()).then_some(Self(kinds)))
    }

    /// The veins that may reach the chunk at `pos`, `None` when none does. `caves`: the generator's.
    pub(crate) fn near(
        &self,
        seed: u64,
        pos: ChunkPos,
        sampler: &ColumnSampler,
        caves: Option<&Caves>,
    ) -> Option<Near<'_>> {
        self.within(seed, pos, sampler, caves, 0)
    }

    /// [`Self::near`], asking the cubes `wider` blocks farther than a vein reaches: the reference
    /// the reach is tested against.
    fn within(
        &self,
        seed: u64,
        pos: ChunkPos,
        sampler: &ColumnSampler,
        caves: Option<&Caves>,
        wider: i32,
    ) -> Option<Near<'_>> {
        let origin = pos.block(LocalPos::default());
        let mut veins = Vec::new();
        for kind in &self.0 {
            let reach = kind.reach + wider;
            let cubes = |from: i32| {
                let (first, last) = (from - reach, from + CHUNK_SIZE - 1 + reach);
                first.div_euclid(kind.cell)..=last.div_euclid(kind.cell)
            };
            for cy in cubes(origin.y) {
                let low = cy * kind.cell;
                if !kind.heights.may_hold(low, low + kind.cell - 1) {
                    continue;
                }
                for cz in cubes(origin.z) {
                    for cx in cubes(origin.x) {
                        veins.extend(kind.vein(seed, [cx, cy, cz], sampler));
                    }
                }
            }
        }
        let mut near = Near {
            veins,
            seed,
            origin,
        };
        if let Some(caves) = caves {
            // Asked of those of this chunk alone: a pool is read at each of their places.
            let mut all = std::mem::take(&mut near.veins);
            all.retain(|vein| {
                vein.kind.hollow.is_none() || (near.cells(vein).is_some() && !vein.may_meet(caves))
            });
            near.veins = all;
        }
        (near.veins.iter())
            .any(|vein| near.cells(vein).is_some())
            .then_some(near)
    }
}

/// The cells of a chunk a vein may take: first and last along x, y and z, from the chunk's first
/// block.
type Cells = [(i32, i32); 3];

impl Near<'_> {
    /// `None` when the vein is too far.
    fn cells(&self, vein: &Vein<'_>) -> Option<Cells> {
        let span = |middle: i32, far: i32| {
            let (first, last) = ((middle - far).max(0), (middle + far).min(CHUNK_SIZE - 1));
            (first <= last).then_some((first, last))
        };
        let [far_x, far_y, far_z] = vein.far;
        Some([
            span(vein.middle.x - self.origin.x, far_x)?,
            span(vein.middle.y - self.origin.y, far_y)?,
            span(vein.middle.z - self.origin.z, far_z)?,
        ])
    }

    /// Whether one is hollow.
    pub(crate) fn is_hollow(&self) -> bool {
        self.veins.iter().any(|vein| vein.kind.hollow.is_some())
    }

    /// What the vein `number` is at `at`, in block column `i`, where its own block would be `own`; `None` where it is
    /// not.
    fn block(
        &self,
        number: usize,
        at: BlockPos,
        i: usize,
        own: BlockId,
        over: &Over<'_>,
    ) -> Option<BlockId> {
        let (before, rest) = self.veins.split_at_checked(number)?;
        let vein = rest.first()?;
        let is_open = match vein.part(at)? {
            Part::Shell(shell) => return Some(shell),
            Part::Own => false,
            Part::Air => over.may_open(i, at.y),
        };
        if !is_open {
            return vein.kind.is_filled(self.seed, at).then_some(own);
        }
        let floor = vein.kind.hollow.as_ref().and_then(|hollow| hollow.floor);
        let under = Face::NegY.neighbor(at);
        let stands = floor.filter(|(_, chance)| {
            // Neither a cube's draw nor that of `fill`.
            let salt = hash::splitmix64(hash::splitmix64(vein.kind.salt));
            unit(hash::cell(self.seed, salt, at.x, at.y, at.z)) < *chance
                && vein.part(under) == Some(Part::Own)
                // Another laid first has no wall there: it is open.
                && before.iter().all(|other| other.part(under) != Some(Part::Air))
        });
        Some(stands.map_or(BlockId::AIR, |(block, _)| block))
    }

    /// Lays them in `blocks`, the chunk's own (indexed like [`LocalPos::index`]), under `over`, whose top blocks stay.
    /// Whether a block changed.
    pub(crate) fn lay(&self, over: &Over<'_>, blocks: &mut [BlockId]) -> bool {
        let mut laid = false;
        for (number, vein) in self.veins.iter().enumerate() {
            let Some([xs, ys, zs]) = self.cells(vein) else {
                continue;
            };
            for y in ys.0..=ys.1 {
                for z in zs.0..=zs.1 {
                    for x in xs.0..=xs.1 {
                        // In the chunk, so 0 or more.
                        let column = (x + CHUNK_SIZE * z) as usize;
                        let Some(block) = blocks.get_mut(column + COLUMNS * y as usize) else {
                            continue;
                        };
                        let at =
                            BlockPos::new(self.origin.x + x, self.origin.y + y, self.origin.z + z);
                        let mut into = vein.kind.into.iter();
                        if let Some(&(_, own)) = into.find(|(rock, _)| rock == block)
                            && !over.is_top(column, at.y)
                            && let Some(laid_there) = self.block(number, at, column, own, over)
                        {
                            *block = laid_there;
                            laid = true;
                        }
                    }
                }
            }
        }
        laid
    }
}

#[cfg(test)]
mod tests;
