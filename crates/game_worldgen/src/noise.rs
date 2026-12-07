//! Façade over the noise library (`fastnoise-lite` 1.1.1): the only module that names it,
//! so swapping libraries touches this file and the golden hashes, nothing else.
//!
//! Float use: fastnoise-lite 1.1.1 only calls `+ - * /`, `abs`, `sqrt` and `trunc`
//! (checked in its source), all correctly rounded by IEEE 754, and Rust never fuses
//! `a * b + c` into an FMA on its own. Cross-platform equality is still not promised by the
//! library: the golden chunk hashes are the guard.

use fastnoise_lite::{FastNoiseLite, FractalType, NoiseType};

/// 2D fractal (fBm) OpenSimplex2 noise, sampled at integer block columns, in `[-1, 1]`.
pub(crate) struct Noise2d(FastNoiseLite);

impl Noise2d {
    pub(crate) fn fbm(seed: u64, frequency: f32, octaves: i32) -> Self {
        // fastnoise-lite takes an `i32` seed and does `seed += 1` per octave, which panics
        // in debug builds near `i32::MAX`: keep 30 bits so it can never overflow.
        let mut noise = FastNoiseLite::with_seed((seed >> 34) as i32);
        noise.set_noise_type(Some(NoiseType::OpenSimplex2));
        noise.set_frequency(Some(frequency));
        noise.set_fractal_type(Some(FractalType::FBm));
        noise.set_fractal_octaves(Some(octaves));
        Self(noise)
    }

    /// Clamped so callers can rely on the bound for early exits. Block coordinates are
    /// exact in `f32` (|x| < 2^24).
    pub(crate) fn sample(&self, x: i32, z: i32) -> f32 {
        self.0.get_noise_2d(x as f32, z as f32).clamp(-1.0, 1.0)
    }
}
