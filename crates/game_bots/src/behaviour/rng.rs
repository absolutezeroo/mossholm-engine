//! The bots' seeded random source.

/// A small seeded random source (SplitMix64): the same seed gives the same sequence on every
/// machine. Never for anything but bot behaviour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotRng(u64);

impl BotRng {
    /// The source of bot `index` in a run seeded `seed`.
    pub fn for_bot(seed: u64, index: u64) -> Self {
        let mut mixer = Self(seed ^ index.wrapping_mul(0xD1B5_4A32_D192_ED03));
        // One draw so that neighbouring indices start far apart.
        mixer.next_u64();
        mixer
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..n` (`n` at least 1; a tiny bias is irrelevant here).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }

    /// A random heading.
    pub fn yaw(&mut self) -> u16 {
        u16::try_from(self.below(u64::from(u16::MAX) + 1)).unwrap_or(0)
    }
}
