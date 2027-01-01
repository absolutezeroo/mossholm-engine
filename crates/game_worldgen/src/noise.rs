//! Façade over the noise library (`fastnoise-lite` 1.1.1): the only module that names it,
//! so swapping libraries touches this file and the golden hashes, nothing else.
//!
//! Float use: fastnoise-lite 1.1.1 only calls `+ - * /`, `abs`, `sqrt` and `trunc`
//! (checked in its source), all correctly rounded by IEEE 754, and Rust never fuses
//! `a * b + c` into an FMA on its own. Cross-platform equality is still not promised by the
//! library: the golden chunk hashes are the guard.

use fastnoise_lite::{FastNoiseLite, FractalType, NoiseType};
use game_content::worldgen::{Fractal, NoiseBasis, NoiseSettings};

use crate::hash;

/// How fast the slope of one octave of OpenSimplex2 changes, over its period: its second derivative along any
/// direction is never more. The sum of its three corners' `99.84 a⁴ (g·d)`, `a = 0.5 − d²`, each at its steepest
/// whatever its gradient `g`, is 67.4 at most over a whole cell.
const BEND: f32 = 80.0;

/// 2D fractal noise in `[-1, 1]`: fBm OpenSimplex2 unless a field asks for another.
pub(crate) struct Noise2d {
    noise: FastNoiseLite,
    /// Its own [`BEND`], all octaves together, in blocks; `None` for what is not bounded so.
    bend: Option<f32>,
}

impl Noise2d {
    /// The noise `settings` describe, seeded by the world seed and the settings' salt.
    pub(crate) fn new(world_seed: u64, settings: &NoiseSettings) -> Self {
        Self::with(
            world_seed,
            settings,
            Fractal::default(),
            NoiseBasis::default(),
        )
    }

    /// [`Self::new`] with its octaves folded by `fractal`, each a noise of `basis`.
    pub(crate) fn with(
        world_seed: u64,
        settings: &NoiseSettings,
        fractal: Fractal,
        basis: NoiseBasis,
    ) -> Self {
        let seed = hash::splitmix64(world_seed ^ hash::salt(&settings.salt));
        // fastnoise-lite takes an `i32` seed and does `seed += 1` per octave, which panics
        // in debug builds near `i32::MAX`: keep 30 bits so it can never overflow.
        let mut noise = FastNoiseLite::with_seed((seed >> 34) as i32);
        noise.set_noise_type(Some(match basis {
            NoiseBasis::OpenSimplex2 => NoiseType::OpenSimplex2,
            NoiseBasis::OpenSimplex2s => NoiseType::OpenSimplex2S,
            NoiseBasis::Perlin => NoiseType::Perlin,
        }));
        // A correctly rounded f32 division: the same value as the former `1.0 / 1024.0`
        // constants.
        noise.set_frequency(Some(1.0 / settings.period));
        noise.set_fractal_type(Some(match fractal {
            Fractal::Fbm => FractalType::FBm,
            Fractal::Ridged => FractalType::Ridged,
        }));
        // At most 16 (`game_content::worldgen::validate_worldgen`); `min` keeps the cast lossless.
        noise.set_fractal_octaves(Some(settings.octaves.min(64) as i32));
        noise.set_fractal_gain(Some(settings.gain));
        noise.set_fractal_lacunarity(Some(settings.lacunarity));
        let smooth = fractal == Fractal::Fbm && basis == NoiseBasis::OpenSimplex2;
        Self {
            noise,
            bend: smooth.then(|| {
                let (mut bend, mut weights) = (0.0, 0.0);
                let (mut weight, mut frequency) = (1.0_f32, 1.0 / settings.period);
                for _ in 0..settings.octaves {
                    bend += weight * BEND * frequency * frequency;
                    weights += weight;
                    weight *= settings.gain.abs();
                    frequency *= settings.lacunarity;
                }
                bend / weights
            }),
        }
    }

