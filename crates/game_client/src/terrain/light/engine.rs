//! The light engine as one pure step (ADR 0042 amendment of 2026-12-21): the light of every
//! held chunk and a replica of the blocks it is computed from, changed by [`LightEvent`]s in
//! the main world's order, each batch summed up as a [`LightResult`]. Runs inline in headless
//! tests and on the light thread in the game (`super::worker`).

use std::collections::BTreeSet;
use std::sync::Arc;

use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage,
    chunk::ColumnMask,
    light::{ChunkLight, LightWorld, light_cell},
};

use super::WorldChunks;

/// A write of the main world, as the light needs it.
#[derive(Clone)]
pub enum LightEvent {
    /// A chunk stored, new or replacing one with other blocks: its blocks, its second layer,
    /// its fluid layer (ADR 0047) and its open mask.
    Arrive {
        pos: ChunkPos,
        blocks: Arc<ChunkStorage>,
        seconds: Option<Arc<ChunkStorage>>,
        fluids: Option<Arc<ChunkStorage>>,
        sky: ColumnMask,
    },
    /// A held chunk's open mask changed (the same blocks sent again, or `SkyChanged`).
    SetSky { pos: ChunkPos, sky: ColumnMask },
    /// A cell written (a server change, a prediction, a rollback): its new contents, its
    /// fluid with them (air for none).
    Cell {
        pos: BlockPos,
        cell: Cell,
        fluid: BlockId,
    },
    /// A chunk removed.
    Leave { pos: ChunkPos },
}

/// What a batch of events changed.
#[derive(Clone, Default)]
pub struct LightResult {
    /// The number of the last event the batch covers.
    pub through: u64,
    /// Every chunk whose light changed, with its new light, or `None`: no longer held.
    pub chunks: Vec<(ChunkPos, Option<Arc<ChunkLight>>)>,
    /// The meshes whose sample's light changed.
    pub remesh: BTreeSet<ChunkPos>,
}

/// The light, the blocks it is computed from, and what the current batch changed.
pub struct LightEngine {
    light: LightWorld,
    world: VoxelWorld,
    registry: Arc<BlockRegistry>,
    /// The batch's arrivals and departures: their light is published even when no cell of it
    /// changed (a dark chunk arriving, a chunk leaving).
    arrived: BTreeSet<ChunkPos>,
    departed: BTreeSet<ChunkPos>,
}

impl LightEngine {
    pub fn new(registry: Arc<BlockRegistry>) -> Self {
        Self {
            light: LightWorld::default(),
            world: VoxelWorld::default(),
            registry,
            arrived: BTreeSet::new(),
            departed: BTreeSet::new(),
        }
    }

    /// Applies one write of the main world, in its order.
    pub fn apply(&mut self, event: LightEvent) {
        match event {
            LightEvent::Arrive {
                pos,
                blocks,
                seconds,
                fluids,
                sky,
            } => {
                // A chunk sent again: its old light leaves first, read from its old blocks.
                if self.light.contains(pos) {
                    self.light
                        .leave(pos, &WorldChunks(&self.world), &self.registry);
                }
                match seconds {
                    Some(seconds) => self.world.insert_chunk_with_parts(pos, blocks, seconds),
                    None => self.world.insert_chunk(pos, blocks),
                };
                if let Some(fluids) = fluids {
                    self.world.insert_fluid_layer(pos, fluids);
                }
                self.light
                    .arrive(pos, sky, &WorldChunks(&self.world), &self.registry);
                self.departed.remove(&pos);
                self.arrived.insert(pos);
            }
            LightEvent::SetSky { pos, sky } => {
                self.light
                    .set_sky(pos, sky, &WorldChunks(&self.world), &self.registry);
            }
            LightEvent::Cell { pos, cell, fluid } => {
                // A cell of a chunk not held is never written (the main world refuses it too).
                let Some(old) = self.world.cell(pos) else {
                    return;
                };
                let old_fluid = self.world.fluid(pos).unwrap_or(BlockId::AIR);
                self.world.set_cell(pos, cell);
                self.world.set_fluid(pos, fluid);
                self.light.change(
                    pos,
                    light_cell(&self.registry, old, old_fluid),
                    &WorldChunks(&self.world),
                    &self.registry,
                );
            }
            LightEvent::Leave { pos } => {
                // The light leaves while the blocks are still readable, then the blocks go.
                if self.light.contains(pos) {
                    self.light
                        .leave(pos, &WorldChunks(&self.world), &self.registry);
                }
                self.world.remove_chunk(pos);
                self.arrived.remove(&pos);
                self.departed.insert(pos);
            }
        }
    }

    /// The batch's changes, through event number `through`; the next batch starts empty.
    pub fn finish(&mut self, through: u64) -> LightResult {
        let remesh = self.light.take_changed();
        let arrived = std::mem::take(&mut self.arrived);
        let departed = std::mem::take(&mut self.departed);
        let changed: BTreeSet<ChunkPos> = remesh
            .iter()
            .chain(&arrived)
            .chain(&departed)
            .copied()
            .collect();
        let chunks = changed
            .into_iter()
            .map(|pos| (pos, self.light.shared_chunk(pos).cloned()))
            .collect();
        LightResult {
            through,
            chunks,
            remesh,
        }
    }

    /// The light the engine holds (tests compare it with a direct `LightWorld`).
    #[cfg(test)]
    pub fn light(&self) -> &LightWorld {
        &self.light
    }
}

#[cfg(test)]
mod tests;
