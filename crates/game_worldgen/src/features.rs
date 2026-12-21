//! Placed features (ADR 0015 amendment of 2026-12-20, step W5): trees, from the `features`
//! section of `worldgen.ron` (`game_content::FeatureSettings`).
//!
//! **Pull, never push.** Each placement lays a grid over the world whose cells divide 32, so
//! every cell lies in one chunk column, and picks at most one anchor per cell, a hash of the
//! seed, its salt and the cell (level one, [`Features::anchors`], cached per chunk column).
//! Every test that keeps or rejects a candidate reads only its own block column (biome,
//! `Column::height`, the top block, the slope from its four neighbours, which the jitter keeps
//! inside the chunk column) and pure noises, never another tree. The biome is read first from
//! the 2D noises alone, and the real column (its top after the density) only for a candidate
//! that passed it and its chance ([`Surface::column`], forests step F1b): a chunk column's
//! anchors never need its whole terrain. A
//! species reaches at most 32 blocks sideways, so the trees touching a chunk column are among
//! the anchors of the 3×3 chunk columns around it (level two, [`FeatureView`], also cached).
//!
//! **A commutative merge.** A tree writes only into terrain air; where trees overlap, each
//! cell takes the candidate of highest [`key`] (a log above leaves, then the tree's hash, then
//! the block), a maximum, so the result never depends on the order chunks or trees are
//! visited. The same rule gives each block column's highest sky blocker
//! ([`FeatureView::sky_tops`]): what the server's sky predicts for a chunk never saved.
//!
//! Only integer arithmetic and comparisons, and the floats the crate allows (`+ − × ÷`,
//! conversions) for the chances.

use game_content::{BiomeSettings, ContentError, Crown, FeatureSettings, Span, Trunk};
use game_voxel::{BlockId, BlockRegistry, CHUNK_SIZE, is_sky_blocker};

use crate::biome::Biome;
use crate::column::{COLUMNS, Column, ColumnData};
use crate::noise::Noise2d;
use crate::{WorldGenError, block_id, hash};

/// The resolved features of a generator: blocks by id, salts hashed, noises built.
pub(crate) struct Features {
    species: Box<[Species]>,
    placements: Box<[Placement]>,
    /// The highest offset above an anchor any species reaches.
    pub(crate) up: i32,
}

/// A species, resolved.
struct Species {
    /// `hash::salt` of its name: its trees' sizes and skipped leaves.
    salt: u64,
    log: Part,
    leaves: Part,
    trunk: Span,
    radius: Span,
    layers: Span,
    /// Offset of the crown's top layer above the trunk's last log.
    top: i32,
    /// An outer leaf is skipped when its hash's unit value is below this.
    skip: f32,
}

/// A block a tree writes, with what the merge and the sky need of it.
#[derive(Clone, Copy)]
struct Part {
    block: BlockId,
    /// 2 for a log, 1 for leaves: a log always wins a cell over leaves.
    rank: u64,
    blocks_sky: bool,
}

/// A placement, resolved.
struct Placement {
    biome: Biome,
    salt: u64,
    cell: i32,
    spread: i32,
    chance: f32,
    groves: Option<Groves>,
    max_slope: i32,
    soil: Box<[BlockId]>,
    /// `(species index, weight)`.
    species: Box<[(u16, u32)]>,
    /// The weights' sum, at least 1.
    total: u32,
}

struct Groves {
    noise: Noise2d,
    low: f32,
    high: f32,
}

/// One tree placed by a grid: its anchor (the air cell above its column's terrain top), its
/// species and sizes, and the hash that orders it against other trees.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Tree {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) z: i32,
    species: u16,
    trunk: i32,
    radius: i32,
    layers: i32,
    pub(crate) hash: u64,
}

impl Tree {
    /// Whether the tree's box meets the block columns `x0..x0 + 32`, `z0..z0 + 32`.
    fn meets(&self, x0: i32, z0: i32) -> bool {
        let size = CHUNK_SIZE;
        self.x + self.radius >= x0
            && self.x - self.radius < x0 + size
            && self.z + self.radius >= z0
            && self.z - self.radius < z0 + size
    }
}

