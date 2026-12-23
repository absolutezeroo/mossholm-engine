//! Caves (ADR 0015 caves amendment, plan `docs/specs/caves.md`, steps C2 to C4): carved after
//! stratification, from `worldgen.ron`'s `caves` (`game_content::CaveSettings`).
//!
//! **Sealed from above.** Each block column's caves stay from the band's `bottom` up to its
//! **limit**, `clearance` blocks below the bottom of its own terrain band: below a column's band
//! every block is solid, so no cave ever reaches a column's top. `Column::height`, the tops the
//! server's sky reads, the features' anchors (and every feature cell, written only into
//! terrain air, above the band) and the spawn are untouched; a lower neighbour's cliff may
//! open into a cave.
//!
//! **Dry.** In a world with fluid on its land (`crate::sea`), a column's caves also stop at its
//! **seal**, below any terrain air of its own or of the columns beside it that fluid may fill: no
//! cave cell ever touches it, and an entrance that would is not sited.
//!
//! **Pools.** Fluid lies in some of them (`pools`), held by rock they keep: still too.
//!
//! **The field.** A cell is cave air when it is in its column's band, the region mask lets
//! caves there (a 2D noise sampled at the lattice's 9 × 9 node columns, interpolated), a carving
//! term opens it and no `pillars` term keeps it. Each term's noises are sampled on the terrain's
//! 4×8×4 lattice over the chunk's band and interpolated per voxel (`density::Lattice`); tunnels
//! and noodles combine their interpolated noises per voxel (`max(|a|, |b|) < width`), which keeps
//! tubes a few blocks wide alive on a coarse lattice.
//!
//! **Proofs.** A chunk without cave air must stay `Uniform` when the rest of it is (the early
//! exits): it is proved cave-free when no column of it is in the band, none passes the region
//! mask, or no lattice cell can open (every interpolated value lies between its cell's 8 corner
//! values, from the same stored nodes the fill reads, with a margin). Pillars only keep rock and
//! a chamber's threshold only rises toward the band's top, so ignoring both keeps a proof sound.
//!
//! Only `+ − × ÷`, `abs`, `min`/`max` and comparisons.

use std::sync::Arc;

use game_content::{CaveSettings, CaveSurface, CaveTerm};
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, LocalPos};

use crate::climate::Climate;
use crate::column::{COLUMNS, Column, ColumnData};
use crate::density::{CELL_XZ, CELL_Y, DensityNoise, Lattice, LatticeColumn};
use crate::noise::Noise2d;
use crate::sea::{Beside, Seal};
use crate::{WorldGenError, block_id, hash};

mod entrances;
mod pools;

use entrances::Entrances;
pub(crate) use entrances::Tube;
pub(crate) use pools::Pooled;
use pools::Pools;

/// Rounding margin of the proofs: an interpolated value may leave its corners' range by a few
/// ulps, far less than this.
const MARGIN: f32 = 1e-3;

/// Node columns of the lattice along x or z in a chunk.
const NODES: usize = (CHUNK_SIZE / CELL_XZ + 1) as usize;

/// The caves of a generator, resolved.
pub(crate) struct Caves {
    seed: u64,
    /// Cave biomes (step C6); none: bare rock, and no cell outside a chunk matters.
    biomes: Box<[Biome]>,
    bottom: i32,
    clearance: i32,
    region: Option<(Noise2d, f32)>,
    terms: Box<[Term]>,
    /// Sited descents from the surface (step C10); `None`: caves stay sealed.
    entrances: Option<Entrances>,
    /// Still fluid in the caves (step W10a); `None`: they are dry.
    pools: Option<Pools>,
}

/// A cave biome, resolved.
struct Biome {
    climate: (f32, f32),
    depth: (i32, i32),
    floor: Option<Cover>,
    ceiling: Option<Cover>,
    scatter: Box<[Scatter]>,
    columns: Box<[ColumnDeco]>,
    formations: Box<[Formation]>,
}

/// A large formation, resolved (step C8).
struct Formation {
    block: BlockId,
    from: CaveSurface,
    radius: (i32, i32),
    height: (i32, i32),
    chance: f32,
    salt: u64,
}

