//! A stored chunk decoded: its checkpoint, its journal replayed over it, and why one is unreadable.

use game_persistence::{ChunkBlob, DbError, StoredChunk};
use game_protocol::WorldToClient;
use game_voxel::{
    BlockId, BlockRegistry, Cell, ChunkPos, ChunkRevision, ChunkStorage, FluidLayerError, LocalPos,
    check_fluid_layers,
};

use super::{ChunkCells, SavedBlocks};
use crate::world::{ChunkPayloadError, chunk_data_at};

/// Why a saved chunk read from the database cannot be restored (the file is untrusted).
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    /// Its checkpoint's bytes do not decode.
    #[error("undecodable checkpoint: {0}")]
    Undecodable(DbError),
    /// It holds a block id the world's registry does not have.
    #[error("block id {0} is not one of the world's")]
    UnknownBlock(u16),
    /// A cell and its second part make no cell (`BlockRegistry::is_normal_cell`, step M5).
    #[error("a cell holds two parts that make no cell")]
    InvalidCell,
    /// Its layers break the fluid rules (`game_voxel::check_fluid_layers`, ADR 0047).
    #[error(transparent)]
    Fluids(FluidLayerError),
    /// The restored chunk does not become a `ChunkData` payload (a bug).
    #[error("the restored chunk does not encode: {0}")]
    Encode(ChunkPayloadError),
}

/// Why a saved chunk is quarantined: never loaded this run, never generated over.
#[derive(Debug, thiserror::Error)]
pub enum UnreadableChunk {
    /// The database cannot read its rows (`DbError::Corrupt`).
    #[error(transparent)]
    Row(DbError),
    /// Its rows read, but the chunk cannot be restored from them.
    #[error(transparent)]
    Restore(RestoreError),
}

impl UnreadableChunk {
    /// Whether another version of the world's packs may read it: its rows are whole, and what
    /// they hold breaks a rule the packs give (which cells and fluids exist).
    pub(in crate::world) fn may_be_the_content(&self) -> bool {
        matches!(
            self,
            Self::Restore(
                RestoreError::UnknownBlock(_) | RestoreError::InvalidCell | RestoreError::Fluids(_)
            )
        )
    }
}

/// The saved chunk: its checkpoint decoded (bounded, like a network chunk) with its second
/// layer (step M5) and its fluid layer (ADR 0047), its journal rows replayed in order (both parts
/// and the fluid of each), compacted (a layer of air only is no layer), and its `ChunkData` at the revision of the last row (or of
/// the checkpoint). Every block id must be one of the world's and every mixed cell one its
/// registry allows (`saved`; the file is untrusted): checked here, off the tick (a direct
/// chunk is 32,768 reads, and so is a second layer's cell check, only when it has one). A fluid
/// in a cell that no longer holds one (its block's type changed since: a pack's update) is
/// displaced, as a block placed there would; any other broken fluid rule is corruption.
pub(crate) fn restore(
    pos: ChunkPos,
    stored: StoredChunk,
    saved: &SavedBlocks,
) -> Result<(ChunkCells, WorldToClient), RestoreError> {
    let Replayed {
        mut cells,
        revision,
    } = replay(&stored)?;
    let layers = [cells.parts.as_ref(), cells.fluids.as_ref()];
    for storage in std::iter::once(&cells.blocks).chain(layers.into_iter().flatten()) {
        if let Some(block) = unknown_block(storage, saved) {
            return Err(RestoreError::UnknownBlock(block.0));
        }
    }
    if let Some(layer) = &cells.parts {
        let invalid = LocalPos::all().any(|local| {
            let second = layer.get(local);
            second != BlockId::AIR
                && !saved.is_cell(Cell {
                    first: cells.blocks.get(local),
                    second,
                })
        });
        if invalid {
            return Err(RestoreError::InvalidCell);
        }
    }
    if let SavedBlocks::Of { registry, .. } = saved {
        settle_fluids(&mut cells, registry)?;
    }
    let message = chunk_data_at(pos, &cells, revision).map_err(RestoreError::Encode)?;
    Ok((cells, message))
}