/// What the terrain of one block column needs from the features' resolver: its biome, the
/// column itself, the block a tree would stand on there.
pub(crate) trait Surface {
    /// The biome of block column `(x, z)`, from its climate alone (cheap: 2D noises).
    fn biome(&self, x: i32, z: i32) -> Biome;
    /// Block column `(x, z)` exactly as its chunk column's terrain gives it.
    fn column(&self, x: i32, z: i32) -> Column;
    /// The block at `column.height` in block column `(x, z)`.
    fn surface_block(&self, column: &Column, x: i32, z: i32) -> BlockId;
    /// Whether a cave entrance carves block column `(x, z)`'s top (no tree there).
    fn breached(&self, x: i32, z: i32) -> bool;
}

/// A merge key: a log above leaves, then the tree's hash, then the block. Never 0 (the rank
/// is at least 1), so 0 means "no feature here".
fn key(part: Part, tree_hash: u64) -> u64 {
    (part.rank << 62) | ((tree_hash >> 18) << 16) | u64::from(part.block.0)
}

/// The value in `[0, 1)` of a hash's 24 high bits (exact in `f32`).
fn unit(hash: u64) -> f32 {
    (hash >> 40) as f32 / 16_777_216.0
}

/// A name `validate_worldgen` should have refused (defensive: `new` validates first).
fn unknown(kind: &'static str, name: &str) -> WorldGenError {
    WorldGenError::Invalid(vec![ContentError::UnknownName {
        at: "features".to_owned(),
        kind,
        name: name.to_owned(),
    }])
}

/// `span.min` plus `value` modulo the span's width: one of its values. Spans are validated
/// (`min <= max`, small), so the width is at least 1 and the sum fits.
fn pick(span: Span, value: u64) -> i32 {
    let width = (span.max - span.min + 1).max(1) as u64;
    span.min + ((value & 0xFFFF) % width) as i32
}

impl Features {
    /// Resolves `settings` (validated by `game_content::validate_worldgen`); `None` when there
    /// is no placement (nothing is ever placed: chunks stay as without features).
    pub(crate) fn new(
        seed: u64,
        settings: &FeatureSettings,
        biomes: &[BiomeSettings],
        registry: &BlockRegistry,
    ) -> Result<Option<Self>, WorldGenError> {
        if settings.placements.is_empty() {
            return Ok(None);
        }
        let part = |name: &str, rank: u64| -> Result<Part, WorldGenError> {
            let block = block_id(registry, name)?;
            Ok(Part {
                block,
                rank,
                blocks_sky: is_sky_blocker(registry, block),
            })
        };
        let species = settings
            .species
            .iter()
            .map(|s| {
                let Trunk::Straight { height: trunk } = s.trunk;
                let Crown::Blob {
                    radius,
                    height,
                    top,
                    skip,
                } = s.crown;
                Ok(Species {
                    salt: hash::salt(&s.name),
                    log: part(&s.log, 2)?,
                    leaves: part(&s.leaves, 1)?,
                    trunk,
                    radius,
                    layers: height,
                    top,
                    skip,
                })
            })
            .collect::<Result<Box<[_]>, WorldGenError>>()?;
        let index_of = |name: &str| {
            settings
                .species
                .iter()
                .position(|s| s.name == name)
                .and_then(|i| u16::try_from(i).ok())
        };
        let placements = settings
            .placements
            .iter()
            .map(|p| {
                let biome = biomes
                    .iter()
                    .position(|b| b.name == p.biome)
                    .and_then(|i| u8::try_from(i).ok())
                    .ok_or_else(|| unknown("biome", &p.biome))?;
                let species = p
                    .species
                    .iter()
                    .map(|w| {
                        index_of(&w.species)
                            .map(|i| (i, w.weight))
                            .ok_or_else(|| unknown("species", &w.species))
                    })
                    .collect::<Result<Box<[_]>, _>>()?;
                Ok(Placement {
                    biome: Biome(biome),
                    salt: hash::salt(&p.salt),
                    cell: p.cell,
                    spread: p.spread,
                    chance: p.chance,
                    groves: p.groves.as_ref().map(|g| Groves {
                        noise: Noise2d::new(seed, &g.noise),
                        low: g.low,
                        high: g.high,
                    }),
                    max_slope: p.max_slope,
                    soil: p
                        .soil
                        .iter()
                        .map(|name| block_id(registry, name))
                        .collect::<Result<_, _>>()?,
                    total: species.iter().map(|&(_, w)| w).sum::<u32>().max(1),
                    species,
                })
            })
            .collect::<Result<Box<[_]>, WorldGenError>>()?;
        let up = settings
            .species
            .iter()
            .map(|s| s.top_offset())
            .max()
            .unwrap_or(0);
        Ok(Some(Self {
            species,
            placements,
            up,
        }))
    }

