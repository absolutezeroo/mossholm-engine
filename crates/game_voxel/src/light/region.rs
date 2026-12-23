//! The light of a box of cells (ADR 0042, step L3): pure, integer, the same on every machine.
//! [`flood_light`] is the computation; [`reference_light`] is a slow fixpoint kept as the oracle every
//! faster path is compared with (`mesh_naive`'s role for the greedy mesher).
//!
//! The rule, per channel (red, green, blue block light, then sky light), each a level 0 to
//! [`MAX_LIGHT_LEVEL`]: a cell's light is the largest of what it emits and of what each
//! neighbour sends it, one level less, and for block light less what the cell takes from it
//! ([`LightCell::dampens`], never from its own emission). Light crosses the face two cells
//! share unless either occludes it (each cell's `occludes` bits, `1 << face as u8`, the
//! meshers' own); a cell
//! sends its own emission out of every face whatever it occludes (an opaque emitter lights its
//! neighbours), and light it received only through faces it does not occlude. Sky light
//! enters the top of each column open to the sky ([`LightRegion::new`]'s `sky_above`) at 15,
//! or at the cell's `sky_cap` (a block capping the sky, ADR 0042 amendment of 2026-12-20),
//! and falls without loss at 15 or from one capped cell into another, never above a cell's
//! cap; anywhere else it spreads like block light. A
//! cell the caller does not know (an unloaded chunk, below the world) is
//! [`LightCell::BLOCKING`]: nothing crosses it and it emits nothing, never air.

use crate::light::{Dampening, Emission, MAX_LIGHT_LEVEL};
use crate::shape::ALL_FACES;
use crate::spatial::raycast::Face;

/// What light needs of a cell: the faces it occludes, the light it emits, the most sky light
/// it lets in and what it takes from block light.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LightCell {
    /// One bit per face it hides whole (`1 << face as u8`): light does not cross them.
    pub occludes: u8,
    pub emission: Emission,
    /// The most sky light entering it (ADR 0042 amendment of 2026-12-20: a block capping the
    /// sky);
    /// [`MAX_LIGHT_LEVEL`]: no cap.
    pub sky_cap: u8,
    /// What it takes from the block light entering it.
    pub dampens: Dampening,
}

impl LightCell {
    /// A cell light never crosses, emitting nothing: unknown, below the world.
    pub const BLOCKING: Self = Self {
        occludes: ALL_FACES,
        emission: Emission::NONE,
        sky_cap: MAX_LIGHT_LEVEL,
        dampens: Dampening::NONE,
    };
    /// A cell light crosses freely, emitting nothing: air.
    pub const CLEAR: Self = Self {
        occludes: 0,
        emission: Emission::NONE,
        sky_cap: MAX_LIGHT_LEVEL,
        dampens: Dampening::NONE,
    };

    /// Whether it caps the sky light entering it.
    #[must_use]
    pub const fn caps_sky(self) -> bool {
        self.sky_cap < MAX_LIGHT_LEVEL
    }
}

impl Default for LightCell {
    /// Air.
    fn default() -> Self {
        Self::CLEAR
    }
}

/// A cell's light: red, green and blue block light, then sky light ([`SKY`]), each a level 0
/// to [`MAX_LIGHT_LEVEL`].
pub type Light = [u8; 4];

/// The index of the sky channel in a [`Light`].
pub const SKY: usize = 3;

/// The most cells a region may hold (indexes are `u32`): far above the 64³ a mesh job needs.
pub const MAX_REGION_CELLS: usize = 1 << 24;

/// A box of cells for [`flood_light`] and [`reference_light`]: `size` is (x, y, z), cells in the chunks'
/// order (x fastest, then z, then y), and per column (x fastest, then z) whether the sky is
/// open above its top cell.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LightRegion {
    size: [usize; 3],
    cells: Vec<LightCell>,
    sky_above: Vec<bool>,
    /// Cells the sky enters (at 15, or their cap) through their top face besides the region's
    /// open top (the top of a held stack of chunks, step L5); empty: none.
    sky_sources: Vec<bool>,
}

