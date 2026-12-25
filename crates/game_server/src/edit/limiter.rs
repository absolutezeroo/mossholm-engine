//! How often a link may edit and press: two token buckets and the cooldown, counted in the ticks
//! its requests name.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_sim::{EDIT_COOLDOWN_TICKS, EditCooldown, Tick};

use super::held::HeldEdits;
use super::mining::MiningStart;

/// Default edit requests one connection may send in a burst. An honest client sends at most
/// one per [`EDIT_COOLDOWN_TICKS`] (its own cooldown), so a full bucket only absorbs network
/// jitter. Server setting `edit_burst`.
pub const EDIT_BURST: u32 = 10;

/// Default ticks per token added back to the bucket: the edit cooldown, so a client that
/// respects it never runs dry. Server setting `edit_refill_ticks`.
pub const EDIT_REFILL_TICKS: u32 = EDIT_COOLDOWN_TICKS;

/// Ranges of `edit_burst` and `edit_refill_ticks`: proposed bounds, to measure with bots
/// (ADR 0020 open points).
pub const EDIT_BURST_RANGE: RangeInclusive<u32> = 1..=1_000;
pub const EDIT_REFILL_TICKS_RANGE: RangeInclusive<u32> = 1..=3_000;

/// Default presses (`Edit::Interact`) one connection may send in a burst, each also an edit
/// (ADR 0041): a press costs every client in view a remesh and a relight. Server setting
/// `interact_burst`.
pub const INTERACT_BURST: u32 = 10;

/// Default ticks per press given back: the edit cooldown, so a client that respects it never
/// sees a press undone. Server setting `interact_refill_ticks`: larger, presses are rarer than
/// other edits.
pub const INTERACT_REFILL_TICKS: u32 = EDIT_COOLDOWN_TICKS;

/// Default ticks a break may come before its mining time is over (ADR 0023): what a late
/// `ClientIntent::Mine` costs an honest client (200 ms). Server setting
/// `mining_tolerance_ticks`.
pub const MINING_TOLERANCE_TICKS: u32 = 6;

/// Range of `mining_tolerance_ticks`: its largest, the longest a block takes with its tool,
/// all but stops the check.
pub const MINING_TOLERANCE_RANGE: RangeInclusive<u32> = 0..=game_voxel::MAX_MINING_TICKS as u32;

/// Edit requests read per connection and per server frame; the rest are dropped unanswered
/// and counted (bounded work whatever a client floods; a frame applies at most what a link may
/// have waiting, `MAX_HELD_EDITS`). The
/// client resolves a dropped request with the ack of a later one, or by itself after a while
/// (its setting `edit_answer_timeout_ms`). Default and code ceiling
/// of the server setting `max_edit_requests_per_frame` (it may lower it, never raise it).
pub const MAX_EDIT_REQUESTS_PER_FRAME: usize = 8;

/// The edit rate limits, from the server configuration (defaults: the constants above).
/// A resource; each connection's [`EditLimiter`] copies it when the client connects.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct EditLimits {
    /// Bucket size, at least 1.
    pub burst: u32,
    /// Ticks per token added back, at least 1.
    pub refill_ticks: u32,
    /// The bucket of presses, spent on top of the edit's, at least 1.
    pub interact_burst: u32,
    /// Ticks per press added back, at least 1.
    pub interact_refill_ticks: u32,
    /// Requests read per connection and frame, capped by [`MAX_EDIT_REQUESTS_PER_FRAME`].
    pub max_requests_per_frame: usize,
    /// Ticks a break may come before its mining time is over.
    pub mining_tolerance_ticks: u32,
}

impl Default for EditLimits {
    fn default() -> Self {
        Self {
            burst: EDIT_BURST,
            refill_ticks: EDIT_REFILL_TICKS,
            interact_burst: INTERACT_BURST,
            interact_refill_ticks: INTERACT_REFILL_TICKS,
            max_requests_per_frame: MAX_EDIT_REQUESTS_PER_FRAME,
            mining_tolerance_ticks: MINING_TOLERANCE_TICKS,
        }
    }
}

