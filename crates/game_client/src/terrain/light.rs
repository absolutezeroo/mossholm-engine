//! The light of the terrain (ADR 0042 and its amendments of 2026-12-20 and 2026-12-21): the
//! client computes each loaded chunk's light from its blocks, on the light thread
//! ([`worker`], [`engine`]), told of every write of `VoxelWorld` by [`LightWorker`]; the frame
//! keeps a read-only mirror of what it published, [`TerrainLight`], read by the meshes
//! ([`TerrainLight::around`]) and the characters. Light is derived, never sent nor saved; only the open
//! sky's masks come from the server.

pub mod engine;
pub mod worker;

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use game_profiler::Measure;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockPos, ChunkPos,
    light::{ChunkCells, ChunkLight, ChunkSource, Light, LightHood, MAX_LIGHT_LEVEL, SKY},
};

use crate::session::LeaveSession;
use crate::terrain::chunks::ChunkMeshes;
use crate::terrain::meshing::Reason;
use crate::terrain::moving::passages::CellWritten;
use crate::terrain::places::WorkPlaces;
use crate::texts::Said;
pub use worker::{LightMode, LightWorker};

/// The light the light thread published for every chunk, shared (each chunk an `Arc`, as the
/// thread made it): what the meshes and the characters read. Written only by
/// [`apply_light_results`]; a chunk whose arrival's light is not published yet is absent.
#[derive(Resource, Default)]
pub struct TerrainLight {
    chunks: HashMap<ChunkPos, Arc<ChunkLight>>,
    /// What `chunks` keeps on the heap ([`ChunkLight::heap_bytes`]).
    bytes: usize,
}

impl TerrainLight {
    /// Chunk `pos`'s light, shared.
    #[must_use]
    pub fn shared_chunk(&self, pos: ChunkPos) -> Option<&Arc<ChunkLight>> {
        self.chunks.get(&pos)
    }

    /// The light of chunk `center` and its 26 neighbours, for its mesh.
    #[must_use]
    pub fn around(&self, center: ChunkPos) -> LightHood {
        LightHood::collect(center, |pos| self.shared_chunk(pos).cloned())
    }

    /// The light of cell `pos`; `None` when its chunk's is not published.
    #[must_use]
    pub fn light(&self, pos: BlockPos) -> Option<Light> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk).map(|light| light.get(local))
    }

    /// Takes the chunks a result published: a new light, or `None` for a chunk gone.
    pub fn publish(&mut self, chunks: Vec<(ChunkPos, Option<Arc<ChunkLight>>)>) {
        for (pos, light) in chunks {
            let old = match light {
                Some(light) => {
                    self.bytes += light.heap_bytes();
                    self.chunks.insert(pos, light)
                }
                None => self.chunks.remove(&pos),
            };
            self.bytes -= old.map_or(0, |old| old.heap_bytes());
        }
    }

    /// The memory the light takes, in bytes: a sum kept, not a walk.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.bytes
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<TerrainLight>()
        .init_resource::<LightWorker>()
        .init_resource::<LightMode>()
        .init_resource::<WorkPlaces>()
        .add_systems(
            Update,
            apply_light_results
                .run_if(resource_exists::<Blocks>)
                .in_set(crate::schedule::ClientSet::Terrain)
                .before(crate::terrain::meshing::run_meshing),
        );
    crate::session::land::reset_with_land::<TerrainLight>(app);
    // Its thread stops with the session (dropped, never joined).
    crate::session::land::reset_with_land::<LightWorker>(app);
}

static PUBLISH: Measure = Measure::new("light.publish");

/// The most cells written that are looked at in a frame.
const MOST_WRITTEN: usize = 16_384;

/// The cells written since the last frame, in order. Filled by `terrain::light` where the world is
/// drawn.
#[derive(Resource, Default, Debug)]
pub struct BlocksWritten(Vec<CellWritten>);

impl BlocksWritten {
    /// More than [`MOST_WRITTEN`] at once is no longer something to see block by block: the rest is left.
    pub fn add(&mut self, written: &[CellWritten]) {
        let room = MOST_WRITTEN.saturating_sub(self.0.len());
        self.0.extend(written.iter().take(room));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn take(&mut self) -> Vec<CellWritten> {
        std::mem::take(&mut self.0)
    }
}

/// `light` as `character.wesl`'s `tag_light` reads it: red, green, blue, then 15 minus the
/// sky, 4 bits each in the low 16 bits (the high ones are the tint's row and the look's, `character::light::mesh_tag`). A light
/// not known (its chunk not held) is the open sky, as a tag of 0.
#[must_use]
pub fn pack_light(light: Option<Light>) -> u32 {
    let Some(light) = light else {
        return 0;
    };
    let level = |value: u8| u32::from(value.min(MAX_LIGHT_LEVEL));
    level(light[0])
        | level(light[1]) << 4
        | level(light[2]) << 8
        | (u32::from(MAX_LIGHT_LEVEL) - level(light[SKY])) << 12
}

/// Once a frame, after the world's writes (`net::world_sync`, `player::control`): hands the
/// frame's light events to the engine and takes what it published, never waiting; a chunk
/// whose arrival's light landed is queued for meshing (with its neighbours), the chunks the
/// local player edited are remeshed together in this frame (no seam), those the server changed
/// are queued together, and the other chunks whose light changed too, their old mesh shown
/// meanwhile. The moving parts of the blocks that changed set off for where their new state holds
/// them (ADR 0059). A dead light thread ends the session.
pub fn apply_light_results(
    mode: Res<'_, LightMode>,
    places: Res<'_, WorkPlaces>,
    blocks: Res<'_, Blocks>,
    (world, written): (Res<'_, VoxelWorld>, Option<ResMut<'_, BlocksWritten>>),
    mut worker: ResMut<'_, LightWorker>,
    mut light: ResMut<'_, TerrainLight>,
    mut chunks: ChunkMeshes<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    let _scope = PUBLISH.scope();
    let landed = match worker.exchange(*mode, &blocks, &places) {
        Ok(landed) => landed,
        Err(error) => {
            error!(%error, "the terrain's light cannot follow its blocks: leaving the session");
            crate::session::notify(&mut commands, Said::text("mossholm.lost.light"));
            commands.trigger(LeaveSession);
            return;
        }
    };
    let mut relit = std::collections::BTreeSet::new();
    for result in landed.results {
        light.publish(result.chunks);
        relit.extend(result.remesh);
    }
    for pos in landed.arrived {
        chunks.queue.chunk_loaded(pos);
    }
    // Before the meshes that show them on their way.
    if chunks.draws() {
        chunks.follow(&landed.written, &blocks);
        if let Some(mut written) = written.filter(|_| !landed.written.is_empty()) {
            written.add(&landed.written);
        }
    }
    chunks.remesh_now(landed.now.iter().copied(), &world, &blocks, &light);
    for pos in relit.difference(&landed.now) {
        chunks.queue.mesh_again(*pos, Reason::Light);
    }
    for (through, together) in landed.changed {
        chunks.queue.blocks_changed(together, through);
    }
    chunks.queue.light_landed(landed.through);
}

/// The client's chunks as the light engine reads them (a chunk at a time, in
/// `game_voxel`): a chunk not loaded is `None`.
pub struct WorldChunks<'a>(pub &'a VoxelWorld);

impl ChunkSource for WorldChunks<'_> {
    fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
        self.0.chunk(pos).map(|blocks| ChunkCells {
            blocks,
            seconds: self.0.second_layer(pos).map(|layer| &**layer),
            fluids: self.0.fluid_layer(pos).map(|layer| &**layer),
        })
    }
}