impl LightRegion {
    /// A region of `size` (x, y, z); `None` when a side is 0, the cells are more than
    /// [`MAX_REGION_CELLS`], or a list's length is not the size's.
    #[must_use]
    pub fn new(size: [usize; 3], cells: Vec<LightCell>, sky_above: Vec<bool>) -> Option<Self> {
        let [x, y, z] = size;
        let count = x.checked_mul(y)?.checked_mul(z)?;
        (x > 0
            && y > 0
            && z > 0
            && count <= MAX_REGION_CELLS
            && cells.len() == count
            && sky_above.len() == x * z)
            .then_some(Self {
                size,
                cells,
                sky_above,
                sky_sources: Vec::new(),
            })
    }

    /// The region with `sources`, one flag per cell in its order: cells the sky enters (at 15,
    /// or their cap) through their top face (unless they hide it); `None` when the length is
    /// not the cells'.
    #[must_use]
    pub fn with_sky_sources(mut self, sources: Vec<bool>) -> Option<Self> {
        (sources.len() == self.cells.len()).then(|| {
            self.sky_sources = sources;
            self
        })
    }

    /// Its size, (x, y, z).
    #[must_use]
    pub const fn size(&self) -> [usize; 3] {
        self.size
    }

    /// The index of cell (x, y, z) in the region's order.
    #[must_use]
    pub const fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + z * self.size[0] + y * self.size[0] * self.size[2]
    }

    /// The cell across `face` from cell `index`, `None` past the region.
    fn neighbour(&self, index: usize, face: Face) -> Option<usize> {
        let [sx, sy, sz] = self.size;
        let layer = sx * sz;
        let (x, z, y) = (index % sx, index / sx % sz, index / layer);
        match face {
            Face::NegX => (x > 0).then(|| index - 1),
            Face::PosX => (x + 1 < sx).then(|| index + 1),
            Face::NegY => (y > 0).then(|| index - layer),
            Face::PosY => (y + 1 < sy).then(|| index + layer),
            Face::NegZ => (z > 0).then(|| index - sx),
            Face::PosZ => (z + 1 < sz).then(|| index + sx),
        }
    }

    /// The light cell `from`, at `level` in `channel`, sends across its face `face` into the
    /// cell beyond (`to`).
    fn sent(&self, from: usize, to: usize, face: Face, channel: usize, level: u8) -> u8 {
        match (self.cells.get(from), self.cells.get(to)) {
            (Some(source), Some(target)) => sent(*source, *target, face, channel, level),
            _ => 0,
        }
    }

    /// What cell `index` holds in `channel` before anything spreads: its emission, or the sky
    /// entering an open column's top cell.
    fn seed(&self, index: usize, channel: usize) -> u8 {
        let Some(cell) = self.cells.get(index) else {
            return 0;
        };
        if channel != SKY {
            return emission_channel(cell.emission, channel);
        }
        let [sx, sy, sz] = self.size;
        let layer = sx * sz;
        let top = index / layer + 1 == sy;
        let open = top && self.sky_above.get(index % layer).copied().unwrap_or(false);
        let source = self.sky_sources.get(index).copied().unwrap_or(false);
        if (open || source) && cell.occludes & (1 << Face::PosY as u8) == 0 {
            cell.sky_cap
        } else {
            0
        }
    }
}

