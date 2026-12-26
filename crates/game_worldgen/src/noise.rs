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

/// 2D fractal noise in `[-1, 1]`: fBm OpenSimplex2 unless a field asks for another.
pub(crate) struct Noise2d(FastNoiseLite);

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
        Self(noise)
    }

    /// Clamped so callers can rely on the bound for early exits. Block coordinates are
    /// exact in `f32` (|x| < 2^24).
    pub(crate) fn sample(&self, x: i32, z: i32) -> f32 {
        self.sample_at(x as f32, z as f32)
    }

    /// [`Self::sample`] anywhere: a field's columns, and what a warp moves them to.
    pub(crate) fn sample_at(&self, x: f32, z: f32) -> f32 {
        self.0.get_noise_2d(x, z).clamp(-1.0, 1.0)
    }
}

/// 3D fractal (fBm) OpenSimplex2 noise, in `[-1, 1]`. fastnoise-lite's default 3D
/// transform for OpenSimplex2 is a rotation by `+ - *` only (`transform_noise_coordinate_3d`).
pub(crate) struct Noise3d(FastNoiseLite);

impl Noise3d {
    pub(crate) fn new(world_seed: u64, settings: &NoiseSettings) -> Self {
        Self(Noise2d::new(world_seed, settings).0)
    }

    /// Clamped like [`Noise2d::sample`]. Callers pass block coordinates, possibly scaled by
    /// an exact factor (a power of two).
    pub(crate) fn sample(&self, x: f32, y: f32, z: f32) -> f32 {
        self.0.get_noise_3d(x, y, z).clamp(-1.0, 1.0)
    }
}
