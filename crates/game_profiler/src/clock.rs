//! The one clock of every measure: nanoseconds since the first call in this process.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();

/// Nanoseconds since the first call in this process, never 0: 0 stands for "not reached" in a
/// journey. Never decreases.
#[must_use]
pub fn now() -> u64 {
    let elapsed = START.get_or_init(Instant::now).elapsed().as_nanos();
    u64::try_from(elapsed).unwrap_or(u64::MAX).max(1)
}
