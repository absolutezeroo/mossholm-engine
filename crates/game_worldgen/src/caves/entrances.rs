//! Cave entrances (`docs/specs/caves.md`): winding descents from the surface into
//! the caves, from `caves.entrances` (`game_content::worldgen::CaveEntrances`).
//!
//! A grid of `cell` blocks gives each square one candidate, in one of its chunk columns chosen
//! by a hash: a descent never leaves the chunk column it is anchored in, so a chunk only ever
//! reads its own chunk column's entrance (no draw of neighbours, as the formations). The
//! candidate is kept when its mouth's column is high enough and gentle enough, and when the
//! descent, aimed `depth` below the cave band's top, finds cave air within `search` blocks
//! below its aim: an entrance always leads into a cave. The descent is a chain of legs between points
//! hashed inside the chunk column, each dropping `slope` blocks per block across, its radius
//! going from the mouth's to the throat's with depth; it carves every cell of the legs at or
//! below its column's terrain top (`Column::height`) and not below the caves' bottom. A column
//! whose top cell it carves is **breached**: its top is no longer `Column::height`.
//!
//! Floats: only `+ − × ÷`, `sqrt`, `ceil` and conversions (the crate's rule), on coordinates
//! local to the chunk column (exact in `f32`).

use std::sync::Arc;

use game_content::worldgen::{CaveEntrances, CaveLength};
use game_voxel::{CHUNK_SIZE, ChunkPos, LocalPos};

use super::Caves;
use crate::column::{COLUMNS, ColumnData};
use crate::hash;
use crate::sea::Seal;

/// The most legs a descent takes; a site whose descent needs more is dropped.
const MAX_LEGS: usize = 64;

/// The entrances' settings, resolved.
pub(crate) struct Entrances {
    cell: i32,
    chance: f32,
    mouth: CaveLength,
    throat: CaveLength,
    slope: f32,
    /// Legs shorter than this across are turned to the other side of the chunk column.
    min_run: i32,
    depth: CaveLength,
    search: i32,
    above_sea: i32,
    max_slope: i32,
    salt: u64,
}

impl Entrances {
    pub(crate) fn new(settings: &CaveEntrances) -> Self {
        Self {
            cell: settings.cell,
            chance: settings.chance,
            mouth: settings.mouth,
            throat: settings.throat,
            slope: settings.slope,
            min_run: settings.min_run,
            depth: settings.depth,
            search: settings.search,
            above_sea: settings.above_sea,
            max_slope: settings.max_slope,
            salt: hash::salt(&settings.salt),
        }
    }
}

/// One descent, in its chunk column's local coordinates (x and z 0 to 31, y absolute).
#[derive(Debug)]
pub(crate) struct Tube {
    legs: Box<[Leg]>,
    /// Each block column's highest cell the descent may carve (its terrain top), `x + 32 z`.
    tops: Box<[i32]>,
    /// The lowest cell it may carve (the caves' bottom).
    bottom: i32,
    /// The heights its legs span.
    pub(crate) y_lo: i32,
    pub(crate) y_hi: i32,
}

/// A leg: a cone between two points, its radius going from `ra` to `rb`.
#[derive(Debug)]
struct Leg {
    a: [f32; 3],
    b: [f32; 3],
    ra: f32,
    rb: f32,
    /// Its bounding box, inclusive: `[x_lo, x_hi, y_lo, y_hi, z_lo, z_hi]`.
    bounds: [i32; 6],
}

impl Leg {
    fn new(a: [i32; 3], b: [i32; 3], ra: f32, rb: f32) -> Self {
        let r = ra.max(rb).ceil() as i32;
        let bounds = [
            a[0].min(b[0]) - r,
            a[0].max(b[0]) + r,
            a[1].min(b[1]) - r,
            a[1].max(b[1]) + r,
            a[2].min(b[2]) - r,
            a[2].max(b[2]) + r,
        ];
        Self {
            a: a.map(|v| v as f32),
            b: b.map(|v| v as f32),
            ra,
            rb,
            bounds,
        }
    }

