//! 3D density in a band around the surface (Minecraft 1.18 reduced): overhangs and small
//! cliffs on top of the W2 heightmap. A block is solid where
//!
//! ```text
//! density(x, y, z) = (surface - y + 0.5) + amplitude * noise(x, y, z),   noise in [-1, 1]
//! ```
//!
//! `surface` is the W2 height of the column (its top solid block when the noise is 0) and
//! `amplitude` is the pack's `shape.amplitude` field. In the shipped packs, `roughness² × 0.005`
//! grows with the W2 roughness (the relief height), quadratic so mountains get overhangs while
//! flat ground and biome borders stay gentle: 26 blocks for the steepest mountains (roughness 72), 11.5 at 48, 1.3 at 16, and
//! below 0.5 on flat ground (roughness 3 to 6), where `|amplitude × noise| < 0.5` cannot
//! change the sign of the density: flat ground keeps its W2 surface exactly. Dividing by
//! `amplitude` gives the usual form `(surface - y) * factor + noise`, with the squash factor
//! `1 / amplitude`.
//!
//! **Band.** With `reach = ceil(amplitude)` (an integer, `reach >= amplitude`):
//! - `y > surface + reach`: `surface - y <= -reach - 1`, so
//!   `density <= -reach - 0.5 + amplitude <= -0.5`: air;
//! - `y <= surface - reach`: `surface - y >= reach`, so
//!   `density >= reach + 0.5 - amplitude >= 0.5`: solid.
//!
//! Only `surface - reach < y <= surface + reach` needs the noise. The 0.5 margin covers float
//! rounding: `surface - y + 0.5` is exact (small integers), `amplitude * noise` is off by far
//! less than 0.5 even if an interpolated noise leaves `[-1, 1]` by a few ulps. The early
//! exits rely on this band; a test checks it against the formula.
//!
//! **Lattice.** The noise is sampled every 4 blocks in x and z and every 8 in y
//! (Minecraft's `interpolated`), then interpolated trilinearly: 9 × 9 node columns per chunk
//! column instead of one sample per voxel. Nodes sit at world multiples of the cell size, so
//! two chunk columns share their border nodes and no seam can appear. The interpolated noise
//! differs from the per-voxel noise by at most about 0.07 (measured, see the tests), so the
//! density by at most `amplitude × 0.07` (under 2 blocks); about 0.5% of the band's voxels
//! flip between solid and air.

use game_content::worldgen::NoiseSettings;
use game_voxel::CHUNK_SIZE;

use crate::noise::Noise3d;

/// Lattice cell, in blocks.
pub(crate) const CELL_XZ: i32 = 4;
pub(crate) const CELL_Y: i32 = 8;
/// Nodes along x or z for one chunk column, both borders included.
const NODES_XZ: usize = (CHUNK_SIZE / CELL_XZ + 1) as usize;

/// Density shape of one block column: its W2 surface and the noise amplitude.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Shape {
    /// W2 height: the top solid block where the noise is 0.
    pub(crate) surface: i32,
    /// In blocks: the noise moves the surface by at most this much.
    pub(crate) amplitude: f32,
    /// `ceil(amplitude)`: the band is `surface - reach < y <= surface + reach`.
    pub(crate) reach: i32,
}

impl Shape {
    /// `amplitude` is non-negative (the slot's range) and bounded.
    pub(crate) fn new(surface: i32, amplitude: f32) -> Self {
        Self {
            surface,
            amplitude,
            // Small and non-negative, so the cast is lossless. `ceil` is exact.
            reach: amplitude.ceil() as i32,
        }
    }

    /// Lowest y that may be air: every block below is solid.
    pub(crate) fn band_bottom(&self) -> i32 {
        self.surface - self.reach + 1
    }

    /// Highest y that may be solid: every block above is air.
    pub(crate) fn band_top(&self) -> i32 {
        self.surface + self.reach
    }

    /// See the module doc: positive is solid.
    pub(crate) fn density(&self, y: i32, noise: f32) -> f32 {
        (self.surface - y) as f32 + 0.5 + self.amplitude * noise
    }

    /// Solid or air at height `y`; `noise` is only called inside the band.
    pub(crate) fn is_solid(&self, y: i32, noise: impl FnOnce() -> f32) -> bool {
        if y > self.band_top() {
            false
        } else if y < self.band_bottom() {
            true
        } else {
            self.density(y, noise()) > 0.0
        }
    }
}

