//! Caves (ADR 0015 caves amendment, plan `docs/specs/caves.md`, steps C2 to C4): carved after
//! stratification, from `worldgen.ron`'s `caves` (`game_content::CaveSettings`).
//!
//! **Sealed from above.** Each block column's caves stay from the band's `bottom` up to its
//! **limit**, `clearance` blocks below the bottom of its own terrain band: below a column's band
//! every block is solid, so no cave ever reaches a column's top. `Column::height`, the tops the
//! server's sky reads, the trees' anchors (and every tree cell, written only into terrain air,
//! above the band) and the spawn are untouched; a lower neighbour's cliff may open into a cave.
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

use game_content::{CaveSettings, CaveTerm};
use game_voxel::{BlockId, CHUNK_SIZE, ChunkPos, LocalPos};

use crate::column::{COLUMNS, ColumnData};
use crate::density::{CELL_XZ, CELL_Y, DensityNoise, Lattice, LatticeColumn};
use crate::noise::Noise2d;

/// Rounding margin of the proofs: an interpolated value may leave its corners' range by a few
/// ulps, far less than this.
const MARGIN: f32 = 1e-3;

/// Node columns of the lattice along x or z in a chunk.
const NODES: usize = (CHUNK_SIZE / CELL_XZ + 1) as usize;

/// The caves of a generator, resolved.
pub(crate) struct Caves {
    bottom: i32,
    clearance: i32,
    region: Option<(Noise2d, f32)>,
    terms: Box<[Term]>,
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
}

impl Caves {
    pub(crate) fn new(seed: u64, settings: &CaveSettings) -> Self {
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
            bottom: settings.band.bottom,
            clearance: settings.band.clearance,
            region: settings
                .region
                .as_ref()
                .map(|region| (Noise2d::new(seed, &region.noise), region.threshold)),
            terms,
        }
    }

    /// The lowest height a cave may reach.
    pub(crate) fn bottom(&self) -> i32 {
        self.bottom
    }

    /// The cave field of chunk `pos` over its chunk column's `columns`, `None` when it holds
    /// no cave air. With `prove` false, `None` only when no column of it is in the band or
    /// passes the region mask (the reference the proofs are tested against).
    pub(crate) fn chunk(
        &self,
        pos: ChunkPos,
        columns: &ColumnData,
        prove: bool,
    ) -> Option<CaveChunk> {
        let origin = pos.block(LocalPos::default());
        let (y_min, y_max) = (origin.y, origin.y + CHUNK_SIZE - 1);
        // The band first: a chunk no column of which reaches it costs no noise at all.
        let in_band = columns.shapes.iter().any(|shape| {
            y_min.max(self.bottom) <= y_max.min(shape.band_bottom() - 1 - self.clearance)
        });
        if !in_band {
            return None;
        }
        let region = self.region_values(origin.x, origin.z);
        let mut ranges = Vec::with_capacity(COLUMNS);
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for (i, shape) in columns.shapes.iter().enumerate() {
            let limit = shape.band_bottom() - 1 - self.clearance;
            let open = region.as_ref().is_none_or(|(values, threshold)| {
                values.get(i).is_some_and(|value| *value > *threshold)
            });
            let range = if open {
                (y_min.max(self.bottom), y_max.min(limit))
            } else {
                (1, 0)
            };
            if range.0 <= range.1 {
                lo = lo.min(range.0);
                hi = hi.max(range.1);
            }
            ranges.push((range.0, range.1, limit));
        }
        if lo > hi {
            return None;
        }
        let lattice = |noise: &DensityNoise| Lattice::new(noise, pos.x, pos.z, lo, hi);
        let terms: Box<[TermLattices]> = self
            .terms
            .iter()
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
        };
        (!prove || chunk.may_open()).then_some(chunk)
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

    /// Writes cave air into `blocks` (the chunk at `origin`, indexed like `LocalPos::index`),
    /// skipping the lattice cells their proof closes: part of the output (sound proofs change
    /// nothing, tested against [`Self::carve_everywhere`]; a proof change once caves ship is a
    /// `GENERATOR_VERSION` bump).
    pub(crate) fn carve(&self, origin: game_voxel::BlockPos, blocks: &mut [BlockId]) {
        self.carve_cells(origin, blocks, true);
    }

    /// The same, evaluating the field in every cell: the reference the proofs are tested
    /// against.
    #[cfg(test)]
    pub(crate) fn carve_everywhere(&self, origin: game_voxel::BlockPos, blocks: &mut [BlockId]) {
        self.carve_cells(origin, blocks, false);
    }

    fn carve_cells(&self, origin: game_voxel::BlockPos, blocks: &mut [BlockId], skip_closed: bool) {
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
                    let index = i + (y - origin.y) as usize * COLUMNS;
                    if let Some(cell) = blocks.get_mut(index) {
                        *cell = BlockId::AIR;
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
mod tests;