    /// Whether cell `(x, y, z)` lies in the leg: its distance to the segment at most the
    /// radius there.
    fn contains(&self, x: i32, y: i32, z: i32) -> bool {
        let [x0, x1, y0, y1, z0, z1] = self.bounds;
        if x < x0 || x > x1 || y < y0 || y > y1 || z < z0 || z > z1 {
            return false;
        }
        let p = [x as f32, y as f32, z as f32];
        let d = [
            self.b[0] - self.a[0],
            self.b[1] - self.a[1],
            self.b[2] - self.a[2],
        ];
        let ap = [p[0] - self.a[0], p[1] - self.a[1], p[2] - self.a[2]];
        let length2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        let t = if length2 > 0.0 {
            ((ap[0] * d[0] + ap[1] * d[1] + ap[2] * d[2]) / length2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let e = [ap[0] - d[0] * t, ap[1] - d[1] * t, ap[2] - d[2] * t];
        let r = self.ra + (self.rb - self.ra) * t;
        e[0] * e[0] + e[1] * e[1] + e[2] * e[2] <= r * r
    }
}

impl Tube {
    /// Whether the descent carves cell `y` of block column `i` (`x + 32 z`).
    pub(crate) fn contains(&self, i: usize, y: i32) -> bool {
        let Some(&top) = self.tops.get(i) else {
            return false;
        };
        if y > top || y < self.bottom || y < self.y_lo || y > self.y_hi {
            return false;
        }
        let (x, z) = (
            (i % CHUNK_SIZE as usize) as i32,
            (i / CHUNK_SIZE as usize) as i32,
        );
        self.legs.iter().any(|leg| leg.contains(x, y, z))
    }

    /// Whether cell `y` of block column `i` lies in a leg, whatever the terrain there.
    #[cfg(test)]
    pub(crate) fn in_legs(&self, i: usize, y: i32) -> bool {
        let (x, z) = (
            (i % CHUNK_SIZE as usize) as i32,
            (i / CHUNK_SIZE as usize) as i32,
        );
        self.legs.iter().any(|leg| leg.contains(x, y, z))
    }

    /// Whether the descent carves block column `i`'s top cell (`Column::height`).
    pub(crate) fn breaches(&self, i: usize) -> bool {
        self.tops.get(i).is_some_and(|&top| self.contains(i, top))
    }

    /// Whether the descent carves a cell above its column's seal and at or under its level: one
    /// that may touch fluid (`crate::sea`).
    fn meets_fluid(&self, seals: &[Seal]) -> bool {
        seals.iter().enumerate().any(|(i, seal)| {
            let from = seal.top.saturating_add(1).max(self.y_lo);
            (from..=seal.level.min(self.y_hi)).any(|y| self.contains(i, y))
        })
    }

    /// Whether the descent may carve a cell from `lo` to `hi`.
    pub(crate) fn meets(&self, lo: i32, hi: i32) -> bool {
        self.y_lo <= hi && lo <= self.y_hi
    }

    /// Sets bit `y - base` of `field[i]` for every cell from `base` to `base + 63` (and at most
    /// `hi`) the descent carves.
    pub(crate) fn mark(&self, field: &mut [u64], base: i32, hi: i32) {
        let (lo, hi) = (base.max(self.y_lo).max(self.bottom), hi.min(self.y_hi));
        if lo > hi {
            return;
        }
        for (i, bits) in field.iter_mut().enumerate().take(COLUMNS) {
            for y in lo..=hi {
                if (y - base) < 64 && self.contains(i, y) {
                    *bits |= 1 << (y - base);
                }
            }
        }
    }
}

/// A value from `span` (inclusive) chosen by `bits`.
fn pick(span: CaveLength, bits: u64) -> i32 {
    span.min + ((bits & 0xFFFF) % (span.max - span.min + 1).max(1) as u64) as i32
}

/// The value in `[0, 1)` of a hash's 24 high bits (exact in `f32`).
fn unit(hash: u64) -> f32 {
    (hash >> 40) as f32 / 16_777_216.0
}

impl Caves {
    /// The entrance anchored in chunk column `(cx, cz)` (its block columns from `columns`), if
    /// its grid cell sites one there (module doc). Pure: a function of the seed, the settings
    /// and this chunk column's terrain and caves alone. `columns` is called only once the grid
    /// cell's site and chance chose this chunk column: the features ask every
    /// neighbouring chunk column whether an entrance breaches a candidate's top, and nearly
    /// every answer is "no" from the hashes alone.
    pub(crate) fn entrance<C: std::ops::Deref<Target = ColumnData>>(
        &self,
        cx: i32,
        cz: i32,
        columns: impl FnOnce() -> C,
        seals: impl FnOnce() -> Option<Arc<Box<[Seal]>>>,
    ) -> Option<Tube> {
        let e = self.entrances.as_ref()?;
        // The cell's chunk columns, `n` a side; the one the hash picks holds the candidate.
        let n = (e.cell / CHUNK_SIZE).max(1);
        let (gx, gz) = (cx.div_euclid(n), cz.div_euclid(n));
        let site = hash::column(self.seed, e.salt, gx, gz);
        let own = (cx - gx * n) + n * (cz - gz * n);
        if (site % (n * n) as u64) as i32 != own {
            return None;
        }
        let roll = hash::splitmix64(site);
        // Written so a chance that is not a number keeps nothing.
        let kept = unit(roll) < e.chance;
        if !kept {
            return None;
        }
        let columns = columns();
        let columns: &ColumnData = &columns;
        let sizes = hash::splitmix64(roll);
        let (mouth, throat) = (pick(e.mouth, sizes), pick(e.throat, sizes >> 16));
        let r = mouth.max(throat);
        // A point `r` to `31 - r` from the chunk column's sides: every leg stays inside it.
        let place = |bits: u64| r + ((bits & 0xFFFF) % (CHUNK_SIZE - 2 * r).max(1) as u64) as i32;
        let mut point = hash::splitmix64(sizes);
        let (ax, az) = (place(point), place(point >> 32));
        let index = |x: i32, z: i32| (x + CHUNK_SIZE * z) as usize;
        let column = columns.columns.get(index(ax, az))?;
        if column.height < column.level.saturating_add(e.above_sea) {
            return None;
        }
        let steep = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
            columns
                .columns
                .get(index(ax + dx, az + dz))
                .is_none_or(|n| (n.height - column.height).abs() > e.max_slope)
        });
        if steep {
            return None;
        }
        let limit = columns.shapes.get(index(ax, az))?.band_bottom() - 1 - self.clearance;
        let aim = (limit - pick(e.depth, sizes >> 32)).max(self.bottom + throat);
        let mouth_y = column.height + 1;
        if aim >= column.height {
            return None;
        }
        // The legs' points, from the mouth down to the aim.
        let mut points = vec![[ax, mouth_y, az]];
        let (mut x, mut y, mut z) = (ax, mouth_y, az);
        while y > aim {
            if points.len() > MAX_LEGS {
                return None;
            }
            point = hash::splitmix64(point);
            let (mut bx, mut bz) = (place(point), place(point >> 32));
            if (bx - x).pow(2) + (bz - z).pow(2) < e.min_run.pow(2) {
                (bx, bz) = (CHUNK_SIZE - 1 - bx, CHUNK_SIZE - 1 - bz);
            }
            let run = (((bx - x).pow(2) + (bz - z).pow(2)) as f32).sqrt();
            let drop = ((run * e.slope).ceil() as i32).max(2);
            y = (y - drop).max(aim);
            (x, z) = (bx, bz);
            points.push([x, y, z]);
        }
        let seals = seals();
        let seals = seals.as_ref().map(|seals| &***seals);
        // Down to the first cave air of the end's column within `search` blocks.
        let end = self.cave_air_below(cx, cz, columns, index(x, z), aim, e.search, seals)?;
        if let Some(last) = points.last_mut() {
            last[1] = end;
        }
        let depth = (mouth_y - end).max(1) as f32;
        let radius = |y: i32| mouth as f32 + (throat - mouth) as f32 * (mouth_y - y) as f32 / depth;
        let legs: Box<[Leg]> = points
            .windows(2)
            .filter_map(|pair| match pair {
                [a, b] => Some(Leg::new(*a, *b, radius(a[1]), radius(b[1]))),
                _ => None,
            })
            .collect();
        let tube = Tube {
            legs,
            tops: columns.columns.iter().map(|c| c.height).collect(),
            bottom: self.bottom,
            y_lo: end - throat,
            y_hi: mouth_y + mouth,
        };
        let wet = seals.is_some_and(|seals| tube.meets_fluid(seals));
        let corner = ChunkPos::new(cx, 0, cz).block(LocalPos::default());
        let pooled = self
            .pools
            .as_ref()
            .is_some_and(|pools| pools.meet(&tube, corner.x, corner.z));
        (!wet && !pooled).then_some(tube)
    }

