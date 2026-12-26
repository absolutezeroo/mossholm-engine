//! What an edit does to the surface (ADR 0046 "Updates"), pure over the loaded world: the
//! block columns a frame changed, and the new top of each, found in the loaded chunks.
//!
//! A block column's top is its highest block seen from afar (`game_voxel::far::is_seen_from_afar`: a
//! fluid, or what stops a body), as in a generated tile. It is read from the loaded
//! chunks of its chunk column, from the highest loaded layer down, and trusted only where no
//! layer above the chunk read that is not loaded blocks that column (`ServerSky::hidden_above`:
//! the stored and predicted ones): a dig under a mountain whose top is not loaded never
//! records the cave's floor as the surface. A column with nothing found is left alone.
//!
//! A frame's change below an unchanged top changes nothing: when the top found lies above the
//! highest cell the frame changed in that column, every cell above that cell is as it was, so
//! the top was the same before (digging underground costs no surface row, no tile rebuild).

use std::collections::BTreeMap;

use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, LocalPos, Top, WORLD_MAX_Y,
    WORLD_MIN_Y, far::is_seen_from_afar,
};

use crate::world::ServerSky;

/// The block columns `cells` touch, each with the highest cell changed in it.
pub(crate) fn changed_columns(
    cells: impl IntoIterator<Item = BlockPos>,
) -> BTreeMap<(i32, i32), i32> {
    let mut columns: BTreeMap<(i32, i32), i32> = BTreeMap::new();
    for pos in cells {
        columns
            .entry((pos.x, pos.z))
            .and_modify(|highest| *highest = (*highest).max(pos.y))
            .or_insert(pos.y);
    }
    columns
}

/// The top of block column `(x, z)` in `world`: its highest block seen from afar, or the fluid
/// there, searched in the loaded chunks of its chunk column from the highest down; `None` when nothing is
/// found, or when a layer above the chunk read that is not loaded may block the column (`sky`:
/// the top is unknown). A loaded one never does: what stops the sky there without being seen
/// from afar was passed on the way down. At most one lookup per layer, and one column of 32 cells per
/// loaded chunk not all air.
pub(crate) fn column_top(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    sky: &ServerSky,
    x: i32,
    z: i32,
) -> Option<Top> {
    let (chunk, local) = BlockPos::new(x, 0, z).split();
    let (lx, lz) = (local.x(), local.z());
    let layers = WORLD_MIN_Y.div_euclid(CHUNK_SIZE)..WORLD_MAX_Y.div_euclid(CHUNK_SIZE);
    for layer in layers.rev() {
        let pos = ChunkPos::new(chunk.x, layer, chunk.z);
        let Some(blocks) = world.chunk(pos) else {
            continue;
        };
        if sky.hidden_above(world, pos, lx, lz) {
            return None;
        }
        let fluids = world.fluid_layer(pos);
        if fluids.is_none()
            && blocks.palette().is_some_and(|palette| {
                palette
                    .iter()
                    .all(|&block| !is_seen_from_afar(registry, block))
            })
        {
            continue;
        }
        // A chunk side is 32: the cast is exact.
        for y in (0..CHUNK_SIZE as u16).rev() {
            let Some(at) = LocalPos::new(lx, y, lz) else {
                continue;
            };
            // A block standing in a fluid is under its surface (ADR 0047), as in a generated tile.
            let block = match fluids.map_or(BlockId::AIR, |layer| layer.get(at)) {
                BlockId::AIR => blocks.get(at),
                fluid => fluid,
            };
            if is_seen_from_afar(registry, block) {
                let height = i16::try_from(pos.block(at).y).ok()?;
                return Some(Top { height, block });
            }
        }
    }
    None
}

/// The chunk column of block column `(x, z)` and the column's index in it (`x + 32 z`, as a
/// stored surface row keys it).
pub(crate) fn column_index(x: i32, z: i32) -> ((i32, i32), u16) {
    let (chunk, local) = BlockPos::new(x, 0, z).split();
    // Both below 32: the index is below 1,024.
    (
        (chunk.x, chunk.z),
        local.x() + local.z() * CHUNK_SIZE as u16,
    )
}

#[cfg(test)]
mod tests;
