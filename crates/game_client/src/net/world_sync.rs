//! Chunks and block changes pushed by the server (ADR 0014) into the client's `VoxelWorld`
//! and the meshing queue, and the acks that settle the client's predicted edits. The client
//! never asks for a chunk; it stores what it receives, after checking it, and acknowledges
//! how many it applied (`ChunkAck`, the server's flow control).
//!
//! Arrivals are time-boxed (stage 1 of
//! `research_notes/Rendering performance/view_distance_scaling.md`): every message lightyear
//! received this frame goes into the [`WorldInbox`] (lightyear drops what is not read by
//! `Last`), which is applied strictly in order under `MeshingSettings::arrival_budget_ms`
//! (at least `min_arrivals_per_frame` messages a frame); the rest waits for the next frame,
//! so a window of chunks never lands in one frame at a large view distance. Unloads are
//! deferred further: see [`WorldInbox`].

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ChunkPayload, ClientIntent, EditResult, WorldToClient};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkRevision, ChunkStorage, DecodeError, LocalPos,
};
use lightyear::prelude::{MessageReceiver, MessageSender};

use crate::net::edits::PredictedEdits;
use crate::net::view_distance::GrantedViewDistance;

use crate::terrain::chunks::ChunkMeshes;
use crate::terrain::meshing::{self, MeshingSettings};

pub fn plugin(app: &mut App) {
    // Every frame: lightyear drops unread messages in `Last`. Before meshing, so a chunk
    // applied this frame is queued this frame.
    app.init_resource::<ChunkRevisions>()
        .init_resource::<PredictedEdits>()
        .init_resource::<WorldInbox>()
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

/// Checks and decodes the content of chunk `pos`: inside the world, a valid encoding (zstd
/// decompression bounded to `MAX_ENCODED_CHUNK_LEN`, then `ChunkStorage::decode` validates it,
/// both in `ChunkStorage::decode_compressed`), and only blocks `registry` defines. The ids are
/// checked on the palette (at most 256 entries, unused ones included: stricter than the
/// voxels), never on the 32,768 voxels, except for a direct chunk (over 256 distinct blocks).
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
            let chunk = ChunkStorage::decode_compressed(bytes.as_bytes())?;
            let unknown = match chunk.palette() {
                Some(palette) => palette.iter().copied().find(|&b| !known(b)),
                None => LocalPos::all().map(|l| chunk.get(l)).find(|&b| !known(b)),
            };
            match unknown {
                Some(block) => Err(ChunkError::UnknownBlock(block)),
                None => Ok(chunk),
            }
        }
    }
}

/// World messages received and not applied yet, and chunk unloads not done yet.
///
/// Messages are applied strictly in arrival order (the `World` channel is ordered: a
/// `BlockChanged` or an `EditAck` always comes after the chunk it touches), stopping between
/// two messages only. A `ChunkData` is acknowledged when it is applied, valid or not, so
/// every one is acknowledged exactly once whatever the queueing, and the server's in-flight
/// window then also bounds what waits here.
///
/// A `ChunkUnload` only records its chunk in `unloads`; at most
/// `MeshingSettings::max_unloads_per_frame` of them are done per frame (at least
/// `min_arrivals_per_frame`, more while the arrival budget lasts). The rule that keeps this
/// correct: the server unloads only chunks outside its retained cylinder (`R + 2`), beyond
/// the drawn region and the fog, never where the player can see, collide or aim; and a later
/// `ChunkData` of the same chunk (newer, the channel being ordered) cancels its pending
/// unload before it is stored. Until done, the chunk only stays in memory and on screen
/// behind the fog a few frames longer.
#[derive(Resource, Default, Debug)]
pub struct WorldInbox {
    /// Messages in arrival order, with the link (entity) each came from (for its ack).
    queue: VecDeque<(Entity, WorldToClient)>,
    /// Chunks the server unloaded, not removed yet.
    unloads: BTreeSet<ChunkPos>,
}

impl WorldInbox {
    /// Messages waiting to be applied.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Unloads received and not done yet.
    pub fn pending_unloads(&self) -> usize {
        self.unloads.len()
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

/// How much of the inbox a frame applies: while the time spent is under the budget, and at
/// least `min` messages, whatever the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrivalPacing {
    budget: Duration,
    min: usize,
    max_unloads: usize,
}

impl ArrivalPacing {
    pub fn new(settings: &MeshingSettings) -> Self {
        // A negative, NaN or huge budget is refused by `try_from_secs_f32`: no time budget,
        // the floor alone.
        let budget = Duration::try_from_secs_f32(settings.arrival_budget_ms / 1000.0)
            .unwrap_or(Duration::ZERO);
        let min = settings.min_arrivals_per_frame.max(1);
        Self {
            budget,
            min,
            max_unloads: settings.max_unloads_per_frame.max(min),
        }
    }

