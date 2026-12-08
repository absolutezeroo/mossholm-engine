//! Unloading (ADR 0014): a loaded chunk that no player has wanted for
//! `chunk_unload_delay_ticks` is dropped from memory, if it was never modified (revision 0):
//! the generator, pure and seeded, gives it back identical when a player comes back. A chunk
//! is wanted while it is in the retained cylinder (`Interest::retained`, with hysteresis) of
//! a client's stream, so a chunk a client holds or waits for is never dropped; the spawn
//! area is pinned.
//!
//! A sweep looks at a bounded number of loaded chunks per tick, resuming where it stopped:
//! the delay is honoured within one sweep of the loaded chunks.
// ponytail: a modified chunk stays in memory for good. Chunk persistence (the future
// persistence ADR named in ADR 0014, `game_persistence`) saves it and lifts this: then any
// idle chunk can be unloaded.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use bevy::prelude::*;
use game_sim::{TICK_HZ, Tick, VoxelWorld};
use game_voxel::{ChunkPos, ChunkRevision};

use super::{ChunkMessages, WorldLimits};
use crate::streaming::ChunkStream;

/// Default ticks an unmodified chunk nobody wants stays loaded: 30 s (Luanti: 29 s), so a
/// player turning back finds it without regeneration. Server setting
/// `chunk_unload_delay_ticks`.
pub const DEFAULT_UNLOAD_DELAY_TICKS: u32 = 30 * TICK_HZ;
/// Code ceiling of `chunk_unload_delay_ticks`: one hour.
pub const MAX_UNLOAD_DELAY_TICKS: u32 = 3600 * TICK_HZ;
/// Loaded chunks the sweep looks at per tick: bounded work (each against every stream).
const SWEEP_PER_TICK: usize = 1024;

/// Which loaded chunks may be unloaded, and since when nobody wants them.
#[derive(Resource, Default, Debug)]
pub struct ChunkResidency {
    /// Never unloaded: the spawn area.
    pinned: BTreeSet<ChunkPos>,
    /// Loaded, unmodified chunks seen unwanted, with the tick they were first seen so.
    idle_since: BTreeMap<ChunkPos, Tick>,
    /// The last chunk the sweep looked at.
    cursor: Option<ChunkPos>,
    /// Chunks unloaded since startup.
    pub unloaded: u64,
}

impl ChunkResidency {
    /// `pinned` chunks are never unloaded.
    pub fn pinned(pinned: BTreeSet<ChunkPos>) -> Self {
        Self {
            pinned,
            ..Self::default()
        }
    }

    pub fn is_pinned(&self, pos: ChunkPos) -> bool {
        self.pinned.contains(&pos)
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ChunkResidency>()
        .add_systems(Update, unload_idle_chunks.after(super::spawn_generation));
}

/// Looks at the next [`SWEEP_PER_TICK`] loaded chunks (in `ChunkPos` order, wrapping
/// around): a wanted, pinned or modified one is kept and its idle time forgotten; another is
/// unloaded once idle for the delay.
fn unload_idle_chunks(
    streams: Query<'_, '_, &ChunkStream>,
    mut residency: ResMut<'_, ChunkResidency>,
    mut world: ResMut<'_, VoxelWorld>,
    mut messages: ResMut<'_, ChunkMessages>,
    tick: Res<'_, Tick>,
    limits: Res<'_, WorldLimits>,
) {
    let retained: Vec<_> = streams
        .iter()
        .filter_map(|stream| {
            let chunks = stream.chunks();
            Some((chunks.centre()?, chunks.interest().retained()))
        })
        .collect();
    let after = residency.cursor.map_or(Bound::Unbounded, Bound::Excluded);
    // From the cursor to the end, then from the start: `len` entries are all distinct.
    let batch: Vec<ChunkPos> = messages
        .0
        .range((after, Bound::Unbounded))
        .chain(messages.0.iter())
        .map(|(&pos, _)| pos)
        .take(SWEEP_PER_TICK.min(messages.0.len()))
        .collect();
    let Some(&last) = batch.last() else {
        return;
    };
    residency.cursor = Some(last);
    let delay = limits.unload_delay_ticks();
    let mut unloaded = 0_u32;
    for pos in batch {
        let wanted = residency.is_pinned(pos)
            || retained
                .iter()
                .any(|&(centre, cylinder)| cylinder.contains(centre, pos));
        let unmodified = messages.revision(pos) == Some(ChunkRevision(0));
        if wanted || !unmodified {
            residency.idle_since.remove(&pos);
            continue;
        }
        let since = *residency.idle_since.entry(pos).or_insert(*tick);
        if tick.0.wrapping_sub(since.0) >= delay {
            residency.idle_since.remove(&pos);
            world.remove_chunk(pos);
            messages.0.remove(&pos);
            unloaded += 1;
        }
    }
    if unloaded > 0 {
        residency.unloaded = residency.unloaded.saturating_add(u64::from(unloaded));
        debug!(
            unloaded,
            loaded = messages.0.len(),
            total_unloaded = residency.unloaded,
            "idle chunks unloaded"
        );
    }
}
