//! One link's far view (ADR 0046): [`TileStream`], the twin of the chunk stream's
//! `ClientChunks`, pure state on the link entity.
//!
//! The client asks only for a radius (`SetFarView`, clamped to `0..=FAR_VIEW_MAX`, capped by
//! the server's `far_view_radius`, applied at most once per `view_distance_cooldown_ticks`)
//! and acknowledges tiles (`TileAck`, freeing the window like `ChunkAck`); the server alone
//! picks the tiles, around its own position of the player (INV-18). The desired tiles
//! (`rings::desired_tiles`) are computed again only when the player's chunk column, the
//! radius or how far its full chunks are drawn changes; between two changes a tick costs what
//! it sends: the places left to send are kept (`waiting`), so what the client already holds is
//! never walked again (INV-30).
//!
//! Sending is nearest first and stops at the first tile not built yet, like the chunks: a tile
//! is sent when it is not held, or held at an older revision than the server's. A held tile no
//! longer desired is unloaded only once every desired tile overlapping it is held (sent): a
//! level change never opens a hole, the finer or coarser tiles going out first on the same
//! ordered channel.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::*;
use game_protocol::{FAR_VIEW_MAX, FarToClient, TilePayload};
use game_voxel::far::TileKey;

use super::FarLimits;
use super::rings::{children, desired_tiles, nearest_distance_squared, parent};
use crate::realm::{InRealm, LandMark, LandShown};

/// Bytes a tile message counts on top of its payload (variant, key, revision, length,
/// lightyear's headers), as a chunk message does.
pub const TILE_MESSAGE_OVERHEAD: usize = 32;

/// Desired tiles looked at per stream and tick when picking tiles to build: bounded work.
const SCAN_PER_STREAM: usize = 256;

/// Bytes a `Tile` message with `payload` counts against the link's budget.
#[must_use]
pub fn tile_cost(payload: &TilePayload) -> usize {
    payload
        .as_bytes()
        .len()
        .saturating_add(TILE_MESSAGE_OVERHEAD)
}

/// Where a desired tile stands for a client, as [`TileStream::next_tiles`] asks it (told the
/// revision the client holds).
#[derive(Clone, Debug)]
pub enum TileReady {
    /// The client holds it at its current revision: nothing to send.
    Held,
    /// Built at this revision (the tile's current one): send it.
    Ready(u32, Arc<TilePayload>),
    /// Not built yet at its current revision (or being rebuilt): wait.
    Pending,
    /// The server will never have it this run (its build failed): skip it.
    Missing,
}

/// A far view change [`TileStream::apply_request`] just applied: what to send.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FarChange {
    /// The radius now granted, for `FarToClient::FarView`.
    pub chunks: u8,
    /// The tiles to unload first (`TileUnload`).
    pub unload: Vec<TileKey>,
}

/// Server, on each connected link: its far view. Inserted when the link connects (so a
/// `SetFarView` sent before its player spawns is kept); streams only once its player exists. Its tiles are
/// those of the realm the link is shown, as the chunks of its stream.
#[derive(Component, Clone, Debug)]
#[require(InRealm, LandShown)]
pub struct TileStream {
    pub(super) mark: LandMark,
    /// The largest radius granted (the server's cap).
    max_radius: u8,
    /// The radius granted now (0: no far view).
    radius: u8,
    window: usize,
    ack_abuse_threshold: u32,
    /// At least 1.
    cooldown_ticks: u32,
    /// Ticks left before the next request may be applied (0: at once).
    cooldown_left: u32,
    /// The latest `SetFarView` not applied yet, clamped to the protocol's range.
    pending: Option<u8>,
    /// The player's chunk column the desired tiles were computed for.
    centre: Option<(i32, i32)>,
    /// How far its full chunks are drawn, in chunks: they hide the tiles under them.
    drawn: i32,
    /// The desired tiles, nearest first, and each one's place in that order.
    desired: Vec<TileKey>,
    index: BTreeMap<TileKey, usize>,
    /// The places in `desired` left to send, nearest first: every other desired tile is held
    /// at its current revision, or will not be built until an edit changes it.
    waiting: BTreeSet<usize>,
    /// The tiles the client holds (sent, acknowledged or not) and the revision sent.
    held: BTreeMap<TileKey, u32>,
    /// Held tiles, desired or not, whose revision changed since they were sent: sent again as
    /// soon as they are desired.
    outdated: BTreeSet<TileKey>,
    /// Held tiles no longer desired, waiting for the desired tiles overlapping them.
    stale: BTreeSet<TileKey>,
    /// Tiles sent and not acknowledged yet.
    in_flight: usize,
    /// The link's acks went past the abuse threshold (the link's chunk stream throttled).
    abusive: bool,
    /// `Tile` messages sent so far.
    pub sent: u32,
    /// Their bytes, as counted by [`tile_cost`].
    pub sent_bytes: u64,
    /// `TileUnload` messages sent so far.
    pub unloaded: u32,
    /// Tiles acknowledged so far (never more than sent).
    pub acked: u32,
    /// Acknowledged tiles beyond those in flight, plus empty acks: ignored. An honest client
    /// never has any.
    pub excess_acks: u32,
    /// `TileAck` messages over the per-frame cap (the window), dropped unread.
    pub dropped_acks: u32,
    /// `SetFarView` messages received.
    pub requests: u32,
    /// Requests replaced by a later one before the cooldown let them apply.
    pub superseded_requests: u32,
    /// Requests above `FAR_VIEW_MAX`, clamped. An honest client sends none.
    pub clamped_requests: u32,
}

