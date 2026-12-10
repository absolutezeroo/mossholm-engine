//! Chunks and block changes pushed by the server (ADR 0014) into the client's `VoxelWorld`
//! and the meshing queue, and the acks that settle the client's predicted edits. The client
//! never asks for a chunk; it stores what it receives, after checking it, and acknowledges
//! how many it received (`ChunkAck`, the server's flow control).

use std::collections::{BTreeSet, HashMap, HashSet};

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ChunkPayload, ClientIntent, EditResult, WorldToClient};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockId, BlockRegistry, ChunkPos, ChunkRevision, ChunkStorage, DecodeError, LocalPos,
};
use lightyear::prelude::{MessageReceiver, MessageSender};

use crate::net::edits::PredictedEdits;
use crate::net::view_distance::GrantedViewDistance;

use crate::terrain::chunks::ChunkMeshes;
use crate::terrain::meshing;

pub fn plugin(app: &mut App) {
    // Every frame: lightyear drops unread messages in `Last`. Before meshing, so a chunk
    // received this frame is queued this frame.
    app.init_resource::<ChunkRevisions>()
        .init_resource::<PredictedEdits>()
        .add_systems(Update, apply_world_messages.before(meshing::run_meshing));
}

/// A `ChunkData` the client refuses to store.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChunkError {
    #[error("chunk outside the world bounds")]
    OutOfWorld,
    #[error("invalid encoded chunk: {0}")]
    Decode(#[from] DecodeError),
    #[error("block id {} is not in the client's registry", .0.0)]
    UnknownBlock(BlockId),
}

/// Checks and decodes the content of chunk `pos`: inside the world, a valid encoding (bounded,
/// `ChunkStorage::decode` validates it), and only blocks `registry` defines.
pub fn decode_chunk(
    pos: ChunkPos,
    payload: &ChunkPayload,
    registry: &BlockRegistry,
) -> Result<ChunkStorage, ChunkError> {
    if !pos.is_in_world() {
        return Err(ChunkError::OutOfWorld);
    }
    let known = |block: BlockId| usize::from(block.0) < registry.len();
    match payload {
        ChunkPayload::Uniform(block) if known(*block) => Ok(ChunkStorage::Uniform(*block)),
        ChunkPayload::Uniform(block) => Err(ChunkError::UnknownBlock(*block)),
        ChunkPayload::Encoded(bytes) => {
            let chunk = ChunkStorage::decode(bytes.as_bytes())?;
            // ponytail: 32³ lookups per chunk on the main thread (~0.1 ms); check the palette
            // instead (needs a game_voxel accessor) if chunk bursts show in frame times.
            match LocalPos::all().map(|l| chunk.get(l)).find(|&b| !known(b)) {
                Some(block) => Err(ChunkError::UnknownBlock(block)),
                None => Ok(chunk),
            }
        }
    }
}

/// The revision of every chunk the client holds, and the chunks known to have missed a
/// change. A `BlockChanged` must carry the held revision + 1: the single ordered `World`
/// channel makes a gap a server bug, never reordering.
#[derive(Resource, Default, Debug)]
pub struct ChunkRevisions {
    held: HashMap<ChunkPos, ChunkRevision>,
    /// Chunks that skipped a revision: their content may be wrong until the server sends them
    /// again. The client never asks for a chunk (INV-18).
    // ponytail: only logged and recorded; nothing resends the chunk yet. ADR 0014 wants a
    // disconnection (reconnect = clean reload); step S2 can resend instead.
    pub stale: HashSet<ChunkPos>,
}

impl ChunkRevisions {
    #[cfg(test)]
    pub fn get(&self, pos: ChunkPos) -> Option<ChunkRevision> {
        self.held.get(&pos).copied()
    }
}

/// What to do with a `BlockChanged` of revision `received` for a chunk held at `held`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RevisionCheck {
    /// `held + 1`: apply.
    Next,
    /// Same or older (`received - held` is 0 or in the upper half of the `u32` circle): ignore.
    Old,
    /// Newer than `held + 1`: changes were missed. Apply it (it is the server's latest block
    /// there) and mark the chunk stale.
    Gap,
}

impl RevisionCheck {
    pub fn of(held: ChunkRevision, received: ChunkRevision) -> Self {
        match received.0.wrapping_sub(held.0) {
            1 => Self::Next,
            d if d == 0 || d > u32::MAX / 2 => Self::Old,
            _ => Self::Gap,
        }
    }
}