    /// The trees anchored in chunk column `(cx, cz)` (level one): every candidate tested on
    /// its own column alone, read through `surface`.
    pub(crate) fn anchors(
        &self,
        seed: u64,
        cx: i32,
        cz: i32,
        surface: &impl Surface,
    ) -> Box<[Tree]> {
        let mut trees = Vec::new();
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
                if let Some(tree) = self.candidate(placement, cell, ox, oz, x0, z0, surface) {
                    trees.push(tree);
                }
            }
        }
        trees.into_boxed_slice()
    }

    /// The tree of one grid cell (origin `(ox, oz)`, hash `cell`), if the cell grows one.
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
    ) -> Option<Tree> {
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
        if surface.biome(x, z) != placement.biome {
            return None;
        }
        let roll = splitmix(jitter);
        let mut chance = placement.chance;
        if let Some(groves) = &placement.groves {
            let n = groves.noise.sample(x, z);
            chance *= ((n - groves.low) / (groves.high - groves.low)).clamp(0.0, 1.0);
        }
        // Written so a chance that is not a number keeps nothing.
        let kept = unit(roll) < chance;
        if !kept {
            return None;
        }
        let column = surface.column(x, z);
        if !placement
            .soil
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
        let mut left = (choice % u64::from(placement.total)) as u32;
        let &(species_index, _) = placement.species.iter().find(|&&(_, weight)| {
            if left < weight {
                true
            } else {
                left -= weight;
                false
            }
        })?;
        let species = self.species.get(usize::from(species_index))?;
        let sizes = splitmix(choice ^ species.salt);
        Some(Tree {
            x,
            y: column.height + 1,
            z,
            species: species_index,
            trunk: pick(species.trunk, sizes),
            radius: pick(species.radius, sizes >> 16),
            layers: pick(species.layers, sizes >> 32),
            hash: cell,
        })
    }

    /// Calls `f(x, y, z, key, block)` for every cell of `tree`: its trunk, then its crown.
    /// The one definition of a tree's shape: the chunk fill and the tops both read it.
    fn cells(&self, tree: &Tree, mut f: impl FnMut(i32, i32, i32, u64, bool, BlockId)) {
        let Some(species) = self.species.get(usize::from(tree.species)) else {
            return;
        };
        let log = species.log;
        for k in 0..tree.trunk {
            f(
                tree.x,
                tree.y + k,
                tree.z,
                key(log, tree.hash),
                log.blocks_sky,
                log.block,
            );
        }
        let leaves = species.leaves;
        let leaf_key = key(leaves, tree.hash);
        let crown_top = tree.y + tree.trunk - 1 + species.top;
        for layer in 0..tree.layers {
            // Round: the top layer, and the bottom one of a crown of three or more, are one
            // narrower.
            let narrow =
                (layer == 0 && tree.layers >= 2) || (layer == tree.layers - 1 && tree.layers >= 3);
            let rho = if narrow { tree.radius - 1 } else { tree.radius };
            let inner = (rho - 1) * rho;
            let y = crown_top - layer;
            for dz in -rho..=rho {
                for dx in -rho..=rho {
                    // A disk: `dx² + dz² <= ρ² + ρ` (ρ = 1 a 3×3 square, 2 without its corners).
                    let d = dx * dx + dz * dz;
                    if d > rho * rho + rho {
                        continue;
                    }
                    if d > inner && species.skip > 0.0 {
                        let at =
                            (dx & 0xFF) as u64 | ((dz & 0xFF) as u64) << 8 | (layer as u64) << 16;
                        if unit(splitmix(tree.hash ^ species.salt ^ at)) < species.skip {
                            continue;
                        }
                    }
                    f(
                        tree.x + dx,
                        y,
                        tree.z + dz,
                        leaf_key,
                        leaves.blocks_sky,
                        leaves.block,
                    );
                }
            }
        }
    }

    /// The trees reaching chunk column `(cx, cz)`, from the anchors of the 3×3 chunk columns
    /// around it (`anchors_of(cx, cz)`), and the tops of its block columns over `columns`
    /// (level two).
    pub(crate) fn view(
        &self,
        cx: i32,
        cz: i32,
        columns: &ColumnData,
        anchors_of: impl Fn(i32, i32) -> std::sync::Arc<Box<[Tree]>>,
    ) -> FeatureView {
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        let mut trees: Vec<Tree> = (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)))
            .flat_map(|(dx, dz)| {
                anchors_of(cx + dx, cz + dz)
                    .iter()
                    .filter(|tree| tree.meets(x0, z0))
                    .copied()
                    .collect::<Vec<_>>()
            })
            .collect();
        trees.sort_unstable_by_key(|tree| (tree.hash, tree.x, tree.z, tree.species));
        // Every cell above its column's terrain top: there the terrain is air, so the cell's
        // winner (largest key) is what the chunk holds.
        let mut above = Vec::new();
        for tree in &trees {
            self.cells(tree, |x, y, z, key, blocks_sky, _| {
                let (lx, lz) = (x - x0, z - z0);
                if !(0..CHUNK_SIZE).contains(&lx) || !(0..CHUNK_SIZE).contains(&lz) {
                    return;
                }
                let i = (lx + CHUNK_SIZE * lz) as usize;
                if columns.columns.get(i).is_some_and(|c| y > c.height) {
                    above.push((i, y, key, blocks_sky));
                }
            });
        }
        // Per cell, the winner first.
        above.sort_unstable_by(|a, b| (a.0, a.1, b.2).cmp(&(b.0, b.1, a.2)));
        above.dedup_by_key(|&mut (i, y, ..)| (i, y));
        let mut tops: Box<[i32]> = columns.columns.iter().map(|c| c.height).collect();
        let mut sky_tops = tops.clone();
        for &(i, y, _, blocks_sky) in &above {
            if let Some(top) = tops.get_mut(i) {
                *top = (*top).max(y);
            }
            if blocks_sky && let Some(top) = sky_tops.get_mut(i) {
                *top = (*top).max(y);
            }
        }
        let highest = tops.iter().copied().max().unwrap_or(i32::MIN);
        let lowest = trees.iter().map(|tree| tree.y).min().unwrap_or(i32::MAX);
        FeatureView {
            trees: trees.into_boxed_slice(),
            tops,
            sky_tops,
            lowest,
            highest,
        }
    }

    /// Writes the trees of `view` into one chunk's terrain, `blocks` (indexed like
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
        // 0: terrain (or nothing yet); a feature's key otherwise.
        let mut keys = vec![0_u64; blocks.len()];
        for tree in view.trees.iter() {
            let Some(species) = self.species.get(usize::from(tree.species)) else {
                continue;
            };
            if tree.y > y_max || tree.y + tree.trunk - 1 + species.top < y_min {
                continue;
            }
            self.cells(tree, |x, y, z, key, _, block| {
                let (lx, ly, lz) = (x - x0, y - y_min, z - z0);
                let inside = |v: i32| (0..CHUNK_SIZE).contains(&v);
                if !(inside(lx) && inside(ly) && inside(lz)) {
                    return;
                }
                let i = (lx + CHUNK_SIZE * lz + CHUNK_SIZE * CHUNK_SIZE * ly) as usize;
                let (Some(cell), Some(owner)) = (blocks.get_mut(i), keys.get_mut(i)) else {
                    return;
                };
                if (*owner != 0 || *cell == BlockId::AIR) && key > *owner {
                    *owner = key;
                    *cell = block;
                }
            });
        }
    }
}

/// The trees reaching one chunk column and its block columns' tops (level two).
pub(crate) struct FeatureView {
    /// Sorted by hash: the order never changes a chunk (the merge is a maximum), but a fixed
    /// one keeps every walk reproducible.
    pub(crate) trees: Box<[Tree]>,
    /// Per block column (`x + 32 z`): the highest generated block, terrain or feature.
    pub(crate) tops: Box<[i32]>,
    /// Per block column: the highest generated sky blocker (the terrain top or a log).
    pub(crate) sky_tops: Box<[i32]>,
    /// The lowest anchor of its trees (`i32::MAX` for none).
    pub(crate) lowest: i32,
    /// The highest of `tops`.
    pub(crate) highest: i32,
}

const _: () = assert!(COLUMNS == (CHUNK_SIZE * CHUNK_SIZE) as usize);

fn splitmix(x: u64) -> u64 {
    hash::splitmix64(x)
}

#[cfg(test)]
mod tests;