impl TileStream {
    /// A link's far view, off until its client asks: `limits` from the server's settings,
    /// `cooldown_ticks` and `ack_abuse_threshold` the chunk stream's (`StreamingLimits`).
    #[must_use]
    pub fn new(limits: &FarLimits, cooldown_ticks: u32, ack_abuse_threshold: u32) -> Self {
        Self {
            mark: LandMark::default(),
            max_radius: limits.max_radius.min(FAR_VIEW_MAX),
            radius: 0,
            window: limits.window(),
            ack_abuse_threshold: ack_abuse_threshold.max(1),
            cooldown_ticks: cooldown_ticks.max(1),
            cooldown_left: 0,
            pending: None,
            centre: None,
            drawn: 0,
            desired: Vec::new(),
            index: BTreeMap::new(),
            waiting: BTreeSet::new(),
            held: BTreeMap::new(),
            outdated: BTreeSet::new(),
            stale: BTreeSet::new(),
            in_flight: 0,
            abusive: false,
            sent: 0,
            sent_bytes: 0,
            unloaded: 0,
            acked: 0,
            excess_acks: 0,
            dropped_acks: 0,
            requests: 0,
            superseded_requests: 0,
            clamped_requests: 0,
        }
    }

    /// The client is shown another land: it holds no tile of it, and owes no answer for those of the one it leaves. The
    /// view it asked for stays.
    pub(super) fn leave_land(&mut self) {
        self.centre = None;
        self.desired.clear();
        self.index.clear();
        self.waiting.clear();
        self.held.clear();
        self.outdated.clear();
        self.stale.clear();
        self.in_flight = 0;
    }

    /// The radius granted now, in chunks (0: no far view).
    #[must_use]
    pub fn radius(&self) -> u8 {
        self.radius
    }

    /// The chunk column the desired tiles were computed for.
    #[must_use]
    pub fn centre(&self) -> Option<(i32, i32)> {
        self.centre
    }

    /// The desired tiles, nearest first.
    #[must_use]
    pub fn desired(&self) -> &[TileKey] {
        &self.desired
    }

    /// The revision of `key` the client holds, if it holds it.
    #[must_use]
    pub fn held(&self, key: TileKey) -> Option<u32> {
        self.held.get(&key).copied()
    }

    /// Tiles the client holds.
    #[must_use]
    pub fn held_len(&self) -> usize {
        self.held.len()
    }

    /// Tiles sent and not acknowledged.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    /// Whether this link's tile acks got it throttled.
    #[must_use]
    pub fn abusive(&self) -> bool {
        self.abusive
    }

    /// Records a `SetFarView { chunks }`: clamped to `0..=FAR_VIEW_MAX` (counted when it was
    /// out of range), replacing the pending one (counted). Constant work; nothing is computed
    /// before [`Self::apply_request`].
    pub fn request(&mut self, chunks: u8) {
        self.requests = self.requests.saturating_add(1);
        let clamped = chunks.min(FAR_VIEW_MAX);
        if clamped != chunks {
            self.clamped_requests = self.clamped_requests.saturating_add(1);
            debug!(chunks, clamped, "far view request out of range: clamped");
        }
        if self.pending.replace(clamped).is_some() {
            self.superseded_requests = self.superseded_requests.saturating_add(1);
        }
    }

