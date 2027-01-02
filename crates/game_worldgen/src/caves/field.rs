//! The cave field of one chunk: the terms' noises sampled over its band, the region mask, the
//! proof that nothing opens, and the cells left open (the "field" and "proofs" of [`super`]).

use std::sync::Arc;

use game_voxel::{BlockId, BlockPos, CHUNK_SIZE, ChunkPos, LocalPos};

use super::places::{held_in_chunk, straight};
use super::{CaveChunk, Caves, Term, TermHere, TermLattices, Tube};
use crate::column::{COLUMNS, ColumnData};
use crate::density::{CELL_XZ, CELL_Y, DensityNoise, Lattice, LatticeColumn};
use crate::sea::Seal;

/// Rounding margin of the proofs: an interpolated value may leave its corners' range by a few
/// ulps, far less than this.
const MARGIN: f32 = 1e-3;

impl Caves {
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
        let region = self.region_lets((origin.x, origin.z));
        let mut ranges = Vec::with_capacity(COLUMNS);
        let (mut lo, mut hi) = (i32::MAX, i32::MIN);
        for (i, shape) in columns.shapes.iter().enumerate() {
            let limit = shape.band_bottom() - 1 - self.clearance;
            let seal = seals
                .and_then(|seals| seals.get(i))
                .map_or(i32::MAX, |seal| seal.top);
            let open = (region.as_ref()).is_none_or(|lets| lets.get(i) == Some(&true));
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
        let terms: Box<[TermHere]> = self
            .terms
            .iter()
            .filter(|_| lo <= hi)
            .filter_map(|(term, mask)| {
                let there = held_in_chunk(mask, (origin.x, origin.z));
                // One that is nowhere in the chunk costs no lattice.
                let is_here = there.as_ref().is_none_or(|there| there.contains(&true));
                is_here.then_some((term, there))
            })
            .map(|(term, there)| (Self::lattices(term, lattice), there))
            .map(|(lattices, there)| TermHere { lattices, there })
            .collect();
        let chunk = CaveChunk {
            columns: ranges.into_boxed_slice(),
            terms,
            reach,
            tube,
        };
        (!prove || chunk.tube.is_some() || chunk.may_open()).then_some(chunk)
    }

    /// The noises of `term`, each sampled by `lattice`.
    fn lattices(term: &Term, lattice: impl Fn(&DensityNoise) -> Lattice) -> TermLattices {
        match term {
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
        }
    }

    /// Which block columns of the chunk column whose corner is `corner` its region lets caves in; `None` without one.
    fn region_lets(&self, corner: (i32, i32)) -> Option<Vec<bool>> {
        let region = self.region.as_ref()?;
        let last = (corner.0 + CHUNK_SIZE - 1, corner.1 + CHUNK_SIZE - 1);
        let noise = |places: &[(i32, i32)]| -> Vec<f32> {
            let places = places.iter();
            places.map(|&(x, z)| region.noise.sample(x, z)).collect()
        };
        let values = straight(corner, last, CELL_XZ, noise).into_iter();
        let mut lets: Vec<bool> = values.map(|value| value > region.threshold).collect();
        // Asked only where the noise leaves something closed.
        let also = region.also.as_ref().filter(|_| lets.contains(&false));
        if let Some(also) = also.and_then(|mask| held_in_chunk(mask, corner)) {
            for (lets, also) in lets.iter_mut().zip(also) {
                *lets |= also;
            }
        }
        Some(lets)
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
    pub(super) fn cell_column_may_open(&self, cx: usize, cz: usize) -> bool {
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
        lo <= hi && (self.terms.iter()).any(|term| term.may_open(cx, cz, lo, hi))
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
        // No term is here: only the tube carves.
        if self.terms.is_empty() {
            return;
        }
        let noises: usize = self.terms.iter().map(|term| term.lattices.noises()).sum();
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
            .and_then(|term| term.lattices.lattices().next())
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
            for term in self.terms.iter().filter(|term| term.is_at(i)) {
                for lattice in term.lattices.lattices() {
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
                for term in self.terms.iter().filter(|term| term.is_at(i)) {
                    match term.lattices.at(&mut values, y, limit) {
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

impl TermHere {
    /// Whether it is in block column `i` (`x + 32 z`).
    fn is_at(&self, i: usize) -> bool {
        (self.there.as_ref()).is_none_or(|there| there.get(i) == Some(&true))
    }

    /// Whether it may open a cell of x/z cell `(cx, cz)` between heights `lo` and `hi`.
    fn may_open(&self, cx: usize, cz: usize, lo: i32, hi: i32) -> bool {
        let side = CELL_XZ as usize;
        let mut columns = (0..side * side).map(|i| {
            let (x, z) = (cx * side + i % side, cz * side + i / side);
            x + CHUNK_SIZE as usize * z
        });
        (self.there.is_none() || columns.any(|i| self.is_at(i)))
            && self.lattices.may_open(cx, cz, lo, hi)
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