/// A tapered stack decoration, resolved: its rising (`bottom`) and hanging (`top`) states.
struct ColumnDeco {
    bottom: BlockId,
    top: BlockId,
    from: CaveSurface,
    length: (i32, i32),
    chance: f32,
    salt: u64,
}

struct Cover {
    block: BlockId,
    patches: Option<(Noise2d, f32)>,
}

struct Scatter {
    block: BlockId,
    on: CaveSurface,
    chance: f32,
    salt: u64,
}

enum Term {
    /// Tunnels, and noodles with their gate.
    Tunnels {
        a: DensityNoise,
        b: DensityNoise,
        width: f32,
        gate: Option<(DensityNoise, f32)>,
    },
    Chambers {
        noise: DensityNoise,
        threshold: f32,
        taper: i32,
    },
    Pillars {
        noise: DensityNoise,
        threshold: f32,
    },
}

/// A term's lattices over one chunk's band.
enum TermLattices {
    Tunnels {
        a: Lattice,
        b: Lattice,
        width: f32,
        gate: Option<(Lattice, f32)>,
    },
    Chambers {
        noise: Lattice,
        threshold: f32,
        taper: i32,
    },
    Pillars {
        noise: Lattice,
        threshold: f32,
    },
}

/// The cave field of one chunk that may hold caves.
pub(crate) struct CaveChunk {
    /// Per block column (`x + 32 z`): the heights of this chunk where caves may be (empty when
    /// `lo > hi`) and the column's limit (the band's top).
    columns: Box<[(i32, i32, i32)]>,
    terms: Box<[TermLattices]>,
    /// How far the field reaches past the chunk up and down: bit `y - origin.y + reach`.
    reach: i32,
    /// Its chunk column's entrance when it may carve a cell of the field (step C10).
    tube: Option<Arc<Tube>>,
}

impl Caves {
    /// `registry` resolves the biomes' blocks (validated by `game_content`: a name it lacks is
    /// `WorldGenError::MissingBlock`).
    pub(crate) fn new(
        seed: u64,
        settings: &CaveSettings,
        registry: &BlockRegistry,
    ) -> Result<Self, WorldGenError> {
        let cover =
            |cover: &Option<game_content::CaveCover>| -> Result<Option<Cover>, WorldGenError> {
                cover
                    .as_ref()
                    .map(|cover| {
                        Ok(Cover {
                            block: block_id(registry, &cover.block)?,
                            patches: cover
                                .patches
                                .as_ref()
                                .map(|p| (Noise2d::new(seed, &p.noise), p.threshold)),
                        })
                    })
                    .transpose()
            };
        let biomes = settings
            .biomes
            .iter()
            .map(|biome| {
                Ok(Biome {
                    climate: (biome.climate.temperature, biome.climate.humidity),
                    depth: (biome.depth.min, biome.depth.max),
                    floor: cover(&biome.floor)?,
                    ceiling: cover(&biome.ceiling)?,
                    scatter: biome
                        .scatter
                        .iter()
                        .map(|scatter| {
                            Ok(Scatter {
                                block: block_id(registry, &scatter.block)?,
                                on: scatter.on,
                                chance: scatter.chance,
                                salt: hash::salt(&scatter.salt),
                            })
                        })
                        .collect::<Result<_, WorldGenError>>()?,
                    columns: biome
                        .columns
                        .iter()
                        .map(|column| {
                            let state = |half: &str| {
                                block_id(registry, &format!("{}[half={half}]", column.block))
                            };
                            Ok(ColumnDeco {
                                bottom: state("bottom")?,
                                top: state("top")?,
                                from: column.from,
                                length: (column.length.min, column.length.max),
                                chance: column.chance,
                                salt: hash::salt(&column.salt),
                            })
                        })
                        .collect::<Result<_, WorldGenError>>()?,
                    formations: biome
                        .formations
                        .iter()
                        .map(|formation| {
                            Ok(Formation {
                                block: block_id(registry, &formation.block)?,
                                from: formation.from,
                                radius: (formation.radius.min, formation.radius.max),
                                height: (formation.height.min, formation.height.max),
                                chance: formation.chance,
                                salt: hash::salt(&formation.salt),
                            })
                        })
                        .collect::<Result<_, WorldGenError>>()?,
                })
            })
            .collect::<Result<_, WorldGenError>>()?;
        let pools = Pools::new(seed, &settings.pools, registry)?;
        Ok(Self {
            pools,
            ..Self::shapes(seed, settings, biomes)
        })
    }