/// The salted 3D noise, evaluated at any block (the reference the lattice approximates).
/// In the shipped packs: features about 48 blocks wide, one octave (a second one, at twice the
/// frequency, adds detail the lattice cannot follow), stretched vertically by 2 (`y_scale`
/// 0.5): cliffs rather than blobs, and smoother along y, where the lattice is coarsest
/// (unstretched, the interpolation error was 2.5 times larger).
pub(crate) struct DensityNoise {
    noise: Noise3d,
    y_scale: f32,
}

impl DensityNoise {
    pub(crate) fn new(seed: u64, settings: &NoiseSettings, y_scale: f32) -> Self {
        Self {
            noise: Noise3d::new(seed, settings),
            y_scale,
        }
    }

    /// Block coordinates are exact in `f32` (|x| < 2^24), and so is `y * 0.5` (a power of
    /// two keeps `y * y_scale` exact; a cave term's other scales round, the same everywhere).
    pub(crate) fn sample(&self, x: i32, y: i32, z: i32) -> f32 {
        self.noise
            .sample(x as f32, y as f32 * self.y_scale, z as f32)
    }
}

/// Noise at the lattice nodes of one chunk column, over a range of heights.
pub(crate) struct Lattice {
    /// World x and z of node (0, 0): the chunk column's corner.
    x0: i32,
    z0: i32,
    /// World y of the lowest node layer, a multiple of `CELL_Y`.
    y0: i32,
    /// Node layers; the highest is at `y0 + (layers - 1) * CELL_Y`.
    layers: i32,
    /// `NODES_XZ² × layers` values, x fastest, then z, then y.
    values: Box<[f32]>,
}

impl Lattice {
    /// Nodes of chunk column `(cx, cz)` whose cells cover every y in `lo..=hi`.
    pub(crate) fn new(noise: &DensityNoise, cx: i32, cz: i32, lo: i32, hi: i32) -> Self {
        let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
        let y0 = lo.div_euclid(CELL_Y) * CELL_Y;
        // The cell holding `hi` needs the layer above it; at least one cell when lo > hi.
        let layers = (hi.div_euclid(CELL_Y) - lo.div_euclid(CELL_Y)).max(0) + 2;
        let mut values = Vec::with_capacity(NODES_XZ * NODES_XZ * layers as usize);
        for ly in 0..layers {
            for iz in 0..NODES_XZ as i32 {
                for ix in 0..NODES_XZ as i32 {
                    values.push(noise.sample(
                        x0 + ix * CELL_XZ,
                        y0 + ly * CELL_Y,
                        z0 + iz * CELL_XZ,
                    ));
                }
            }
        }
        Self {
            x0,
            z0,
            y0,
            layers,
            values: values.into_boxed_slice(),
        }
    }

    /// Interpolates the node layers covering heights `lo..=hi` (within the range given to
    /// `new`) at block column `(x, z)` of this chunk column, along x then z, into `out`.
    /// Each block then costs one lerp along y (`LatticeColumn::sample`): trilinear
    /// interpolation, split so the x/z work is done once per layer instead of once per block.
    pub(crate) fn column(&self, x: i32, z: i32, lo: i32, hi: i32, out: &mut LatticeColumn) {
        let (dx, dz) = (x - self.x0, z - self.z0);
        debug_assert!((0..CHUNK_SIZE).contains(&dx) && (0..CHUNK_SIZE).contains(&dz));
        let (ix, iz) = ((dx / CELL_XZ) as usize, (dz / CELL_XZ) as usize);
        // Multiples of 1/4: exact.
        let fx = (dx % CELL_XZ) as f32 / CELL_XZ as f32;
        let fz = (dz % CELL_XZ) as f32 / CELL_XZ as f32;
        let at =
            |ix: usize, iy: usize, iz: usize| self.values[ix + NODES_XZ * (iz + NODES_XZ * iy)];
        let along_x = |iy, iz| lerp(at(ix, iy, iz), at(ix + 1, iy, iz), fx);
        // The layer at or below `lo`, up to the layer above `hi`.
        let first = (lo - self.y0).div_euclid(CELL_Y).max(0);
        let last = ((hi - self.y0).div_euclid(CELL_Y) + 1).min(self.layers - 1);
        out.y0 = self.y0 + first * CELL_Y;
        out.values.clear();
        out.values.extend(
            (first..=last)
                .map(|iy| lerp(along_x(iy as usize, iz), along_x(iy as usize, iz + 1), fz)),
        );
    }

