//! Server ticks, for whoever counts in them: milliseconds in ticks, and whether what a client says it did is
//! ahead of the server.

use game_sim::{TICK_HZ, Tick};

/// How far ahead of the server a request's tick may be and still be waited for (one second):
/// a client leads by its margin only once its messages have travelled, a few ticks on a good
/// link, more under jitter.
pub(crate) const MAX_EDIT_LEAD_TICKS: u32 = TICK_HZ;

/// Whether what a client says it did at `tick` waits, the server having simulated `now`: it is ahead,
/// and by no more than a client leads.
pub(crate) fn is_ahead(tick: Tick, now: Tick) -> bool {
    // Wrapping: a late request's lead is huge, so out of the range too.
    (1..=MAX_EDIT_LEAD_TICKS).contains(&tick.0.wrapping_sub(now.0))
}

/// `ms` milliseconds in whole server ticks, rounded up (at least 1).
pub fn ticks_of_ms(ms: u32) -> u32 {
    // From the exact rate, not `TICK_DURATION` (truncated to the nanosecond, it would make
    // 10 s last 300.000003 ticks, rounded up to 301).
    let ticks = (u64::from(ms) * u64::from(TICK_HZ)).div_ceil(1_000).max(1);
    u32::try_from(ticks).unwrap_or(u32::MAX)
}
