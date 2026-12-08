//! Unloading (ADR 0014): a loaded chunk that no player has wanted for
//! `chunk_unload_delay_ticks` is dropped from memory, if it was never modified: the
//! generator, pure and seeded, gives it back identical (revision 0) when a player comes back.
//! A chunk is wanted while it is in the retained cylinder (`Interest::retained`, with
//! hysteresis) of a client's stream, so a chunk a client holds or waits for is never dropped;
//! the spawn area is pinned.
//!
//! A sweep looks at a bounded number of loaded chunks per tick, resuming where it stopped. A
//! chunk goes once seen unwanted on visits at least the delay apart; a player passing by
//! between two visits may go unnoticed, which at worst regenerates an unmodified chunk.
//!
//! Modified chunks are tracked here, not read from revisions: an edit marks its chunk before
//! anything else, so no failure further on can let it be unloaded.
// ponytail: a modified chunk stays in memory for good, at most `max_modified_chunks` of them
// (past that, an edit that would modify one more is refused). Chunk persistence (the future
// persistence ADR named in ADR 0014, `game_persistence`) saves them and lifts both: then any
// idle chunk can be unloaded.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_sim::{TICK_HZ, Tick, VoxelWorld};
use game_voxel::ChunkPos;

use super::{ChunkMessages, WorldLimits, round_robin};
use crate::streaming::ChunkStream;

/// Default ticks an unmodified chunk nobody wants stays loaded: 30 s (Luanti: 29 s), so a
/// player turning back finds it without regeneration. Server setting
/// `chunk_unload_delay_ticks`.
pub const DEFAULT_UNLOAD_DELAY_TICKS: u32 = 30 * TICK_HZ;
/// Code ceiling of `chunk_unload_delay_ticks`: one hour.
pub const MAX_UNLOAD_DELAY_TICKS: u32 = 3600 * TICK_HZ;
/// Loaded chunks the sweep looks at per tick: bounded work (each against every stream).
const SWEEP_PER_TICK: usize = 1024;
/// Default modified chunks kept in memory (they cannot be unloaded before persistence): at
/// most 128 KiB each (storage and encoded bytes of a `Direct` chunk), so 512 MiB at worst,
/// usually far less. Server setting `max_modified_chunks`.
pub const DEFAULT_MAX_MODIFIED_CHUNKS: usize = 4096;
/// Code ceiling of `max_modified_chunks` (2 GiB at worst).
pub const MAX_MODIFIED_CHUNKS: usize = 16_384;

/// Which loaded chunks may be unloaded, and since when nobody wants them.
#[derive(Resource, Default, Debug)]
pub struct ChunkResidency {
    /// Never unloaded: the spawn area.
    pinned: BTreeSet<ChunkPos>,
    /// Edited since loaded: never unloaded (until chunk persistence). At most the cap given
    /// to [`Self::may_modify`], plus the edits of one frame.
    modified: BTreeSet<ChunkPos>,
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

    /// Records an edit of chunk `pos`: it is never unloaded from now on.
    pub fn mark_modified(&mut self, pos: ChunkPos) {
        self.modified.insert(pos);
    }

    pub fn is_modified(&self, pos: ChunkPos) -> bool {
        self.modified.contains(&pos)
    }

    pub fn modified_len(&self) -> usize {
        self.modified.len()
    }

    /// Whether an edit may modify chunk `pos`: it already is, or fewer than `max` chunks are.
    pub fn may_modify(&self, pos: ChunkPos, max: usize) -> bool {
        self.modified.contains(&pos) || self.modified.len() < max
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
    let batch: Vec<ChunkPos> = round_robin(&messages.0, residency.cursor)
        .take(SWEEP_PER_TICK)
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
        if wanted || residency.is_modified(pos) {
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
