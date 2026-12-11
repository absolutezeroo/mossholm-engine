//! FNV-1a 64, for the tests that pin bytes by their hash (`tests/generate.rs`'s goldens, the
//! `worldmap` example's determinism test). Included with `#[path]`: a file directly in
//! `tests/` would be built as a test of its own.

/// FNV-1a 64 of `bytes`: a fixed algorithm, the same on every platform and Rust version, and
/// independent of the generator's own hash.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}
