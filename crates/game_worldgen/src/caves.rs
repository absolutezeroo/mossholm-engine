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

mod biomes;
mod entrances;
mod field;
mod pools;

use std::sync::Arc;

use game_content::{CaveSettings, CaveSurface, CaveTerm, MAX_FORMATION_SINK};
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE};

use crate::column::{COLUMNS, ColumnData};
use crate::density::{DensityNoise, Lattice};
use crate::noise::Noise2d;
use crate::sea::Beside;
use crate::{WorldGenError, block_id, hash};

use entrances::Entrances;
pub(crate) use entrances::Tube;
pub(crate) use pools::Pooled;
use pools::Pools;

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
    /// Up to which share of its height it is how many blocks narrower; one column past the last.
    tiers: Box<[(f32, i32)]>,
    /// How many cells its foundation goes into the rock.
    sunk: i32,
    chance: f32,
    salt: u64,
}

impl Formation {
    /// How far from its middle it goes, `level` cells from its anchor, when it is `radius` wide
    /// and `height` high.
    fn width(&self, level: i32, radius: i32, height: i32) -> i32 {
        self.tiers
            .iter()
            .find(|(share, _)| level <= (share * height as f32) as i32)
            .map_or(0, |(_, less)| (radius - less).max(0))
    }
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
                                tiers: formation.tiers.clone().into(),
                                sunk: formation.sunk,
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
                let formations = biome
                    .formations
                    .iter()
                    .map(|f| f.height.1 + MAX_FORMATION_SINK);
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
}

#[cfg(test)]
pub(crate) mod tests;