/// How long after its tick an edit still counts for that tick in the cooldown (half a second):
/// a packet lost and sent again. Later than that, it counts for the last tick this allows. It is
/// also what a client that lies about its ticks gains: after a pause, the edits this many ticks
/// hold accepted together (three), never a faster rate.
pub(super) const MAX_EDIT_LATENESS_TICKS: u32 = game_sim::TICK_HZ / 2;

/// Server, on each connected client's link entity: its edit rate limit, cooldown and
/// counters. Inserted when the client connects.
#[derive(Component, Clone, Debug)]
#[require(HeldEdits)]
pub struct EditLimiter {
    edits: Bucket,
    pub(super) presses: Bucket,
    pub(super) cooldown: EditCooldown,
    /// The last request's `seq`.
    last_seq: Option<u32>,
    /// What it mines, since when (`mining`).
    pub(super) mining: Option<MiningStart>,
    /// [`EditLimits::mining_tolerance_ticks`].
    pub(super) mining_tolerance: u32,
    /// Edits applied.
    pub accepted: u32,
    /// Edits refused (and answered with `EditResult::Rejected`).
    pub rejected: u32,
    /// Requests over [`MAX_EDIT_REQUESTS_PER_FRAME`], sent again, or past those a link may have
    /// waiting ([`HeldEdits`]), dropped unanswered.
    pub dropped: u32,
}

impl EditLimiter {
    /// A full bucket of `limits.burst` at `now`.
    pub fn new(now: Tick, limits: &EditLimits) -> Self {
        Self {
            edits: Bucket::full(now, limits.burst, limits.refill_ticks),
            presses: Bucket::full(now, limits.interact_burst, limits.interact_refill_ticks),
            cooldown: EditCooldown::default(),
            last_seq: None,
            mining: None,
            mining_tolerance: limits.mining_tolerance_ticks,
            accepted: 0,
            rejected: 0,
            dropped: 0,
        }
    }

    /// Whether request `seq` comes after the last one, which it then is: a request sent again is
    /// no request. Without this a press could be replayed each time its revert brings back the
    /// state it expects (ADR 0041). The `seq` wraps, so after is within half its range.
    pub(crate) fn is_new(&mut self, seq: u32) -> bool {
        let new = self
            .last_seq
            .is_none_or(|last| (1..=u32::MAX / 2).contains(&seq.wrapping_sub(last)));
        if new {
            self.last_seq = Some(seq);
        }
        new
    }

    /// Takes an edit's token if any.
    pub(super) fn take_token(&mut self, now: Tick) -> bool {
        self.edits.take(now)
    }

    /// The tick an edit applied at `now` counts for in the cooldown, its client saying it made
    /// it at `asked_at`. The client measured the cooldown between the ticks of its clicks: two
    /// clicks it rightly spaced may be applied closer (the first came late), and measured
    /// between their arrivals the second would be refused. The client's word buys nothing: the
    /// token bucket, in server ticks, bounds the rate; here the tick is never after `now`,
    /// before [`MAX_EDIT_LATENESS_TICKS`] ago, nor before the last accepted edit's.
    pub(super) fn made_at(&self, asked_at: Tick, now: Tick) -> Tick {
        let before = |tick: Tick| now.0.wrapping_sub(tick.0);
        // Half the range and more is a tick to come, not one long gone.
        let late = match before(asked_at) {
            late if late > u32::MAX / 2 => 0,
            late => late.min(MAX_EDIT_LATENESS_TICKS),
        };
        let since_last = self.cooldown.last_edit().map_or(late, before);
        Tick(now.0.wrapping_sub(late.min(since_last)))
    }
}

/// A token bucket refilled in ticks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Bucket {
    tokens: u32,
    burst: u32,
    /// At least 1 (a division).
    refill_ticks: u32,
    refilled_at: Tick,
}

impl Bucket {
    /// `burst` tokens at `now`.
    const fn full(now: Tick, burst: u32, refill_ticks: u32) -> Self {
        Self {
            tokens: burst,
            burst,
            refill_ticks: if refill_ticks == 0 { 1 } else { refill_ticks },
            refilled_at: now,
        }
    }

    /// Refills for the ticks elapsed since the last refill, then takes a token if any.
    /// `wrapping_sub`: correct across the tick wrap-around.
    pub(super) fn take(&mut self, now: Tick) -> bool {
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