    /// Between what it stays over a rectangle, `x` and `z` its ends. The smaller the rectangle beside the period, the
    /// closer.
    pub(crate) fn between(&self, x: (f32, f32), z: (f32, f32)) -> (f32, f32) {
        let (wide, deep) = (x.1 - x.0, z.1 - z.0);
        // Between two places `s` apart a curve strays from the straight line by an eighth of its bend times s². Along
        // x then along z, from the plane its corners hold. Then the rounding of the coordinates, whole as they are.
        let stray = self.bend.map_or(f32::INFINITY, |bend| {
            0.125 * bend * (wide * wide + deep * deep) + 2e-3
        });
        // Written so that what is not a number is anything.
        let is_close = stray < 1.0;
        if !is_close {
            return (-1.0, 1.0);
        }
        let corners = [(x.0, z.0), (x.1, z.0), (x.0, z.1), (x.1, z.1)];
        let corners = corners.map(|(x, z)| self.sample_at(x, z));
        let low = corners.into_iter().fold(1.0, f32::min);
        let high = corners.into_iter().fold(-1.0, f32::max);
        ((low - stray).max(-1.0), (high + stray).min(1.0))
    }

    /// Clamped so callers can rely on the bound for early exits. Block coordinates are
    /// exact in `f32` (|x| < 2^24).
    pub(crate) fn sample(&self, x: i32, z: i32) -> f32 {
        self.sample_at(x as f32, z as f32)
    }

    /// [`Self::sample`] anywhere: a field's columns, and what a warp moves them to.
    pub(crate) fn sample_at(&self, x: f32, z: f32) -> f32 {
        self.noise.get_noise_2d(x, z).clamp(-1.0, 1.0)
    }
}

/// 3D fractal (fBm) OpenSimplex2 noise, in `[-1, 1]`. fastnoise-lite's default 3D
/// transform for OpenSimplex2 is a rotation by `+ - *` only (`transform_noise_coordinate_3d`).
pub(crate) struct Noise3d(FastNoiseLite);

impl Noise3d {
    pub(crate) fn new(world_seed: u64, settings: &NoiseSettings) -> Self {
        Self(Noise2d::new(world_seed, settings).noise)
    }

    /// Clamped like [`Noise2d::sample`]. Callers pass block coordinates, possibly scaled by
    /// an exact factor (a power of two).
    pub(crate) fn sample(&self, x: f32, y: f32, z: f32) -> f32 {
        self.0.get_noise_3d(x, y, z).clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(period: f32, octaves: u32) -> Noise2d {
        let settings = NoiseSettings {
            salt: "t:noise".into(),
            period,
            octaves,
            gain: 0.5,
            lacunarity: 2.0,
        };
        Noise2d::new(42, &settings)
    }

    /// Three places in a line, along x and along z: what one octave bends by is under [`BEND`], and not so far under
    /// that the bound says nothing.
    #[test]
    fn an_octave_bends_no_more_than_it_says() {
        let (period, step) = (1024.0, 8.0);
        let noise = noise(period, 1);
        let mut most = 0.0_f32;
        for i in 0..200_000 {
            let (x, z) = ((i * 37 % 60_000) as f32, (i * 101 % 60_013) as f32);
            let middle = noise.sample_at(x, z);
            for (dx, dz) in [(step, 0.0), (0.0, step)] {
                let sides = noise.sample_at(x + dx, z + dz) + noise.sample_at(x - dx, z - dz);
                most = most.max((sides - 2.0 * middle).abs());
            }
        }
        let bend = most * (period / step) * (period / step);
        assert!((0.25 * BEND..BEND).contains(&bend), "{bend}");
    }

    #[test]
    fn a_rectangle_holds_its_noise() {
        for (period, octaves) in [(300.0, 1), (900.0, 3), (2048.0, 2), (16_384.0, 5)] {
            let noise = noise(period, octaves);
            for i in 0..300 {
                let (x, z) = ((i * 977 % 50_000) as f32, (i * 1301 % 50_000) as f32);
                let (wide, deep) = ((i % 64) as f32, (i * 7 % 64) as f32);
                let (low, high) = noise.between((x, x + wide), (z, z + deep));
                for j in 0..49 {
                    let part = |j: i32| j as f32 / 6.0;
                    let value = noise.sample_at(x + wide * part(j % 7), z + deep * part(j / 7));
                    assert!(
                        (low..=high).contains(&value),
                        "{value}, not {low} to {high}: {period}, {i}"
                    );
                }
            }
        }
        // A climate is known to a few hundredths over a chunk column.
        let (low, high) = noise(8192.0, 2).between((0.0, 44.0), (0.0, 44.0));
        assert!(high - low < 0.1, "{low} to {high}");
    }
}