    /// The highest cave air of block column `i` from `aim` down `search` blocks, in the caves'
    /// own field (no entrance: the field an entrance joins).
    #[expect(
        clippy::too_many_arguments,
        reason = "one look down a column, called from one place"
    )]
    fn cave_air_below(
        &self,
        cx: i32,
        cz: i32,
        columns: &ColumnData,
        i: usize,
        aim: i32,
        search: i32,
        seals: Option<&[Seal]>,
    ) -> Option<i32> {
        let mut layer = None;
        for y in (aim - search..=aim).rev() {
            let chunk_y = y.div_euclid(CHUNK_SIZE);
            if layer.as_ref().is_none_or(|(at, _, _)| *at != chunk_y) {
                let pos = ChunkPos::new(cx, chunk_y, cz);
                let origin = pos.block(LocalPos::default());
                let bits = self
                    .chunk(pos, columns, true, None, seals)
                    .and_then(|chunk| {
                        let reach = chunk.reach;
                        chunk
                            .field(origin, true)
                            .get(i)
                            .map(|bits| (*bits, origin.y - reach))
                    });
                layer = Some((chunk_y, bits, origin.y));
            }
            if let Some((_, Some((bits, base)), _)) = layer
                && (bits >> (y - base)) & 1 != 0
            {
                return Some(y);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