    /// [`Self::column`] for one block column without a chunk column's lattice (the features'
    /// anchors in neighbouring chunk columns): the same node values, each a
    /// pure function of its world position (x and z multiples of `CELL_XZ` from the chunk
    /// column's corner, itself a multiple of 32; y multiples of `CELL_Y`), combined in the same
    /// order (along x, then z), over the same layers (the one at or below `lo` up to the one
    /// above `hi`): bit-identical to what a chunk column's lattice gives (test
    /// `a_column_alone_is_the_lattices_column`).
    pub(crate) fn column_alone(
        noise: &DensityNoise,
        x: i32,
        z: i32,
        lo: i32,
        hi: i32,
        out: &mut LatticeColumn,
    ) {
        let (nx, nz) = (
            x.div_euclid(CELL_XZ) * CELL_XZ,
            z.div_euclid(CELL_XZ) * CELL_XZ,
        );
        // Multiples of 1/4, as `column`'s `dx % CELL_XZ` from a corner that is a multiple of 4.
        let fx = x.rem_euclid(CELL_XZ) as f32 / CELL_XZ as f32;
        let fz = z.rem_euclid(CELL_XZ) as f32 / CELL_XZ as f32;
        let first = lo.div_euclid(CELL_Y);
        let last = (hi.div_euclid(CELL_Y) + 1).max(first);
        let along_x =
            |y: i32, z: i32| lerp(noise.sample(nx, y, z), noise.sample(nx + CELL_XZ, y, z), fx);
        out.y0 = first * CELL_Y;
        out.values.clear();
        out.values.extend((first..=last).map(|layer| {
            let y = layer * CELL_Y;
            lerp(along_x(y, nz), along_x(y, nz + CELL_XZ), fz)
        }));
    }

    /// The lowest and highest of the 8 nodes around lattice cell `(ix, iy, iz)` (x and z cells
    /// 0 to 7, `iy` from the lowest layer): every interpolated value of the cell lies between
    /// them up to rounding, trilinear interpolation being a convex combination of its corners
    /// (the caves' proofs). `None` past the lattice.
    pub(crate) fn cell_range(&self, ix: usize, iy: usize, iz: usize) -> Option<(f32, f32)> {
        let at = |x: usize, y: usize, z: usize| {
            self.values.get(x + NODES_XZ * (z + NODES_XZ * y)).copied()
        };
        let mut range = (f32::INFINITY, f32::NEG_INFINITY);
        for (dx, dy, dz) in [
            (0, 0, 0),
            (1, 0, 0),
            (0, 1, 0),
            (1, 1, 0),
            (0, 0, 1),
            (1, 0, 1),
            (0, 1, 1),
            (1, 1, 1),
        ] {
            let value = at(ix + dx, iy + dy, iz + dz)?;
            range = (range.0.min(value), range.1.max(value));
        }
        Some(range)
    }

    /// The world y of the lowest node layer and the number of cells along y.
    pub(crate) fn cells_y(&self) -> (i32, usize) {
        (self.y0, (self.layers - 1).max(0) as usize)
    }

    /// Trilinear interpolation at one block (through `column`, so bit-identical to it).
    #[cfg(test)]
    pub(crate) fn sample(&self, x: i32, y: i32, z: i32) -> f32 {
        let mut column = LatticeColumn::default();
        self.column(x, z, y, y, &mut column);
        column.sample(y)
    }
}