/// The light `source`, at `level` in `channel`, sends across its face `face` into `target`,
/// the cell beyond: 0 when either occludes that face; its own emission out of every face,
/// received light only out of faces it does not occlude, less what `target` takes; sky light
/// falls without loss at 15 or from a capped cell into a capped one, and never enters a cell
/// above its `sky_cap`.
/// The one rule of the region's flood, its oracle and the per-chunk engine.
pub(super) fn sent(
    source: LightCell,
    target: LightCell,
    face: Face,
    channel: usize,
    level: u8,
) -> u8 {
    if target.occludes & (1 << face.opposite() as u8) != 0 {
        return 0;
    }
    let leaves = source.occludes & (1 << face as u8) == 0;
    if channel == SKY {
        if !leaves {
            return 0;
        }
        // Sky light falls without loss at 15, and from one capped cell into another (an even
        // shade inside a layer of capped cells); it enters a capped cell at its cap at most.
        let falls = face == Face::NegY
            && (level == MAX_LIGHT_LEVEL || (source.caps_sky() && target.caps_sky()));
        let out = if falls {
            level
        } else {
            level.saturating_sub(1)
        };
        return out.min(target.sky_cap);
    }
    let out = if leaves {
        level
    } else {
        emission_channel(source.emission, channel).min(level)
    };
    out.saturating_sub(1)
        .saturating_sub(emission_channel(target.dampens.levels(), channel))
}

/// Channel `channel` (0 red, 1 green, 2 blue) of `emission`.
pub(super) const fn emission_channel(emission: Emission, channel: usize) -> u8 {
    match channel {
        0 => emission.red(),
        1 => emission.green(),
        2 => emission.blue(),
        _ => 0,
    }
}

/// The light of every cell of `region`, in its order: a flood from the brightest cells down,
/// one bucket per level, each channel on its own.
#[must_use]
pub fn flood_light(region: &LightRegion) -> Vec<Light> {
    let count = region.cells.len();
    let mut light = vec![[0_u8; 4]; count];
    let mut buckets: [Vec<u32>; 16] = Default::default();
    for channel in 0..4 {
        for index in 0..count {
            let seed = region.seed(index, channel);
            if seed > 0
                && let (Some(cell), Some(bucket)) =
                    (light.get_mut(index), buckets.get_mut(usize::from(seed)))
                && let Ok(index) = u32::try_from(index)
            {
                cell[channel] = seed;
                bucket.push(index);
            }
        }
        for level in (1..=MAX_LIGHT_LEVEL).rev() {
            // Sky light falling at 15 is pushed back into the bucket being drained.
            while let Some(index) = buckets.get_mut(usize::from(level)).and_then(Vec::pop) {
                let index = index as usize;
                if light.get(index).map(|cell| cell[channel]) != Some(level) {
                    continue; // Raised since it was queued: handled at its higher level.
                }
                for face in Face::ALL {
                    let Some(next) = region.neighbour(index, face) else {
                        continue;
                    };
                    let sent = region.sent(index, next, face, channel, level);
                    if let Some(cell) = light.get_mut(next)
                        && sent > cell[channel]
                        && let Some(bucket) = buckets.get_mut(usize::from(sent))
                        && let Ok(next) = u32::try_from(next)
                    {
                        cell[channel] = sent;
                        bucket.push(next);
                    }
                }
            }
        }
    }
    light
}

/// The light of every cell of `region`, in its order, by the definition: every cell raised
/// to the largest of its seed and what its neighbours send it, again and again until nothing
/// changes. Slow; the oracle of [`flood_light`].
#[must_use]
pub fn reference_light(region: &LightRegion) -> Vec<Light> {
    let count = region.cells.len();
    let mut light = vec![[0_u8; 4]; count];
    for channel in 0..4 {
        let mut changed = true;
        while changed {
            changed = false;
            for index in 0..count {
                let mut best = region.seed(index, channel);
                for face in Face::ALL {
                    if let Some(from) = region.neighbour(index, face)
                        && let Some(level) = light.get(from).map(|cell| cell[channel])
                    {
                        best = best.max(region.sent(from, index, face.opposite(), channel, level));
                    }
                }
                if let Some(cell) = light.get_mut(index)
                    && best > cell[channel]
                {
                    cell[channel] = best;
                    changed = true;
                }
            }
        }
    }
    light
}

#[cfg(test)]
mod tests;