    /// One server tick of the far view's rate limit: once the cooldown has run out, takes the
    /// pending request, caps it at the server's radius and applies it (the desired tiles
    /// computed again when it changed). Returns what to send (`TileUnload`s, then the
    /// answer), even when the radius did not change: every applied request is answered.
    pub fn apply_request(&mut self) -> Option<FarChange> {
        self.cooldown_left = self.cooldown_left.saturating_sub(1);
        if self.cooldown_left > 0 {
            return None;
        }
        let requested = self.pending.take()?;
        self.cooldown_left = self.cooldown_ticks;
        let radius = requested.min(self.max_radius);
        let unload = if radius == self.radius {
            Vec::new()
        } else {
            self.radius = radius;
            self.recompute()
        };
        Some(FarChange {
            chunks: radius,
            unload,
        })
    }

    /// One server tick of following the player at chunk column `centre`, its full chunks drawn out to
    /// `drawn` chunks: the desired tiles computed again when either changed (constant work
    /// otherwise). Returns the tiles to unload
    /// at once (no desired tile overlaps them, or every one that does is held).
    pub fn follow(&mut self, centre: (i32, i32), drawn: i32) -> Vec<TileKey> {
        if self.centre == Some(centre) && self.drawn == drawn {
            return Vec::new();
        }
        self.centre = Some(centre);
        self.drawn = drawn;
        self.recompute()
    }

    /// The desired tiles of the radius around the centre, those not held at their current
    /// revision waiting to be sent, the held tiles no longer desired marked stale; returns
    /// those that may go at once.
    fn recompute(&mut self) -> Vec<TileKey> {
        self.desired = match self.centre {
            Some(centre) => desired_tiles(centre, self.radius, self.drawn),
            None => Vec::new(),
        };
        self.index = self
            .desired
            .iter()
            .enumerate()
            .map(|(i, &key)| (key, i))
            .collect();
        self.waiting = self
            .desired
            .iter()
            .enumerate()
            .filter(|(_, key)| !self.held.contains_key(key) || self.outdated.contains(key))
            .map(|(i, _)| i)
            .collect();
        self.stale = self
            .held
            .keys()
            .copied()
            .filter(|key| !self.index.contains_key(key))
            .collect();
        let candidates: Vec<TileKey> = self.stale.iter().copied().collect();
        self.take_unloads(candidates)
    }

    /// The server's revision of `keys` changed (edits, ADR 0046 "Updates"): those this stream
    /// desires wait to be sent again. Every change must be told, the tiles neither desired nor
    /// held included. Bounded by the keys given.
    pub fn revisions_bumped(&mut self, keys: &[TileKey]) {
        for key in keys {
            if self.held.contains_key(key) {
                self.outdated.insert(*key);
            }
            if let Some(&place) = self.index.get(key) {
                self.waiting.insert(place);
            }
        }
    }

    /// Up to `max` of the tiles waiting that `needs` says must be built (it is told the
    /// revision the client holds), each with its squared distance (comparable between streams:
    /// the nearest are built first). At most `SCAN_PER_STREAM` tiles looked at.
    pub fn to_build(
        &self,
        max: usize,
        needs: impl Fn(TileKey, Option<u32>) -> bool,
    ) -> Vec<(i64, TileKey)> {
        let Some(centre) = self.centre else {
            return Vec::new();
        };
        // Never more than the window can take now (review of L4/L5): a client that does not
        // ack would otherwise have tiles built ahead without end, crowding the shared cache.
        let room = self.window.saturating_sub(self.in_flight);
        self.waiting
            .iter()
            .take(SCAN_PER_STREAM)
            .filter_map(|&place| self.desired.get(place).copied())
            .filter(|&key| needs(key, self.held(key)))
            .take(max.min(room))
            .map(|key| (nearest_distance_squared(key, centre), key))
            .collect()
    }