    /// Whether one more message may be applied after `done` that took `spent`.
    pub fn allows(&self, done: usize, spent: Duration) -> bool {
        done < self.min || spent < self.budget
    }

    /// Whether one more pending unload may be done after `done` this frame, `spent` into it.
    pub fn allows_unload(&self, done: usize, spent: Duration) -> bool {
        done < self.max_unloads && (done < self.min || spent < self.budget)
    }
}

/// Applies the server's world messages in order, under the frame's arrival budget (the rest
/// waits in the [`WorldInbox`]): a valid chunk replaces the client's copy (and the
/// predictions in it), cancels a pending unload of it and is queued for meshing with its
/// neighbours; an invalid one is logged and dropped (the area stays unknown: players there
/// freeze, never fall); an unload is recorded, then done a few per frame. A block change is
/// checked (revision, world bounds, known id) and shown unless a predicted edit covers the
/// cell; an edit ack ends predictions and puts back the server's block where none is left.
/// Edited chunks are remeshed synchronously. A view distance answer becomes the
/// [`GrantedViewDistance`].
///
/// Every `ChunkData` applied, valid or not, is acknowledged: one `ChunkAck` per link and
/// frame with their count, so the server's in-flight window never leaks a slot.
pub(crate) fn apply_world_messages(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<WorldToClient>,
            Option<&mut MessageSender<ClientIntent>>,
        ),
    >,
    mut inbox: ResMut<'_, WorldInbox>,
    settings: Res<'_, MeshingSettings>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut revisions: ResMut<'_, ChunkRevisions>,
    mut predicted: ResMut<'_, PredictedEdits>,
    mut granted: ResMut<'_, GrantedViewDistance>,
    mut chunks: ChunkMeshes<'_, '_>,
) {
    for (link, mut receiver, _) in &mut links {
        inbox
            .queue
            .extend(receiver.receive().map(|message| (link, message)));
    }
    let (mut loaded, mut unloaded, mut dropped, mut changed) = (0_usize, 0_usize, 0_usize, 0_usize);
    let mut remesh = BTreeSet::new();
    // Chunks applied per link: few links (one), a `Vec` is enough.
    let mut acks: Vec<(Entity, usize)> = Vec::new();
    // Plain `&mut`s, not the `ResMut` wrappers: lets the borrow checker split their fields.
    let revisions = &mut *revisions;
    let inbox = &mut *inbox;
    let pacing = ArrivalPacing::new(&settings);
    let started = Instant::now();
    let mut applied = 0;
    while pacing.allows(applied, started.elapsed()) {
        let Some((link, message)) = inbox.queue.pop_front() else {
            break;
        };
        applied += 1;
        match message {
            WorldToClient::ChunkData {
                pos,
                revision,
                payload,
            } => {
                match acks.iter_mut().find(|(l, _)| *l == link) {
                    Some((_, count)) => *count += 1,
                    None => acks.push((link, 1)),
                }
                // Newer than any unload of it received before (ordered channel).
                inbox.unloads.remove(&pos);
                match decode_chunk(pos, &payload, &blocks) {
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
                }
            }
            WorldToClient::ChunkUnload { pos } => {
                inbox.unloads.insert(pos);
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
                    // The chunk changed on the server and we cannot show how: stale, like a
                    // gap (INV-16: an id outside the registry is never written).
                    debug!(
                        ?pos,
                        ?block,
                        "block change with an unknown id dropped: chunk stale"
                    );
                    revisions.stale.insert(chunk);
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
                let result = match trusted_ack(result, blocks.len()) {
                    Ok(result) => result,
                    Err(pos) => {
                        debug!(seq, ?pos, "edit refusal with an unknown block: chunk stale");
                        revisions.stale.insert(pos.chunk());
                        dropped += 1;
                        // Ends the prediction without adopting the unknown block.
                        EditResult::Accepted
                    }
                };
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
    // The deferred unloads: a few per frame, in `ChunkPos` order.
    while pacing.allows_unload(unloaded, started.elapsed()) {
        let Some(pos) = inbox.unloads.pop_first() else {
            break;
        };
        world.remove_chunk(pos);
        revisions.held.remove(&pos);
        revisions.stale.remove(&pos);
        predicted.chunk_replaced(pos);
        chunks.unload(pos);
        unloaded += 1;
    }
    for (link, count) in acks {
        if let Ok((_, _, Some(mut sender))) = links.get_mut(link) {
            for count in chunk_acks(count) {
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
        debug!(
            loaded,
            unloaded,
            changed,
            waiting = inbox.queue.len(),
            pending_unloads = inbox.unloads.len(),
            "world messages applied"
        );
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
/// An edit ack as the client may use it: a refusal's `actual` block must be in the registry of
/// `block_count` ids (INV-16, as every block the server sends); else `Err` with its cell, and
/// the caller ends the prediction without writing that block.
fn trusted_ack(result: EditResult, block_count: usize) -> Result<EditResult, BlockPos> {
    match result {
        EditResult::Rejected { pos, actual } if usize::from(actual.0) >= block_count => Err(pos),
        result => Ok(result),
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::EncodedChunk;

    #[test]
    fn a_refusal_with_an_unknown_block_is_not_trusted() {
        let pos = BlockPos::new(1, 2, 3);
        let known = EditResult::Rejected {
            pos,
            actual: BlockId(4),
        };
        assert_eq!(trusted_ack(known, 5), Ok(known));
        assert_eq!(
            trusted_ack(EditResult::Accepted, 0),
            Ok(EditResult::Accepted)
        );
        let unknown = EditResult::Rejected {
            pos,
            actual: BlockId(5),
        };
        assert_eq!(trusted_ack(unknown, 5), Err(pos));
    }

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
        let bytes = EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap();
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
        let bytes = EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap();
        assert_eq!(
            decode_chunk(ORIGIN, &ChunkPayload::Encoded(bytes), &registry),
            Err(ChunkError::UnknownBlock(unknown))
        );
    }

    /// A direct chunk has no palette to check: its voxels are read, and one unknown id is
    /// enough to refuse it.
    #[test]
    fn direct_chunks_are_checked_voxel_by_voxel() {
        let registry = registry();
        let unknown = BlockId(u16::try_from(registry.len()).unwrap());
        let voxels = vec![BlockId::AIR; game_voxel::CHUNK_VOLUME].into_boxed_slice();
        let mut chunk = ChunkStorage::Direct(voxels.try_into().unwrap());
        assert!(chunk.palette().is_none());
        let encoded = |chunk: &ChunkStorage| {
            ChunkPayload::Encoded(
                EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap(),
            )
        };
        assert!(decode_chunk(ORIGIN, &encoded(&chunk), &registry).is_ok());
        chunk.set(LocalPos::new(31, 31, 31).unwrap(), unknown);
        assert_eq!(
            decode_chunk(ORIGIN, &encoded(&chunk), &registry),
            Err(ChunkError::UnknownBlock(unknown))
        );
    }
    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// The floor goes through whatever the time, then the budget decides; unloads also stop
    /// at their own ceiling, never below the floor.
    #[test]
    fn arrival_pacing_keeps_the_floor_the_budget_and_the_unload_ceiling() {
        let pacing = ArrivalPacing::new(&MeshingSettings {
            arrival_budget_ms: 2.0,
            min_arrivals_per_frame: 3,
            max_unloads_per_frame: 5,
            ..MeshingSettings::default()
        });
        assert!(pacing.allows(2, ms(50)), "floor");
        assert!(!pacing.allows(3, ms(2)), "budget spent");
        assert!(pacing.allows(100, ms(1)), "budget left");
        assert!(pacing.allows_unload(2, ms(50)), "floor");
        assert!(pacing.allows_unload(4, ms(1)));
        assert!(!pacing.allows_unload(5, ms(0)), "ceiling");
        assert!(!pacing.allows_unload(3, ms(2)), "budget spent");
        // Bad settings: no time budget, the floor alone (at least one message a frame).
        let bad = ArrivalPacing::new(&MeshingSettings {
            arrival_budget_ms: f32::NAN,
            min_arrivals_per_frame: 0,
            max_unloads_per_frame: 0,
            ..MeshingSettings::default()
        });
        assert!(bad.allows(0, ms(9)));
        assert!(!bad.allows(1, Duration::ZERO));
        assert!(bad.allows_unload(0, ms(9)));
        assert!(!bad.allows_unload(1, Duration::ZERO));
    }
}