/// From `a` to `b` as `t` goes from 0 to 1.
pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Side of the squares whose corners are asked for what lies under the ground (the rocks, where a part of the caves
/// is), in blocks: a chunk's is a multiple of it.
pub(crate) const SQUARE: i32 = 16;

/// What the corners `[north-west, north-east, south-west, south-east]` of a square are worth `across` of it, from 0 to 1
/// along x and z.
pub(crate) fn between([a, b, c, d]: [f32; 4], across: (f32, f32)) -> f32 {
    lerp(lerp(a, b, across.0), lerp(c, d, across.0), across.1)
}

/// The lattice interpolated in x and z at one block column, one value per node layer.
/// Reused between columns to avoid allocating.
#[derive(Default)]
pub(crate) struct LatticeColumn {
    /// World y of `values[0]`'s layer.
    y0: i32,
    values: Vec<f32>,
}

impl LatticeColumn {
    /// The noise at height `y`, within the `lo..=hi` given to `Lattice::column`. Exact at
    /// the nodes (`a + (b - a) * 0 == a`). A convex combination of node values, so in
    /// `[-1, 1]` up to rounding.
    pub(crate) fn sample(&self, y: i32) -> f32 {
        let dy = y - self.y0;
        debug_assert!(dy >= 0);
        let iy = (dy / CELL_Y) as usize;
        // A multiple of 1/8: exact.
        let fy = (dy % CELL_Y) as f32 / CELL_Y as f32;
        lerp(self.values[iy], self.values[iy + 1], fy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bound on |lattice - per-voxel noise|. Trilinear error grows with the noise's second
    /// derivatives times the cell size squared; fastnoise-lite documents no bound on those,
    /// so this one is measured: 0.0676 at most over every band voxel of 1600 chunk columns
    /// (seed 42), plus headroom. In blocks, the density moves by at most
    /// `amplitude × TOLERANCE`: 2.1 for the steepest mountains.
    pub(crate) const TOLERANCE: f32 = 0.08;
    /// The shape the frozen test settings give this roughness.
    fn shape_of(surface: i32, roughness: f32) -> Shape {
        Shape::new(surface, roughness * roughness * 0.005)
    }

    fn density_noise(seed: u64) -> DensityNoise {
        let settings = crate::tests::settings();
        let overhang = &settings.shape.overhang;
        DensityNoise::new(seed, &overhang.noise, overhang.y_scale)
    }

    fn lattice(noise: &DensityNoise, cx: i32, cz: i32) -> Lattice {
        Lattice::new(noise, cx, cz, -40, 40)
    }

    #[test]
    fn lattice_is_exact_at_the_nodes() {
        let noise = density_noise(7);
        for (cx, cz) in [(0, 0), (-1, 3), (5, -8)] {
            let lattice = lattice(&noise, cx, cz);
            for y in (-40..=40).filter(|y| y % CELL_Y == 0) {
                for lz in (0..CHUNK_SIZE).step_by(CELL_XZ as usize) {
                    for lx in (0..CHUNK_SIZE).step_by(CELL_XZ as usize) {
                        let (x, z) = (cx * CHUNK_SIZE + lx, cz * CHUNK_SIZE + lz);
                        assert_eq!(lattice.sample(x, y, z), noise.sample(x, y, z));
                    }
                }
            }
        }
    }

    #[test]
    fn interpolation_error_is_bounded() {
        let noise = density_noise(7);
        let mut worst = 0.0f32;
        for (cx, cz) in [(0, 0), (-1, 3), (5, -8), (40, 17), (-300, -2)] {
            let lattice = lattice(&noise, cx, cz);
            for y in -40..=40 {
                for lz in 0..CHUNK_SIZE {
                    for lx in 0..CHUNK_SIZE {
                        let (x, z) = (cx * CHUNK_SIZE + lx, cz * CHUNK_SIZE + lz);
                        let error = (lattice.sample(x, y, z) - noise.sample(x, y, z)).abs();
                        worst = worst.max(error);
                    }
                }
            }
        }
        assert!(worst <= TOLERANCE, "worst error {worst}");
    }

    #[test]
    fn lattice_covers_its_range_including_cell_borders() {
        let noise = density_noise(1);
        // `hi` on a layer, and a single block range.
        for (lo, hi) in [(-16, 16), (3, 3), (-9, -8), (5, 4)] {
            let lattice = Lattice::new(&noise, 2, -3, lo, hi);
            for y in lo..=hi {
                let v = lattice.sample(64 + 31, y, -96 + 31);
                assert!(v.abs() <= 1.0 + 1e-6, "{v}");
            }
        }
    }

    /// The band derivation: outside it the density's sign does not depend on the noise, even
    /// at the extremes and slightly beyond (rounding of an interpolated value).
    #[test]
    fn density_sign_is_fixed_outside_the_band() {
        let noises = [-1.000_001, -1.0, -0.5, 0.0, 0.5, 1.0, 1.000_001];
        for surface in [-146, -7, 0, 1, 64, 146] {
            for roughness in [0.0, 3.0, 4.0, 5.7, 10.0, 16.0, 47.9, 60.0, 72.0] {
                let shape = shape_of(surface, roughness);
                assert!(shape.amplitude <= shape.reach as f32);
                for y in surface - 40..=surface + 40 {
                    let inside = (shape.band_bottom()..=shape.band_top()).contains(&y);
                    for n in noises {
                        let solid = shape.density(y, n) > 0.0;
                        if !inside {
                            assert_eq!(solid, y < shape.band_bottom(), "{shape:?} y {y}");
                            assert_eq!(shape.is_solid(y, || n), solid);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn zero_noise_and_plains_give_the_w2_surface() {
        let shape = shape_of(10, 48.0);
        let top = (-100..100).rev().find(|&y| shape.is_solid(y, || 0.0));
        assert_eq!(top, Some(10));
        // Plains roughness (at most 6): any noise keeps the W2 surface.
        let plains = shape_of(10, 6.0);
        assert!(plains.amplitude < 0.5);
        for n in [-1.0, -0.3, 0.7, 1.0] {
            let top = (-100..100).rev().find(|&y| plains.is_solid(y, || n));
            assert_eq!(top, Some(10));
        }
    }
}
