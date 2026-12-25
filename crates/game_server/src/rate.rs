//! A token bucket counted in server ticks: how often a client may ask for something.

use game_sim::Tick;

/// A token bucket refilled in ticks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bucket {
    tokens: u32,
    burst: u32,
    /// At least 1 (a division).
    refill_ticks: u32,
    refilled_at: Tick,
}

impl Bucket {
    /// `burst` tokens at `now`.
    pub(crate) const fn full(now: Tick, burst: u32, refill_ticks: u32) -> Self {
        Self {
            tokens: burst,
            burst,
            refill_ticks: if refill_ticks == 0 { 1 } else { refill_ticks },
            refilled_at: now,
        }
    }

    /// Refills for the ticks elapsed since the last refill, then takes a token if any.
    /// `wrapping_sub`: correct across the tick wrap-around.
    pub(crate) fn take(&mut self, now: Tick) -> bool {
        let refills = now.0.wrapping_sub(self.refilled_at.0) / self.refill_ticks;
        if refills > 0 {
            self.tokens = self.tokens.saturating_add(refills).min(self.burst);
            self.refilled_at = Tick(
                self.refilled_at
                    .0
                    .wrapping_add(refills.wrapping_mul(self.refill_ticks)),
            );
        }
        let Some(left) = self.tokens.checked_sub(1) else {
            return false;
        };
        self.tokens = left;
        true
    }
}
