//! The order and the per-frame budgets of the main thread's share of the chunk pipeline:
//! [`ViewPoint`] ranks chunks to mesh and to upload, [`UploadPacing`] bounds the uploads of a
//! frame and [`ArrivalPacing`] the world messages `net::world_sync` applies. Every budget
//! comes from [`MeshingSettings`] through [`budget`], so a bad value never panics.

use std::time::Duration;

use bevy::prelude::*;
use game_voxel::ChunkPos;

use super::{MAX_VIEW_BONUS, MeshingSettings};

/// A time budget of `ms` milliseconds. A negative, NaN or huge value is refused by
/// `try_from_secs_f32`: no time budget (zero), the pacing's floor alone.
fn budget(ms: f32) -> Duration {
    Duration::try_from_secs_f32(ms / 1000.0).unwrap_or(Duration::ZERO)
}

/// Where meshing work is ranked from: the player's chunk (the server streams around the
/// player, INV-18) and the camera's forward direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewPoint {
    pub center: ChunkPos,
    /// A unit vector, or zero for no direction preference (no camera, headless).
    pub forward: Vec3,
    /// [`MeshingSettings::view_bonus`], clamped to `0..=MAX_VIEW_BONUS`.
    pub bonus: f32,
}

impl ViewPoint {
    /// Nearest first, no direction preference.
    #[cfg(test)]
    pub fn nearest(center: ChunkPos) -> Self {
        Self {
            center,
            forward: Vec3::ZERO,
            bonus: 0.0,
        }
    }

    pub fn new(center: ChunkPos, forward: Vec3, bonus: f32) -> Self {
        Self {
            center,
            forward: forward.normalize_or_zero(),
            // Not `clamp`, which keeps a NaN: a NaN or negative bonus is no bonus.
            bonus: if bonus > 0.0 {
                bonus.min(MAX_VIEW_BONUS)
            } else {
                0.0
            },
        }
    }

    /// Sort key of chunk `pos`, lowest first: the squared distance scaled by
    /// `(1 - bonus × cos)²` for a chunk in front (`cos` of the angle between the camera's
    /// forward and the direction to the chunk, 0 at a right angle or behind), in 1/256 of a
    /// chunk², then the squared distance, then the position. A total order on positions, so
    /// ties never depend on a map's iteration order. The float part only decides between
    /// chunks of this client's own queue (nothing simulated or sent depends on it).
    pub fn rank(&self, pos: ChunkPos) -> (u64, i64, ChunkPos) {
        let squared = distance_sq(pos, self.center);
        let d = |a: i32, b: i32| (i64::from(a) - i64::from(b)) as f32;
        let offset = Vec3::new(
            d(pos.x, self.center.x),
            d(pos.y, self.center.y),
            d(pos.z, self.center.z),
        );
        let facing = offset.normalize_or_zero().dot(self.forward).max(0.0);
        let scale = f64::from(1.0 - self.bonus * facing);
        // Non-negative and finite (squared distances stay far below 2^53 in the world bounds);
        // `as` saturates anyway.
        let ranked = (squared as f64 * scale * scale * 256.0).round() as u64;
        (ranked, squared, pos)
    }
}

/// How many finished meshes a frame uploads: while the time spent plus the estimated cost of
/// one more upload fits the budget, never fewer than the floor nor more than the ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadPacing {
    budget: Duration,
    min: usize,
    max: usize,
}

impl UploadPacing {
    pub fn new(settings: &MeshingSettings) -> Self {
        let min = settings.min_uploads_per_frame;
        Self {
            budget: budget(settings.upload_budget_ms),
            min,
            max: settings.max_uploads_per_frame.max(min),
        }
    }

    /// Whether one more upload may start after `done` uploads that took `spent` this frame,
    /// one upload being expected to take `estimate`.
    pub fn allows(&self, done: usize, spent: Duration, estimate: Duration) -> bool {
        // Strictly below: a zero budget (bad setting) leaves the floor alone, even when the
        // first uploads of the session measure as zero.
        done < self.min || (done < self.max && spent + estimate < self.budget)
    }
}

/// Running estimate of one upload's main-thread cost: an exponential moving average that
/// gives each new sample 1/8 of the weight, so one slow upload does not halve the next frame.
pub fn next_upload_estimate(estimate: Duration, sample: Duration) -> Duration {
    (estimate * 7 + sample) / 8
}

/// How much of the world inbox a frame applies (`net::world_sync::WorldInbox`): while the
/// time spent is under the budget, and at least `min` messages, whatever the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrivalPacing {
    budget: Duration,
    min: usize,
    max_unloads: usize,
    max_light_backlog: u64,
}

impl ArrivalPacing {
    pub fn new(settings: &MeshingSettings) -> Self {
        let min = settings.min_arrivals_per_frame.max(1);
        Self {
            budget: budget(settings.arrival_budget_ms),
            min,
            max_unloads: settings.max_unloads_per_frame.max(min),
            max_light_backlog: u64::from(settings.max_light_backlog.max(1)),
        }
    }

    /// Whether one more message may be applied after `done` that took `spent`.
    pub fn allows(&self, done: usize, spent: Duration) -> bool {
        done < self.min || spent < self.budget
    }

    /// Whether the light thread can take more of the world's writes: with `backlog` events
    /// waiting at the bound, no message is applied, before the floor (ADR 0042 amendment of
    /// 2026-12-21).
    pub fn light_allows(&self, backlog: u64) -> bool {
        backlog < self.max_light_backlog
    }

    /// Whether one more pending unload may be done after `done` this frame, `spent` into it.
    pub fn allows_unload(&self, done: usize, spent: Duration) -> bool {
        done < self.max_unloads && (done < self.min || spent < self.budget)
    }
}

/// The square of the distance between two chunks, in chunks.
pub(super) fn distance_sq(a: ChunkPos, b: ChunkPos) -> i64 {
    let d = |a: i32, b: i32| i64::from(a) - i64::from(b);
    let (x, y, z) = (d(a.x, b.x), d(a.y, b.y), d(a.z, b.z));
    x * x + y * y + z * z
}