    fn shapes(seed: u64, settings: &CaveSettings, biomes: Box<[Biome]>) -> Self {
        let terms = settings
            .terms
            .iter()
            .map(|term| match term {
                CaveTerm::Tunnels {
                    a,
                    b,
                    y_scale,
                    width,
                } => Term::Tunnels {
                    a: DensityNoise::new(seed, a, *y_scale),
                    b: DensityNoise::new(seed, b, *y_scale),
                    width: *width,
                    gate: None,
                },
                CaveTerm::Noodles {
                    a,
                    b,
                    gate,
                    gate_threshold,
                    y_scale,
                    width,
                } => Term::Tunnels {
                    a: DensityNoise::new(seed, a, *y_scale),
                    b: DensityNoise::new(seed, b, *y_scale),
                    width: *width,
                    gate: Some((DensityNoise::new(seed, gate, *y_scale), *gate_threshold)),
                },
                CaveTerm::Chambers {
                    noise,
                    y_scale,
                    threshold,
                    taper,
                } => Term::Chambers {
                    noise: DensityNoise::new(seed, noise, *y_scale),
                    threshold: *threshold,
                    taper: *taper,
                },
                CaveTerm::Pillars {
                    noise,
                    y_scale,
                    threshold,
                } => Term::Pillars {
                    noise: DensityNoise::new(seed, noise, *y_scale),
                    threshold: *threshold,
                },
            })
            .collect();
        Self {
            seed,
            biomes,
            bottom: settings.band.bottom,
            clearance: settings.band.clearance,
            region: settings
                .region
                .as_ref()
                .map(|region| (Noise2d::new(seed, &region.noise), region.threshold)),
            terms,
            entrances: settings.entrances.as_ref().map(Entrances::new),
            pools: None,
        }
    }

    /// How far a chunk reads its caves above and below itself: none without cave biomes, one
    /// cell for floors and ceilings, the longest stack for columns, and the tallest formation
    /// plus two for formations (at most 10 and 8: within the field's 64 bits).
    ///
    /// Why that is enough (review of C6 to C8, checked by the windowless oracle
    /// `decorations_across_chunk_borders_match_the_windowless_oracle`): a chunk holding a
    /// cell `k` cells from a stack's anchor sees the anchor when the reach is at least the
    /// stack's length. If it cannot see the gap's other end, that end lies more than the reach
    /// past the cell. The gap is then at least `k` plus the reach, so the cut the far end
    /// would make (the longest stack across it for a rising stack, nothing for a hanging one)
    /// leaves cell `k` standing. A formation's cells run from two below its anchor (its
    /// foundation) to its height above it. With a reach of its height plus two, a gap whose far
    /// end is out of sight is at least its height, so the cone is never cut there.
    fn reach(&self) -> i32 {
        if self.biomes.is_empty() {
            return 0;
        }
        let reach = self
            .biomes
            .iter()
            .flat_map(|biome| {
                let columns = biome.columns.iter().map(|column| column.length.1);
                let formations = biome.formations.iter().map(|f| f.height.1 + 2);
                columns.chain(formations)
            })
            .max()
            .unwrap_or(0);
        reach.clamp(1, 16)
    }

    /// Whether fluid lies in some of them.
    pub(crate) fn have_pools(&self) -> bool {
        self.pools.is_some()
    }

    /// The lowest height a cave may reach.
    pub(crate) fn bottom(&self) -> i32 {
        self.bottom
    }

