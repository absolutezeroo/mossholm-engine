//! Chance, for what is seen alone: a small generator (xorshift64*), so that a test draws the same.

/// Draws numbers.
#[derive(Clone, Debug)]
pub(crate) struct Dice(u64);

impl Default for Dice {
    fn default() -> Self {
        Self::new(0x9e37_79b9_7f4a_7c15)
    }
}

impl Dice {
    pub fn new(seed: u64) -> Self {
        // 0 would only ever give 0.
        Self(seed | 1)
    }

    fn next(&mut self) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }

    /// From 0 to under 1.
    pub fn share(&mut self) -> f32 {
        // 24 bits: what an `f32` holds.
        (self.next() >> 8) as f32 / (1 << 24) as f32
    }

    /// From -1 to under 1.
    pub fn either(&mut self) -> f32 {
        self.share() * 2.0 - 1.0
    }

    /// From 0 to under `count`; 0 of none.
    pub fn below(&mut self, count: usize) -> usize {
        ((self.share() * count as f32) as usize).min(count.saturating_sub(1))
    }

    /// `amount` as a whole number that is it on average.
    pub fn whole(&mut self, amount: f32) -> usize {
        // A float past the range, or no number, saturates.
        (amount.max(0.0) + self.share()) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_even_and_stays_in_its_range() {
        let mut dice = Dice::new(7);
        let draws: Vec<f32> = (0..10_000).map(|_| dice.share()).collect();
        assert!(draws.iter().all(|draw| (0.0..1.0).contains(draw)));
        let mean = draws.iter().sum::<f32>() / 10_000.0;
        assert!((mean - 0.5).abs() < 0.02, "{mean}");
        let total: usize = (0..10_000).map(|_| dice.whole(0.3)).sum();
        assert!((2_700..3_300).contains(&total), "{total}");
        assert_eq!(dice.below(0), 0);
        assert!((0..1000).all(|_| dice.below(3) < 3));
    }
}