/// Applies the server's world messages in order: a valid chunk replaces the client's copy
/// (and the predictions in it) and is queued for meshing with its neighbours; an invalid one
/// is logged and dropped (the area stays unknown: players there freeze, never fall); an
/// unload forgets the chunk. A block change is checked (revision, world bounds, known id)
/// and shown unless a predicted edit covers the cell; an edit ack ends predictions and puts
/// back the server's block where none is left. Edited chunks are remeshed synchronously. A
/// view distance answer becomes the [`GrantedViewDistance`].
///
/// Every `ChunkData` received, valid or not, is acknowledged: one `ChunkAck` per frame with
/// their count, so the server's in-flight window never leaks a slot.
pub(crate) fn apply_world_messages(
    mut receivers: Query<
        '_,
        '_,
        (
            &mut MessageReceiver<WorldToClient>,
            Option<&mut MessageSender<ClientIntent>>,
        ),
    >,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut revisions: ResMut<'_, ChunkRevisions>,
    mut predicted: ResMut<'_, PredictedEdits>,
    mut granted: ResMut<'_, GrantedViewDistance>,
    mut chunks: ChunkMeshes<'_, '_>,
) {
    let (mut loaded, mut unloaded, mut dropped, mut changed) = (0_usize, 0_usize, 0_usize, 0_usize);
    let mut remesh = BTreeSet::new();
    // A plain `&mut`, not the `ResMut` wrapper: lets the borrow checker split its fields.
    let revisions = &mut *revisions;
    for (mut receiver, sender) in &mut receivers {
        let mut received_chunks = 0_usize;
        for message in receiver.receive() {
            if matches!(message, WorldToClient::ChunkData { .. }) {
                received_chunks += 1;
            }
            match message {
                WorldToClient::ChunkData {
                    pos,
                    revision,
                    payload,
                } => match decode_chunk(pos, &payload, &blocks) {
                    Ok(chunk) => {
                        world.insert_chunk(pos, chunk);
                        revisions.held.insert(pos, revision);
                        revisions.stale.remove(&pos);
                        predicted.chunk_replaced(pos);
                        chunks.queue.chunk_loaded(pos);
                        loaded += 1;
                    }
                    Err(error) => {
                        debug!(?pos, %error, "chunk from the server dropped");
                        dropped += 1;
                    }
                },
                WorldToClient::ChunkUnload { pos } => {
                    world.remove_chunk(pos);
                    revisions.held.remove(&pos);
                    revisions.stale.remove(&pos);
                    predicted.chunk_replaced(pos);
                    chunks.unload(pos);
                    unloaded += 1;
                }
                WorldToClient::BlockChanged {
                    pos,
                    block,
                    revision,
                } => {
                    let chunk = pos.chunk();
                    let Some(held) = revisions.held.get_mut(&chunk) else {
                        // Never sent by a correct server: it only sends changes of held chunks.
                        debug!(?pos, "block change in a chunk the client does not hold");
                        dropped += 1;
                        continue;
                    };
                    match RevisionCheck::of(*held, revision) {
                        RevisionCheck::Old => {
                            debug!(?pos, ?revision, ?held, "old block change ignored");
                            continue;
                        }
                        RevisionCheck::Gap => {
                            warn!(
                                ?chunk,
                                ?revision,
                                ?held,
                                "missed chunk revisions: chunk marked stale"
                            );
                            revisions.stale.insert(chunk);
                        }
                        RevisionCheck::Next => {}
                    }
                    *held = revision;
                    if usize::from(block.0) >= blocks.len() {
                        debug!(?pos, ?block, "block change with an unknown id dropped");
                        dropped += 1;
                        continue;
                    }
                    if predicted.server_changed(pos, block) {
                        world.set_block(pos, block);
                        remesh.extend(pos.chunks_to_remesh());
                    }
                    changed += 1;
                }
                WorldToClient::EditAck { seq, result } => {
                    for (pos, block) in predicted.acknowledge(seq, result) {
                        if world.block(pos).is_some_and(|b| b != block) {
                            world.set_block(pos, block);
                            remesh.extend(pos.chunks_to_remesh());
                        }
                    }
                    if let EditResult::Rejected { pos, actual } = result {
                        debug!(seq, ?pos, ?actual, "edit rejected by the server");
                    }
                }
                WorldToClient::ViewDistance { chunks } => {
                    // Its unloads came first (same ordered channel); the fog follows it.
                    granted.set_if_neq(GrantedViewDistance(Some(chunks)));
                    debug!(chunks, "view distance granted by the server");
                }
            }
        }
        if let Some(mut sender) = sender {
            for count in chunk_acks(received_chunks) {
                sender.send::<IntentChannel>(ClientIntent::ChunkAck { count });
            }
        }
    }
    // All of this frame's edited chunks together: one parallel remesh, shown at once.
    chunks.remesh_now(remesh, &world, &blocks);
    // One line per frame, not per message: a faulty server cannot flood the log.
    if dropped > 0 {
        warn!(
            dropped,
            "invalid world messages from the server dropped (details at debug level)"
        );
    }
    if loaded + unloaded + changed > 0 {
        debug!(loaded, unloaded, changed, "world messages applied");
    }
}

