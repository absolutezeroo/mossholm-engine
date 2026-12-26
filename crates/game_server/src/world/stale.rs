//! The cached chunks whose bytes are behind their blocks (INV-09: compression stays out of the
//! tick as far as it can). A change bumps its chunk's revision in [`ChunkMessages`] and marks it
//! here ([`StaleChunks::mark`]); nothing is encoded until somebody needs the bytes, a client the
//! chunk is sent to or a checkpoint, and then once for all of them ([`CurrentBytes`]). So a
//! chunk that changes every tick under nobody's eyes costs an encoding per save, not per tick.
//!
//! Whoever reads a chunk's bytes goes through [`ChunkBytes`], never through the cache itself,
//! whose bytes may be old. The revision and the sky mask there are always current.
//!
//! The order between a change and its chunk's `ChunkData` does not move: the world only changes
//! in stages `Intents` (the edits) and `Generate` (chunks coming in), so what is encoded in stage
//! `Send` or in `PostUpdate` holds exactly the changes its revision counts, every one of them
//! already sent to the clients that hold the chunk.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_protocol::WorldToClient;
use game_sim::VoxelWorld;
use game_voxel::ChunkPos;

use super::{ChunkMessages, changed_chunk_payload, layer_payload};

/// Changed chunks encoded again at most per tick for the clients' streams, all links together,
/// and as many for the checkpoints that can wait: the next ones wait a tick. A typical chunk
/// takes some tens of microseconds (13 of them zstd's, ADR 0005), so a small part of a tick; and
/// a client arriving where hundreds of chunks changed still gets 480 of them a second.
pub(crate) const MAX_ENCODES_PER_TICK: usize = 16;

/// The loaded chunks changed since their cached bytes were encoded. Bounded by the loaded
/// chunks. A chunk marked for nothing is only encoded once more.
#[derive(Resource, Default, Debug)]
pub(crate) struct StaleChunks {
    chunks: BTreeSet<ChunkPos>,
    /// A chunk could not be encoded: told once per run, not at every tick it is tried again.
    failed: bool,
}

impl StaleChunks {
    /// Chunk `pos` changed: its cached bytes are old.
    pub(crate) fn mark(&mut self, pos: ChunkPos) {
        self.chunks.insert(pos);
    }

    /// Chunk `pos` left the memory with its cached bytes.
    pub(super) fn unloaded(&mut self, pos: ChunkPos) {
        self.chunks.remove(&pos);
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, pos: ChunkPos) -> bool {
        self.chunks.contains(&pos)
    }
}

/// Re-encodes the cached message of chunk `pos` from `world`, its revision unchanged
/// ([`CurrentBytes`], when a client or a checkpoint needs a changed chunk's bytes), so they
/// get the edited chunk. `false` if the chunk has no cached message or could not be encoded.
pub(crate) fn refresh_cached_payload(
    messages: &mut ChunkMessages,
    world: &VoxelWorld,
    pos: ChunkPos,
) -> bool {
    let Some(chunk) = world.chunk(pos) else {
        return false;
    };
    let Some(WorldToClient::ChunkData {
        payload,
        parts,
        fluids,
        ..
    }) = messages.0.get_mut(&pos)
    else {
        return false;
    };
    match (
        changed_chunk_payload(chunk),
        layer_payload(world.second_layer(pos)),
        layer_payload(world.fluid_layer(pos)),
    ) {
        (Ok(fresh), Ok(fresh_parts), Ok(fresh_fluids)) => {
            *payload = fresh;
            *parts = fresh_parts;
            *fluids = fresh_fluids;
            true
        }
        _ => false,
    }
}

/// Where the `ChunkData` messages are read, their bytes up to date.
pub(crate) trait ChunkBytes {
    /// Whether the server has chunk `pos`.
    fn is_loaded(&self, pos: ChunkPos) -> bool;

    /// Whether the bytes of chunk `pos` can be had this tick by who can wait: they are current,
    /// or there is room for one more encoding.
    fn has_room(&self, pos: ChunkPos) -> bool;

    /// The `ChunkData` of chunk `pos` at its latest revision, encoded first if the chunk changed
    /// since (room or not). `None` if the server does not have the chunk or cannot encode it.
    fn current(&mut self, pos: ChunkPos) -> Option<&WorldToClient>;
}

impl<T: ChunkBytes> ChunkBytes for &mut T {
    fn is_loaded(&self, pos: ChunkPos) -> bool {
        (**self).is_loaded(pos)
    }

    fn has_room(&self, pos: ChunkPos) -> bool {
        (**self).has_room(pos)
    }

    fn current(&mut self, pos: ChunkPos) -> Option<&WorldToClient> {
        (**self).current(pos)
    }
}

/// The server's [`ChunkBytes`]: the cache, brought up to date from the world chunk by chunk.
pub(crate) struct CurrentBytes<'a> {
    messages: &'a mut ChunkMessages,
    stale: &'a mut StaleChunks,
    world: &'a VoxelWorld,
    /// Encodings left this tick for who can wait.
    room: usize,
}

impl<'a> CurrentBytes<'a> {
    /// The bytes one system reads in one tick, [`MAX_ENCODES_PER_TICK`] encodings at most for
    /// what can wait.
    pub(crate) fn new(
        messages: &'a mut ChunkMessages,
        stale: &'a mut StaleChunks,
        world: &'a VoxelWorld,
    ) -> Self {
        Self {
            messages,
            stale,
            world,
            room: MAX_ENCODES_PER_TICK,
        }
    }
}

impl ChunkBytes for CurrentBytes<'_> {
    fn is_loaded(&self, pos: ChunkPos) -> bool {
        self.messages.0.contains_key(&pos)
    }

    fn has_room(&self, pos: ChunkPos) -> bool {
        self.room > 0 || !self.stale.chunks.contains(&pos)
    }

    fn current(&mut self, pos: ChunkPos) -> Option<&WorldToClient> {
        if self.stale.chunks.contains(&pos) {
            if !refresh_cached_payload(self.messages, self.world, pos) {
                // Without a bug, zstd found no memory: nothing else is tried this tick.
                self.room = 0;
                if !std::mem::replace(&mut self.stale.failed, true) {
                    error!(?pos, "a changed chunk could not be encoded");
                }
                return None;
            }
            self.room = self.room.saturating_sub(1);
            self.stale.chunks.remove(&pos);
        }
        self.messages.0.get(&pos)
    }
}

/// Tests of what reads the bytes build a cache already current. Never in the server: there the
/// cache alone does not say which of its bytes are old.
#[cfg(test)]
impl ChunkBytes for &ChunkMessages {
    fn is_loaded(&self, pos: ChunkPos) -> bool {
        self.0.contains_key(&pos)
    }

    fn has_room(&self, _: ChunkPos) -> bool {
        true
    }

    fn current(&mut self, pos: ChunkPos) -> Option<&WorldToClient> {
        self.0.get(&pos)
    }
}

#[cfg(test)]
mod tests;
