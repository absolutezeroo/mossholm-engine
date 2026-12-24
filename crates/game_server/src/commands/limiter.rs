//! The command rate limit: a token bucket per link, refilled in server ticks (never the wall
//! clock), and the limits from `server.ron` (INV-22).

use bevy::prelude::{Component, Resource};
use game_sim::Tick;

/// Default of `command_max_bytes`.
pub const DEFAULT_COMMAND_MAX_BYTES: u32 = 256;
/// Range of `command_max_bytes`: up to the wire's ceiling.
pub const COMMAND_MAX_BYTES_RANGE: std::ops::RangeInclusive<u32> = 32..=512;
const _: () =
    assert!(*COMMAND_MAX_BYTES_RANGE.end() as usize == game_protocol::MAX_COMMAND_LINE_BYTES);
/// Default of `command_burst`.
pub const DEFAULT_COMMAND_BURST: u32 = 5;
/// Range of `command_burst`.
pub const COMMAND_BURST_RANGE: std::ops::RangeInclusive<u32> = 1..=30;
/// Default of `command_refill_ticks` (10 ticks: three commands a second at 30 Hz).
pub const DEFAULT_COMMAND_REFILL_TICKS: u32 = 10;
/// Range of `command_refill_ticks`.
pub const COMMAND_REFILL_TICKS_RANGE: std::ops::RangeInclusive<u32> = 1..=600;
/// Default of `command_silence_after`: refusals in a row before a link is no longer answered.
pub const DEFAULT_COMMAND_SILENCE_AFTER: u32 = 20;
/// Range of `command_silence_after`.
pub const COMMAND_SILENCE_AFTER_RANGE: std::ops::RangeInclusive<u32> = 1..=1_000;

/// The command limits (`ServerConfig::command_limits`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandLimits {
    /// The longest line run, in bytes (the wire allows more).
    pub max_bytes: usize,
    pub burst: u32,
    pub refill_ticks: u32,
    /// Refusals in a row past which a link is no longer answered.
    pub silence_after: u32,
}

impl Default for CommandLimits {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_COMMAND_MAX_BYTES as usize,
            burst: DEFAULT_COMMAND_BURST,
            refill_ticks: DEFAULT_COMMAND_REFILL_TICKS,
            silence_after: DEFAULT_COMMAND_SILENCE_AFTER,
        }
    }
}

/// A link's command bucket and counters.
#[derive(Component, Clone, Debug)]
pub struct CommandLimiter {
    tokens: u32,
    burst: u32,
    /// At least 1 (a division).
    refill_ticks: u32,
    refilled_at: Tick,
    silence_after: u32,
    /// Refusals since the last token taken.
    refused_in_a_row: u32,
    /// Whether the flood was warned about (once per link).
    warned: bool,
    /// Lines over the rate limit, answered `RateLimited`.
    pub limited: u32,
    /// Lines over [`super::MAX_COMMANDS_PER_FRAME`], or of a link cut off, dropped unanswered.
    pub dropped: u32,
}

impl CommandLimiter {
    /// A full bucket at `now`.
    pub fn new(now: Tick, limits: &CommandLimits) -> Self {
        Self {
            tokens: limits.burst,
            burst: limits.burst,
            refill_ticks: limits.refill_ticks.max(1),
            refilled_at: now,
            silence_after: limits.silence_after,
            refused_in_a_row: 0,
            warned: false,
            limited: 0,
            dropped: 0,
        }
    }

    /// Refills for the ticks since the last refill (`wrapping_sub`: correct across the tick
    /// wrap-around), then takes a token if any; counts a refusal.
    pub fn take_token(&mut self, now: Tick) -> bool {
        let refills = now.0.wrapping_sub(self.refilled_at.0) / self.refill_ticks;
        if refills > 0 {
            self.tokens = self.tokens.saturating_add(refills).min(self.burst);
            self.refilled_at = Tick(
                self.refilled_at
                    .0
                    .wrapping_add(refills.wrapping_mul(self.refill_ticks)),
            );
        }
        match self.tokens.checked_sub(1) {
            Some(left) => {
                self.tokens = left;
                self.refused_in_a_row = 0;
                true
            }
            None => {
                self.limited = self.limited.saturating_add(1);
                self.refused_in_a_row = self.refused_in_a_row.saturating_add(1);
                false
            }
        }
    }

    /// Whether the last refusals in a row passed the limit: no more answers.
    pub fn silenced(&self) -> bool {
        self.refused_in_a_row > self.silence_after
    }

    /// `true` the first time only: the flood's one `warn`.
    pub fn take_silence_warning(&mut self) -> bool {
        !std::mem::replace(&mut self.warned, true)
    }
}