/// Checks the fluid rules on `cells` (`check_fluid_layers`), displacing each fluid whose cell
/// cannot hold it.
fn settle_fluids(cells: &mut ChunkCells, registry: &BlockRegistry) -> Result<(), RestoreError> {
    let checked = check_fluid_layers(
        registry,
        &cells.blocks,
        cells.parts.as_ref(),
        cells.fluids.as_ref(),
    );
    match (checked, &cells.fluids) {
        (Ok(()), _) => Ok(()),
        (Err(FluidLayerError::NotHeld), Some(fluids)) => {
            // The check stops at the first cell that breaks a rule: a later one may hold what is
            // no fluid at all.
            let fluid = |local| fluids.get(local) != BlockId::AIR;
            if let Some(bad) = LocalPos::all()
                .filter(|&l| fluid(l))
                .find(|&local| !registry.is(fluids.get(local), game_voxel::BlockFlags::LIQUID))
            {
                bevy::log::debug!(?bad, "a fluid layer holds a block that is no fluid");
                return Err(RestoreError::Fluids(FluidLayerError::NotAFluid));
            }
            let kept = ChunkStorage::from_fn(|local| {
                let cell = Cell {
                    first: cells.blocks.get(local),
                    second: cells
                        .parts
                        .as_ref()
                        .map_or(BlockId::AIR, |parts| parts.get(local)),
                };
                if registry.holds_fluid(cell) {
                    fluids.get(local)
                } else {
                    BlockId::AIR
                }
            });
            cells.fluids = Some(kept).filter(|kept| *kept != ChunkStorage::Uniform(BlockId::AIR));
            Ok(())
        }
        (Err(error), _) => Err(RestoreError::Fluids(error)),
    }
}

/// A saved chunk's layers once its journal is replayed, and the revision of its last row
/// (or of its checkpoint).
pub(crate) struct Replayed {
    pub cells: ChunkCells,
    pub revision: ChunkRevision,
}

/// The saved chunk's checkpoint decoded (bounded, like a network chunk) with its second and
/// fluid layers, its journal rows replayed in order (both parts and the fluid of each), compacted,
/// a layer of air only dropped. Nothing is checked against a registry: [`restore`] does that, and the content
/// removal (`missing_content.rs`) replays the cells it is about to fix.
pub(crate) fn replay(stored: &StoredChunk) -> Result<Replayed, RestoreError> {
    let mut chunk = stored.blob.decode().map_err(RestoreError::Undecodable)?;
    let decode = |layer: &Option<ChunkBlob>| {
        let layer = layer.as_ref().map(ChunkBlob::decode).transpose();
        layer.map_err(RestoreError::Undecodable)
    };
    let mut layers = [decode(&stored.parts)?, decode(&stored.fluids)?];
    let mut revision = stored.revision;
    for edit in &stored.edits {
        chunk.set(edit.local, edit.block);
        for (layer, value) in layers.iter_mut().zip([edit.second, edit.fluid]) {
            if value != BlockId::AIR || layer.is_some() {
                layer
                    .get_or_insert_with(ChunkStorage::default)
                    .set(edit.local, value);
            }
        }
        revision = edit.revision;
    }
    chunk.compact();
    let [parts, fluids] = layers.map(|layer| layer.and_then(compacted));
    Ok(Replayed {
        cells: ChunkCells {
            blocks: chunk,
            parts,
            fluids,
        },
        revision,
    })
}

/// `layer`, one beside a chunk's blocks, compacted; none when it holds nothing but air.
pub(super) fn compacted(mut layer: ChunkStorage) -> Option<ChunkStorage> {
    layer.compact();
    (layer != ChunkStorage::Uniform(BlockId::AIR)).then_some(layer)
}

/// A block id of `storage` that `saved` does not know, read from its palette (or every cell
/// of a direct chunk).
fn unknown_block(storage: &ChunkStorage, saved: &SavedBlocks) -> Option<BlockId> {
    match storage.palette() {
        Some(palette) => palette.iter().copied().find(|&b| !saved.known(b)),
        None => LocalPos::all()
            .map(|l| storage.get(l))
            .find(|&b| !saved.known(b)),
    }
}
