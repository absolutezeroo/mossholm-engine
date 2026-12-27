//! Seeded integer hashing: splitmix64, written here so its output never changes under us.
//!
//! `std::hash::DefaultHasher` is not used: its algorithm is not guaranteed stable across
//! Rust releases, and a changed hash would change the world.

/// One splitmix64 step (Vigna): a bijective mixer of a `u64`.
pub const fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Salt derived from a string id such as `mossholm:height`, never from a registry index:
/// adding a pack must not reshuffle what other ids generate.
/// `const` so salts are computed at compile time.
pub(crate) const fn salt(id: &str) -> u64 {
    let bytes = id.as_bytes();
    let (mut h, mut i) = (0, 0);
    while i < bytes.len() {
        h = splitmix64(h ^ bytes[i] as u64);
        i += 1;
    }
    h
}

/// Hash of a world column `(x, z)` for one salted use of the world seed.
pub(crate) fn column(seed: u64, salt: u64, x: i32, z: i32) -> u64 {
    // `as u32` keeps the two's complement bits: -1 and 0 hash differently.
    let h = splitmix64(seed ^ salt);
    let h = splitmix64(h ^ u64::from(x as u32));
    splitmix64(h ^ u64::from(z as u32))
}

/// Hash of a cell `(x, y, z)`, of blocks or of anything larger, for one salted use of the world seed.
pub(crate) fn cell(seed: u64, salt: u64, x: i32, y: i32, z: i32) -> u64 {
    // As `column`, the height last.
    splitmix64(column(seed, salt, x, z) ^ u64::from(y as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix64_matches_reference_output() {
        // First output of the reference generator seeded with 0 (state += golden gamma).
        assert_eq!(splitmix64(0), 0xE220_A839_7B1D_CDAF);
    }

    #[test]
    fn salts_and_columns_are_distinct() {
        assert_ne!(salt("core:height"), salt("core:bedrock"));
        assert_ne!(salt(""), salt("a"));
        let s = salt("core:bedrock");
        assert_ne!(column(1, s, 0, 0), column(1, s, -1, 0));
        assert_ne!(column(1, s, 0, 1), column(1, s, 1, 0));
        assert_ne!(column(1, s, 0, 0), column(2, s, 0, 0));
        assert_ne!(cell(1, s, 0, 0, 0), cell(1, s, 0, -1, 0));
        assert_ne!(cell(1, s, 0, 0, 0), column(1, s, 0, 0));
    }
}