/// The `ChunkAck` counts acknowledging `received` chunks: one ack, split only past
/// `u16::MAX` (never with the server's window of at most 256), none for zero.
fn chunk_acks(mut received: usize) -> impl Iterator<Item = u16> {
    std::iter::from_fn(move || {
        let count = u16::try_from(received).unwrap_or(u16::MAX);
        received -= usize::from(count);
        (count > 0).then_some(count)
    })
}

#[cfg(test)]
mod tests {
    use game_protocol::EncodedChunk;

    #[test]
    fn chunk_acks_cover_the_count_once() {
        assert_eq!(chunk_acks(0).count(), 0);
        assert_eq!(chunk_acks(7).collect::<Vec<_>>(), [7]);
        let big: Vec<_> = chunk_acks(usize::from(u16::MAX) * 2 + 3).collect();
        assert_eq!(big, [u16::MAX, u16::MAX, 3]);
    }

    #[test]
    fn revisions_must_follow_each_other() {
        let check =
            |held, received| RevisionCheck::of(ChunkRevision(held), ChunkRevision(received));
        assert_eq!(check(0, 1), RevisionCheck::Next);
        assert_eq!(check(u32::MAX, 0), RevisionCheck::Next, "wraps");
        assert_eq!(check(5, 5), RevisionCheck::Old);
        assert_eq!(check(5, 4), RevisionCheck::Old);
        assert_eq!(
            check(1, u32::MAX),
            RevisionCheck::Old,
            "older across the wrap"
        );
        assert_eq!(check(5, 7), RevisionCheck::Gap);
        assert_eq!(check(u32::MAX, 3), RevisionCheck::Gap);
    }

    use super::*;

    fn registry() -> BlockRegistry {
        crate::content::load_core_registry().expect("core content loads")
    }

    const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

    #[test]
    fn uniform_and_encoded_chunks_decode() {
        let registry = registry();
        let stone = registry.id_of("core:stone").unwrap();
        let uniform = decode_chunk(ORIGIN, &ChunkPayload::Uniform(stone), &registry);
        assert_eq!(uniform, Ok(ChunkStorage::Uniform(stone)));

        let mut chunk = ChunkStorage::default();
        chunk.set(LocalPos::new(1, 2, 3).unwrap(), stone);
        let bytes = EncodedChunk::try_from(chunk.encode()).unwrap();
        let decoded = decode_chunk(ORIGIN, &ChunkPayload::Encoded(bytes), &registry);
        assert_eq!(decoded, Ok(chunk));
    }

    #[test]
    fn invalid_chunks_are_refused() {
        let registry = registry();
        let air = ChunkPayload::Uniform(BlockId::AIR);
        let below = ChunkPos::new(0, -10_000, 0);
        assert_eq!(
            decode_chunk(below, &air, &registry),
            Err(ChunkError::OutOfWorld)
        );

        let garbage = ChunkPayload::Encoded(EncodedChunk::try_from(vec![0xFF; 7]).unwrap());
        assert!(matches!(
            decode_chunk(ORIGIN, &garbage, &registry),
            Err(ChunkError::Decode(_))
        ));

        let unknown = BlockId(u16::try_from(registry.len()).unwrap());
        assert_eq!(
            decode_chunk(ORIGIN, &ChunkPayload::Uniform(unknown), &registry),
            Err(ChunkError::UnknownBlock(unknown))
        );
        let mut chunk = ChunkStorage::default();
        chunk.set(LocalPos::new(31, 31, 31).unwrap(), unknown);
        let bytes = EncodedChunk::try_from(chunk.encode()).unwrap();
        assert_eq!(
            decode_chunk(ORIGIN, &ChunkPayload::Encoded(bytes), &registry),
            Err(ChunkError::UnknownBlock(unknown))
        );
    }
}