    /// The cave field of chunk `pos` over its chunk column's `columns`, `tube` (its entrance)
    /// and `seals` (the highest cave cell fluid allows each column, `crate::sea`), `None` when it
    /// holds no cave air. With `prove` false, `None` only when no column of it is in the band or
    /// passes the region mask and the tube misses it (the reference the proofs are tested
    /// against).
    pub(crate) fn chunk(
        &self,
        pos: ChunkPos,
        columns: &ColumnData,
        prove: bool,
        tube: Option<&Arc<Tube>>,
        seals: Option<&[Seal]>,
    ) -> Option<CaveChunk> {
        let origin = pos.block(LocalPos::default());
        // With cave biomes, the cells one above and below the chunk matter too: a floor or a
        // ceiling in this chunk may face cave air in the next.
        let reach = self.reach();
        let (y_min, y_max) = (origin.y - reach, origin.y + CHUNK_SIZE - 1 + reach);
        // The band first: a chunk no column of which reaches it costs no noise at all.
        let in_band = columns.shapes.iter().any(|shape| {
            y_min.max(self.bottom) <= y_max.min(shape.band_bottom() - 1 - self.clearance)
        });
        let tube = tube.filter(|tube| tube.meets(y_min, y_max)).cloned();
        if !in_band && tube.is_none() {
            return None;
        }
        let region = self.region_values(origin.x, origin.z);
        let mut ranges = Vec::with_capacity(COLUMNS);
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for (i, shape) in columns.shapes.iter().enumerate() {
            let limit = shape.band_bottom() - 1 - self.clearance;
            let seal = seals
                .and_then(|seals| seals.get(i))
                .map_or(i32::MAX, |seal| seal.top);
            let open = region.as_ref().is_none_or(|(values, threshold)| {
                values.get(i).is_some_and(|value| *value > *threshold)
            });
            let range = if open {
                (y_min.max(self.bottom), y_max.min(limit).min(seal))
            } else {
                (1, 0)
            };
            if range.0 <= range.1 {
                lo = lo.min(range.0);
                hi = hi.max(range.1);
            }
            ranges.push((range.0, range.1, limit));
        }
        if lo > hi && tube.is_none() {
            return None;
        }
        let lattice = |noise: &DensityNoise| Lattice::new(noise, pos.x, pos.z, lo, hi);
        // No lattice where no column is in the band (only the tube carves then).
        let terms: Box<[TermLattices]> = self
            .terms
            .iter()
            .filter(|_| lo <= hi)
            .map(|term| match term {
                Term::Tunnels { a, b, width, gate } => TermLattices::Tunnels {
                    a: lattice(a),
                    b: lattice(b),
                    width: *width,
                    gate: gate.as_ref().map(|(g, t)| (lattice(g), *t)),
                },
                Term::Chambers {
                    noise,
                    threshold,
                    taper,
                } => TermLattices::Chambers {
                    noise: lattice(noise),
                    threshold: *threshold,
                    taper: *taper,
                },
                Term::Pillars { noise, threshold } => TermLattices::Pillars {
                    noise: lattice(noise),
                    threshold: *threshold,
                },
            })
            .collect();
        let chunk = CaveChunk {
            columns: ranges.into_boxed_slice(),
            terms,
            reach,
            tube,
        };
        (!prove || chunk.tube.is_some() || chunk.may_open()).then_some(chunk)
    }

