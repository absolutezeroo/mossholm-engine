//! Chunks pushed by the server (ADR 0014) into the client's `VoxelWorld` and the meshing
//! queue. The client never asks for a chunk; it stores what it receives, after checking it.

use bevy::prelude::*;
use game_protocol::{ChunkPayload, WorldToClient};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockRegistry, ChunkPos, ChunkStorage, DecodeError, LocalPos};
use lightyear::prelude::MessageReceiver;

use crate::terrain::chunks::ChunkMeshes;
use crate::terrain::meshing;

pub fn plugin(app: &mut App) {
    // Every frame: lightyear drops unread messages in `Last`. Before meshing, so a chunk
    // received this frame is queued this frame.
    app.add_systems(Update, apply_world_messages.before(meshing::run_meshing));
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

/// Applies the server's world messages in order: a valid chunk replaces the client's copy
/// and is queued for meshing with its neighbours; an invalid one is logged and dropped (the
/// area stays unknown: players there freeze, never fall); an unload forgets the chunk.
// ponytail: `revision` is not checked yet; edits and their revisions arrive with step N6.
pub(crate) fn apply_world_messages(
    mut receivers: Query<'_, '_, &mut MessageReceiver<WorldToClient>>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut chunks: ChunkMeshes<'_, '_>,
) {
    let (mut loaded, mut unloaded, mut dropped) = (0_usize, 0_usize, 0_usize);
    for mut receiver in &mut receivers {
        for message in receiver.receive() {
            match message {
                WorldToClient::ChunkData { pos, payload, .. } => {
                    match decode_chunk(pos, &payload, &blocks) {
                        Ok(chunk) => {
                            world.insert_chunk(pos, chunk);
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
                    world.remove_chunk(pos);
                    chunks.unload(pos);
                    unloaded += 1;
                }
            }
        }
    }
    // One line per frame, not per chunk: a faulty server cannot flood the log.
    if dropped > 0 {
        warn!(
            dropped,
            "invalid chunks from the server dropped (details at debug level)"
        );
    }
    if loaded + unloaded > 0 {
        debug!(loaded, unloaded, "world messages applied");
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::EncodedChunk;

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