    /// One server tick of sending: tiles nearest first while `budget` (the link's, what the
    /// full chunks left) is positive and the window has room, each one desired and not held at
    /// its current revision (`lookup`, told the revision the client holds), up to the first
    /// one not built. Then the stale tiles whose replacements are now all held. Returns the
    /// messages in order: tiles, then unloads.
    pub fn next_tiles(
        &mut self,
        budget: &mut i64,
        mut lookup: impl FnMut(TileKey, Option<u32>) -> TileReady,
    ) -> Vec<FarToClient> {
        let mut out = Vec::new();
        let mut sent = Vec::new();
        while *budget > 0 && self.in_flight < self.window {
            let Some(&place) = self.waiting.first() else {
                break;
            };
            let Some(&key) = self.desired.get(place) else {
                // Never happens (both are made together): dropped rather than asked forever.
                self.waiting.remove(&place);
                continue;
            };
            match lookup(key, self.held(key)) {
                TileReady::Held => {
                    self.outdated.remove(&key);
                    self.waiting.remove(&place);
                }
                TileReady::Missing => {
                    self.waiting.remove(&place);
                }
                TileReady::Ready(revision, payload) => {
                    let cost = tile_cost(&payload);
                    *budget = budget.saturating_sub(i64::try_from(cost).unwrap_or(i64::MAX));
                    self.sent = self.sent.saturating_add(1);
                    self.sent_bytes = self
                        .sent_bytes
                        .saturating_add(u64::try_from(cost).unwrap_or(u64::MAX));
                    self.in_flight += 1;
                    self.held.insert(key, revision);
                    self.outdated.remove(&key);
                    self.waiting.remove(&place);
                    sent.push(key);
                    out.push(FarToClient::Tile {
                        key: key.into(),
                        revision,
                        payload: TilePayload::clone(&payload),
                    });
                }
                TileReady::Pending => break,
            }
        }
        if !sent.is_empty() && !self.stale.is_empty() {
            // Only a tile just sent can complete a stale tile's replacement: its ancestors
            // and descendants among the stale ones are looked at, at most 87 per tile sent.
            let mut candidates = Vec::new();
            for key in sent {
                let mut up = parent(key);
                while let Some(ancestor) = up {
                    candidates.push(ancestor);
                    up = parent(ancestor);
                }
                let mut below: Vec<TileKey> = children(key).collect();
                while let Some(descendant) = below.pop() {
                    candidates.push(descendant);
                    below.extend(children(descendant));
                }
            }
            candidates.retain(|key| self.stale.contains(key));
            candidates.sort_unstable();
            candidates.dedup();
            out.extend(
                self.take_unloads(candidates)
                    .into_iter()
                    .map(|key| FarToClient::TileUnload { key: key.into() }),
            );
        }
        out
    }

    /// The stale tiles among `candidates` whose overlapping desired tiles are all held:
    /// forgotten (no longer held) and returned, to unload.
    fn take_unloads(&mut self, candidates: Vec<TileKey>) -> Vec<TileKey> {
        let ready: Vec<TileKey> = candidates
            .into_iter()
            .filter(|&key| self.stale.contains(&key) && self.replaced(key))
            .collect();
        for key in &ready {
            self.stale.remove(key);
            self.held.remove(key);
            self.outdated.remove(key);
        }
        self.unloaded = self
            .unloaded
            .saturating_add(u32::try_from(ready.len()).unwrap_or(u32::MAX));
        ready
    }

    /// Whether every desired tile overlapping `key` (an ancestor, or descendants) is held.
    fn replaced(&self, key: TileKey) -> bool {
        let mut up = parent(key);
        while let Some(ancestor) = up {
            if self.index.contains_key(&ancestor) {
                return self.held.contains_key(&ancestor);
            }
            up = parent(ancestor);
        }
        children(key).all(|child| self.covered_below(child))
    }

    /// Whether every desired tile inside `key` (itself included) is held.
    fn covered_below(&self, key: TileKey) -> bool {
        if self.index.contains_key(&key) {
            return self.held.contains_key(&key);
        }
        children(key).all(|child| self.covered_below(child))
    }

    /// Handles a `TileAck { count }`, the `nth` (from 0) read from this client this frame.
    /// Returns `true` when this ack just made the link abusive (the caller throttles its chunk
    /// stream and logs it once). At most a window of acks read per frame; an ack never frees
    /// more than the tiles in flight; the rest is counted and ignored (the `ChunkAck` rules).
    pub fn ack(&mut self, count: u16, nth: usize) -> bool {
        if nth >= self.window {
            self.dropped_acks = self.dropped_acks.saturating_add(1);
        } else {
            let acked = usize::from(count).min(self.in_flight);
            self.in_flight -= acked;
            // `acked <= count`: both fit a `u16`.
            let acked = u16::try_from(acked).unwrap_or(u16::MAX);
            self.acked = self.acked.saturating_add(u32::from(acked));
            let invalid = if count == 0 {
                1
            } else {
                u32::from(count.saturating_sub(acked))
            };
            if invalid > 0 {
                self.excess_acks = self.excess_acks.saturating_add(invalid);
                debug!(count, acked, "excess tile ack ignored");
            }
        }
        let abuse = self.excess_acks.saturating_add(self.dropped_acks);
        if !self.abusive && abuse >= self.ack_abuse_threshold {
            self.abusive = true;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
