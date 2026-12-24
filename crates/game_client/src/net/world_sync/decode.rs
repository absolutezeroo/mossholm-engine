//! A chunk as received, checked cell by cell before the world holds it.

use bevy::prelude::*;
use game_protocol::ChunkPayload;
use game_voxel::{
    BlockId, BlockRegistry, Cell, ChunkPos, ChunkStorage, DecodeError, FluidLayerError, LocalPos,
    check_fluid_layers,
};

/// A `ChunkData` the client refuses to store.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChunkError {
    #[error("chunk outside the world bounds")]
    OutOfWorld,
    #[error("invalid encoded chunk: {0}")]
    Decode(#[from] DecodeError),
    #[error("block id {} is not in the client's registry", .0.0)]
    UnknownBlock(BlockId),
    /// A cell of the chunk and its second layer make no cell (`BlockRegistry::is_normal_cell`,
    /// step M4).
    #[error("a cell holds two parts that make no cell")]
    InvalidCell,
    /// Its layers break the fluid rules (ADR 0047).
    #[error(transparent)]
    Fluids(#[from] FluidLayerError),
}

/// A chunk as received: its blocks, its second layer when it holds mixed cells, and its fluid
/// layer when a cell holds a fluid (ADR 0047).
#[derive(Debug)]
pub struct ReceivedChunk {
    pub blocks: ChunkStorage,
    pub parts: Option<ChunkStorage>,
    pub fluids: Option<ChunkStorage>,
}

/// [`decode_chunk`] for a chunk and its optional layers, `[parts, fluids]` (step M4, ADR 0036
/// amendment; ADR 0047): all decoded and checked the same way, then every cell with a second
/// part must be a cell in its one form, and the layers must keep the fluid rules
/// (`check_fluid_layers`); a layer of air only is no layer. The cells are walked only when a
/// second layer came (a chunk holding mixed cells: rare), or a fluid one beside blocks some of
/// which hold no fluid.
pub fn decode_cells(
    pos: ChunkPos,
    payload: &ChunkPayload,
    layers: [Option<&ChunkPayload>; 2],
    registry: &BlockRegistry,
) -> Result<ReceivedChunk, ChunkError> {
    let blocks = decode_chunk(pos, payload, registry)?;
    let layer = |payload: Option<&ChunkPayload>| {
        let layer = payload.map(|payload| decode_chunk(pos, payload, registry));
        layer.transpose().map(|layer| {
            layer.filter(|layer| !matches!(layer, ChunkStorage::Uniform(BlockId::AIR)))
        })
    };
    let [parts, fluids] = layers.map(layer);
    let (parts, fluids) = (parts?, fluids?);
    if let Some(parts) = &parts {
        let invalid = LocalPos::all().any(|local| {
            let second = parts.get(local);
            second != BlockId::AIR
                && !registry.is_normal_cell(Cell {
                    first: blocks.get(local),
                    second,
                })
        });
        if invalid {
            return Err(ChunkError::InvalidCell);
        }
    }
    check_fluid_layers(registry, &blocks, parts.as_ref(), fluids.as_ref())?;
    Ok(ReceivedChunk {
        blocks,
        parts,
        fluids,
    })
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
    let known = |block: BlockId| registry.contains(block);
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