    /// Writes a chunk's caves into its terrain `blocks` (the chunk at `origin`, the terrain and
    /// features already there): the air of `chunk`'s field, then each cave biome's covers and
    /// scatters on the floors (a solid cell under cave air) and ceilings (over cave air) it
    /// makes, read from the field `reach` cells beyond the chunk. A cell both floor and ceiling is a
    /// floor. `skip_closed` as [`CaveChunk::field`]. Gives the fluid lying in them, `beside` as
    /// [`Pools::fill`]'s.
    pub(crate) fn apply(
        &self,
        chunk: &CaveChunk,
        origin: BlockPos,
        columns: &ColumnData,
        beside: Option<&[Beside]>,
        blocks: &mut [BlockId],
        skip_closed: bool,
    ) -> Option<Pooled<'_>> {
        let mut field = chunk.field(origin, skip_closed);
        let base = origin.y - chunk.reach;
        let pooled = self
            .pools
            .as_ref()
            .and_then(|p| p.fill(&mut field, (origin.x, origin.z), base, chunk.reach, beside));
        chunk.write_air(&field, blocks);
        if self.biomes.is_empty() {
            return pooled;
        }
        let reach = chunk.reach as usize;
        for (i, &bits) in field.iter().enumerate() {
            let Some(column) = columns.columns.get(i).filter(|_| bits != 0) else {
                continue;
            };
            let (dx, dz) = (
                (i % CHUNK_SIZE as usize) as i32,
                (i / CHUNK_SIZE as usize) as i32,
            );
            let (x, z) = (origin.x + dx, origin.z + dz);
            for dy in 0..CHUNK_SIZE as usize {
                // The cell's bit, and those of the cells above and below it.
                let bit = dy + reach;
                let index = i + dy * COLUMNS;
                if bits >> bit & 1 != 0 || blocks.get(index).is_none_or(|b| *b == BlockId::AIR) {
                    continue;
                }
                let surface = if bits >> (bit + 1) & 1 != 0 {
                    CaveSurface::Floor
                } else if bits >> (bit - 1) & 1 != 0 {
                    CaveSurface::Ceiling
                } else {
                    continue;
                };
                let y = origin.y + dy as i32;
                // Above the column's terrain top: no rock (a feature's block over an entrance's
                // mouth).
                if y > column.height {
                    continue;
                }
                if let Some(block) = self
                    .biome_at(column, y)
                    .and_then(|biome| self.surface_block(biome, surface, x, y, z))
                    && let Some(cell) = blocks.get_mut(index)
                {
                    *cell = block;
                }
            }
        }
        self.place_formations(chunk, &field, origin, columns, blocks);
        self.place_columns(chunk, &field, origin, columns, blocks);
        pooled
    }

    /// The large formations of the chunk at `origin` (step C8): each gap of cave air of each
    /// block column at least a formation's radius from its chunk column's sides gets the
    /// formation its floor's (rising) or ceiling's (hanging) biome grows there, chosen by a hash
    /// of the anchor cell, its height cut to the gap as a tapered stack's; a stepped cone, its
    /// foundation sunk two cells, written only into cave air of this chunk column. Where two
    /// formations meet, each cell takes the larger key (the rule features merge by:
    /// commutative, so the order anchors are visited in never matters).
    fn place_formations(
        &self,
        chunk: &CaveChunk,
        field: &[u64],
        origin: BlockPos,
        columns: &ColumnData,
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
                // A ceiling above the column's terrain top is the open sky over an entrance (step
                // C10): no ceiling, and a gap as long as an unseen one.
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
                        .then(|| self.formation_at(column, anchor, x, z, surface))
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
                    for level in -2..=height {
                        // Its foundation (levels -2 to 0) and its first fifth at full width,
                        // one less to three fifths, then one column.
                        let width = if level <= height / 5 {
                            radius
                        } else if level <= 3 * height / 5 {
                            radius - 1
                        } else {
                            0
                        };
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
                                // Never into an entrance (step C10).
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
    fn formation_at(
        &self,
        column: &Column,
        y: i32,
        x: i32,
        z: i32,
        surface: CaveSurface,
    ) -> Option<(&Formation, i32, i32, u64)> {
        let biome = self.biome_at(column, y)?;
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

    /// The tapered stacks of the chunk at `origin` (step C7): in each block column, every gap
    /// of cave air the field holds whole (a ceiling and a floor of rock inside its reach) gets
    /// the stack its ceiling's biome hangs there, then the stack its floor's biome raises in
    /// what is left; each chosen by a hash of its anchor cell, its length cut to the gap.
    /// Pure: every chunk the gap crosses writes its own cells of the same stacks.
    pub(crate) fn place_columns(
        &self,
        chunk: &CaveChunk,
        field: &[u64],
        origin: BlockPos,
        columns: &ColumnData,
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
                // A ceiling above the column's terrain top is the open sky over an entrance (step
                // C10): no ceiling, and a gap as long as an unseen one.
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
                    .then(|| self.column_at(column, ceiling, x, z, CaveSurface::Ceiling))
                    .flatten()
                    .map(|(deco, length)| (deco.top, length.min(gap)));
                let hung = hang.map_or(0, |(_, length)| length);
                let rise = floor_seen
                    .then(|| self.column_at(column, floor, x, z, CaveSurface::Floor))
                    .flatten()
                    .map(|(deco, length)| (deco.bottom, length.min(gap - hung)));
                // Into the air the formations left (step C8).
                let mut write = |at: i32, block: BlockId| {
                    let dy = at - origin.y;
                    if (0..CHUNK_SIZE).contains(&dy)
                        && let Some(cell) = blocks.get_mut(i + dy as usize * COLUMNS)
                        && *cell == BlockId::AIR
                    {
                        *cell = block;
                    }
                };
                // A stack stops where an entrance passes (step C10): it never plugs one, and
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
    fn column_at(
        &self,
        column: &Column,
        y: i32,
        x: i32,
        z: i32,
        surface: CaveSurface,
    ) -> Option<(&ColumnDeco, i32)> {
        let biome = self.biome_at(column, y)?;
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

    /// The cave biome of cell `y` of `column`: the nearest climate point among the biomes whose
    /// depth window (below the column's top) holds it; on a tie, the first listed.
    fn biome_at(&self, column: &Column, y: i32) -> Option<&Biome> {
        self.biomes
            .get(self.biome_index(&column.climate, column.height, y)?)
    }

    /// [`Self::biome_at`] by its index in the settings' table, for a column of that `climate`
    /// whose top solid block is at `top`.
    pub(crate) fn biome_index(&self, climate: &Climate, top: i32, y: i32) -> Option<usize> {
        let depth = top - y;
        let (t, h) = (climate.temperature, climate.humidity);
        let mut best: Option<(f32, usize)> = None;
        for (i, biome) in self.biomes.iter().enumerate() {
            if !(biome.depth.0..=biome.depth.1).contains(&depth) {
                continue;
            }
            let (dt, dh) = (biome.climate.0 - t, biome.climate.1 - h);
            let distance = dt * dt + dh * dh;
            if best.is_none_or(|(nearest, _)| distance < nearest) {
                best = Some((distance, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// What `biome` puts on cell `(x, y, z)` of a cave `surface`: a scatter's block where its
    /// hash falls under its chance (the first that does), else the surface's cover where its
    /// patches allow, else nothing (the rock stays).
    fn surface_block(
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

    /// The region noise interpolated at each block column of the chunk column whose corner is
    /// `(x0, z0)`, from its 9 × 9 node columns, with the threshold; `None` without a region.
    fn region_values(&self, x0: i32, z0: i32) -> Option<(Vec<f32>, f32)> {
        let (noise, threshold) = self.region.as_ref()?;
        let nodes: Vec<f32> = (0..NODES as i32)
            .flat_map(|iz| (0..NODES as i32).map(move |ix| (ix, iz)))
            .map(|(ix, iz)| noise.sample(x0 + ix * CELL_XZ, z0 + iz * CELL_XZ))
            .collect();
        let at = |ix: usize, iz: usize| nodes.get(ix + NODES * iz).copied().unwrap_or(-1.0);
        let values = (0..COLUMNS)
            .map(|i| {
                let (dx, dz) = (i % CHUNK_SIZE as usize, i / CHUNK_SIZE as usize);
                let (ix, iz) = (dx / CELL_XZ as usize, dz / CELL_XZ as usize);
                // Multiples of 1/4: exact.
                let fx = (dx % CELL_XZ as usize) as f32 / CELL_XZ as f32;
                let fz = (dz % CELL_XZ as usize) as f32 / CELL_XZ as f32;
                let near = lerp(at(ix, iz), at(ix + 1, iz), fx);
                let far = lerp(at(ix, iz + 1), at(ix + 1, iz + 1), fx);
                lerp(near, far, fz)
            })
            .collect();
        Some((values, *threshold))
    }
}

impl CaveChunk {
    /// Whether any lattice cell of a column in the band may hold cave air: a carving term's
    /// corners leave room for it (module doc).
    fn may_open(&self) -> bool {
        let cells = (CHUNK_SIZE / CELL_XZ) as usize;
        (0..cells).any(|cz| (0..cells).any(|cx| self.cell_column_may_open(cx, cz)))
    }

    /// Whether any lattice cell of x/z cell `(cx, cz)` (its 16 block columns) may hold cave air.
    fn cell_column_may_open(&self, cx: usize, cz: usize) -> bool {
        // The heights of the cell's 16 block columns in the band.
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for dz in 0..CELL_XZ as usize {
            for dx in 0..CELL_XZ as usize {
                let i =
                    cx * CELL_XZ as usize + dx + CHUNK_SIZE as usize * (cz * CELL_XZ as usize + dz);
                if let Some(&(a, b, _)) = self.columns.get(i)
                    && a <= b
                {
                    lo = lo.min(a);
                    hi = hi.max(b);
                }
            }
        }
        lo <= hi && self.terms.iter().any(|term| term.may_open(cx, cz, lo, hi))
    }

    /// The cave air of every block column over the chunk at `origin` and `reach` cells beyond
    /// it up and down (its entrance's cells included): bit `y - origin.y + reach` of entry
    /// `x + 32 z`. Cells their proof closes are
    /// skipped when `skip_closed`: part of the output (sound proofs change nothing, tested
    /// with `skip_closed` false; a proof change once caves ship is a `GENERATOR_VERSION` bump).
    pub(crate) fn field(&self, origin: BlockPos, skip_closed: bool) -> Vec<u64> {
        let mut field = vec![0_u64; COLUMNS];
        self.field_cells(origin, &mut field, skip_closed);
        if let Some(tube) = &self.tube {
            let base = origin.y - self.reach;
            tube.mark(&mut field, base, origin.y + CHUNK_SIZE - 1 + self.reach);
        }
        field
    }

    /// Cave air written into `blocks` (the chunk at `origin`) from `field`.
    pub(crate) fn write_air(&self, field: &[u64], blocks: &mut [BlockId]) {
        let reach = self.reach as usize;
        for (i, &bits) in field.iter().enumerate() {
            // Bits `reach` to `reach + 31`: the chunk's own cells.
            for dy in 0..CHUNK_SIZE as usize {
                if bits >> (dy + reach) & 1 != 0
                    && let Some(cell) = blocks.get_mut(i + dy * COLUMNS)
                {
                    *cell = BlockId::AIR;
                }
            }
        }
    }

    /// The same, evaluating the field in every cell: the reference of the proofs.
    #[cfg(test)]
    pub(crate) fn carve_everywhere(&self, origin: BlockPos, blocks: &mut [BlockId]) {
        self.write_air(&self.field(origin, false), blocks);
    }

    fn field_cells(&self, origin: BlockPos, field: &mut [u64], skip_closed: bool) {
        let noises: usize = self.terms.iter().map(TermLattices::noises).sum();
        let mut buffers: Vec<LatticeColumn> =
            (0..noises).map(|_| LatticeColumn::default()).collect();
        // The x/z cells the proof leaves open: the others hold no cave air. Within them, each
        // lattice cell's own proof (4 × 8 × 4 blocks) skips the heights it closes.
        let cells = (CHUNK_SIZE / CELL_XZ) as usize;
        let open: Vec<bool> = (0..cells * cells)
            .map(|c| !skip_closed || self.cell_column_may_open(c % cells, c / cells))
            .collect();
        let (y0, layers) = self
            .terms
            .first()
            .and_then(|term| term.lattices().next())
            .map_or((0, 0), Lattice::cells_y);
        let cell_open: Vec<bool> = (0..cells * cells * layers)
            .map(|c| {
                let (cx, cz, cy) = (c % cells, c / cells % cells, c / (cells * cells));
                let y = y0 + cy as i32 * CELL_Y;
                !skip_closed || self.terms.iter().any(|term| term.may_open(cx, cz, y, y))
            })
            .collect();
        for (i, &(lo, hi, limit)) in self.columns.iter().enumerate() {
            if lo > hi {
                continue;
            }
            let (dx, dz) = (
                (i % CHUNK_SIZE as usize) as i32,
                (i / CHUNK_SIZE as usize) as i32,
            );
            let cell = (dx / CELL_XZ) as usize + cells * (dz / CELL_XZ) as usize;
            if !open.get(cell).copied().unwrap_or(true) {
                continue;
            }
            let (x, z) = (origin.x + dx, origin.z + dz);
            let mut next = 0;
            for term in self.terms.iter() {
                for lattice in term.lattices() {
                    if let Some(buffer) = buffers.get_mut(next) {
                        lattice.column(x, z, lo, hi, buffer);
                    }
                    next += 1;
                }
            }
            for y in lo..=hi {
                let cy = (y - y0).div_euclid(CELL_Y) as usize;
                if !cell_open
                    .get(cell + cells * cells * cy)
                    .copied()
                    .unwrap_or(true)
                {
                    continue;
                }
                let mut values = buffers.iter().map(|buffer| buffer.sample(y));
                let (mut open, mut keep) = (false, false);
                for term in self.terms.iter() {
                    match term.at(&mut values, y, limit) {
                        Some(true) => open = true,
                        Some(false) => {}
                        None => keep = true,
                    }
                }
                if open && !keep {
                    // `y` is within `reach` (at most 16) of the chunk: bit 0 to 63.
                    if let Some(bits) = field.get_mut(i) {
                        *bits |= 1 << (y - origin.y + self.reach);
                    }
                }
            }
        }
    }
}

impl TermLattices {
    /// Its lattices, in the order `at` reads their values (no allocation: called per column).
    fn lattices(&self) -> impl Iterator<Item = &Lattice> {
        let (first, second, third) = match self {
            Self::Tunnels { a, b, gate, .. } => (Some(a), Some(b), gate.as_ref().map(|(g, _)| g)),
            Self::Chambers { noise, .. } | Self::Pillars { noise, .. } => (Some(noise), None, None),
        };
        [first, second, third].into_iter().flatten()
    }

    fn noises(&self) -> usize {
        self.lattices().count()
    }

    /// The term at height `y` of a column whose band's top is `limit`, its interpolated noises
    /// taken in order from `values`: `Some(true)` opens, `Some(false)` does nothing, `None`
    /// keeps rock (a pillar).
    fn at(&self, values: &mut impl Iterator<Item = f32>, y: i32, limit: i32) -> Option<bool> {
        let mut next = || values.next().unwrap_or(0.0);
        match self {
            Self::Tunnels { width, gate, .. } => {
                let (a, b) = (next(), next());
                let gated = gate
                    .as_ref()
                    .is_none_or(|(_, threshold)| next() > *threshold);
                // Both near zero; a noise that is not a number opens nothing.
                Some(gated && a.abs() < *width && b.abs() < *width)
            }
            Self::Chambers {
                threshold, taper, ..
            } => {
                let n = next();
                // The threshold rises to 1 over the `taper` blocks below the band's top.
                let threshold = if *taper > 0 {
                    let rise = (1.0 - (limit - y) as f32 / *taper as f32).max(0.0);
                    threshold + (1.0 - threshold) * rise
                } else {
                    *threshold
                };
                Some(n > threshold)
            }
            Self::Pillars { threshold, .. } => {
                if next() > *threshold {
                    None
                } else {
                    Some(false)
                }
            }
        }
    }

    /// Whether this term may open a cell of x/z cell `(cx, cz)` between heights `lo` and `hi`.
    fn may_open(&self, cx: usize, cz: usize, lo: i32, hi: i32) -> bool {
        let Some(any) = self.lattices().next() else {
            return false;
        };
        let (y0, cells) = any.cells_y();
        let from = ((lo - y0).div_euclid(CELL_Y)).max(0) as usize;
        let to = (((hi - y0).div_euclid(CELL_Y)) as usize).min(cells.saturating_sub(1));
        // Below zero: `0`; else the smallest absolute value the range holds.
        let least = |(low, high): (f32, f32)| {
            if low <= 0.0 && high >= 0.0 {
                0.0
            } else {
                low.abs().min(high.abs())
            }
        };
        (from..=to).any(|cy| match self {
            Self::Tunnels { a, b, width, gate } => {
                let (Some(ra), Some(rb)) = (a.cell_range(cx, cy, cz), b.cell_range(cx, cy, cz))
                else {
                    return true;
                };
                let gated = gate.as_ref().is_none_or(|(g, threshold)| {
                    g.cell_range(cx, cy, cz)
                        .is_none_or(|(_, high)| high > threshold - MARGIN)
                });
                gated && least(ra).max(least(rb)) < width + MARGIN
            }
            Self::Chambers {
                noise, threshold, ..
            } => noise
                .cell_range(cx, cy, cz)
                .is_none_or(|(_, high)| high > threshold - MARGIN),
            Self::Pillars { .. } => false,
        })
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
pub(crate) mod tests;
