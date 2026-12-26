//! Far tile meshes (ADR 0046): a held tile is meshed on the `AsyncComputeTaskPool`
//! (`game_voxel::mesher::mesh_surface_tile`, then each slice into the terrain's packed vertex by
//! `chunks::to_bevy_mesh`: positions 0 to 32 in samples, the same 12-byte layout and
//! indices as every chunk, so the tiles share the chunks' GPU mesh buffers and culling), at most
//! `FarViewSettings::max_tile_meshes_in_flight` tasks at once, in arrival order (the server's
//! nearest first), one while chunks near the player wait for theirs (`MeshQueue::is_behind`);
//! at most `max_tile_uploads_per_frame` results are put in the scene a frame.
//! A result whose tile was replaced or unloaded meanwhile is dropped (`FarTiles::take_finished`).

use bevy::{prelude::*, tasks::AsyncComputeTaskPool};
use game_profiler::{Measure, Pool};
use game_voxel::{
    SurfaceTile, appearance::BlockAppearances, far::TileKey, mesher::mesh_surface_tile,
};
use game_work::Kind;

use super::tiles::{FarTiles, SliceSpawn, TileMeshes};
use super::{FarMaterial, FarViewSettings};
use crate::terrain::chunks::{Appearances, to_bevy_mesh};
use crate::terrain::culling::GpuCulling;
use crate::terrain::meshing::MeshQueue;
use crate::terrain::places::WorkPlaces;

static MESH_TILE: Measure = Measure::new("far.tile");
/// Bevy's async compute pool, as the tiles use it: other work shares its threads.
static TILE_POOL: Pool = Pool::new("far tiles");

pub fn plugin(app: &mut App) {
    app.init_resource::<WorkPlaces>().add_systems(
        Update,
        run_far_meshing
            .after(crate::terrain::meshing::run_meshing)
            .in_set(crate::schedule::ClientSet::Terrain),
    );
}

/// The meshes of tile `key`: one per vertical slice holding a face, in the terrain's packed
/// vertex (local positions in samples; the slice's entity scales them by the tile's cell).
pub fn build_tile_meshes(tile: &SurfaceTile, key: TileKey, looks: &BlockAppearances) -> TileMeshes {
    let _scope = MESH_TILE.scope();
    mesh_surface_tile(tile, key, looks)
        .into_iter()
        .filter_map(|slice| to_bevy_mesh(slice.mesh, looks).map(|mesh| (slice.slice, mesh)))
        .collect()
}

/// How many tiles are meshed at once, whether chunks near the player wait for their mesh
/// (`chunks_wait`) or not. These go first: a tile covers land that is far, or a hole they are
/// about to fill. Never none, or a long flight would leave the horizon behind.
pub fn tiles_at_once(settings: &FarViewSettings, chunks_wait: bool) -> usize {
    if chunks_wait {
        1
    } else {
        settings.max_tile_meshes_in_flight.max(1)
    }
}

/// Uploads what finished since the last frame, then starts tasks for the tiles waiting.
pub fn run_far_meshing(
    mut tiles: ResMut<'_, FarTiles>,
    settings: Res<'_, FarViewSettings>,
    places: Res<'_, WorkPlaces>,
    appearances: Res<'_, Appearances>,
    chunks: Option<Res<'_, MeshQueue>>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    material: Option<Res<'_, FarMaterial>>,
    culling: Option<Res<'_, GpuCulling>>,
    mut commands: Commands<'_, '_>,
) {
    tiles.collect_finished();
    let spawn = SliceSpawn {
        material: material.as_ref().map(|material| &material.0),
        gpu_culling: culling
            .as_ref()
            .is_some_and(|culling| culling.is_supported()),
    };
    for _ in 0..settings.max_tile_uploads_per_frame.max(1) {
        let Some(done) = tiles.take_finished() else {
            break;
        };
        tiles.show(done, &mut meshes, &mut commands, &spawn);
    }
    let most = tiles_at_once(&settings, chunks.is_some_and(|chunks| chunks.is_behind()));
    let pool = AsyncComputeTaskPool::get();
    while tiles.in_flight() < most {
        let Some((key, revision, tile)) = tiles.next_to_mesh() else {
            break;
        };
        let looks = std::sync::Arc::clone(&appearances.0);
        TILE_POOL.set_threads(pool.thread_num());
        let work = async move { build_tile_meshes(&tile, key, &looks) };
        let work = TILE_POOL.track(work);
        let task = pool.spawn(places.0.run(Kind::FarMeshes, pool.thread_num(), work));
        tiles.start(key, revision, task);
    }
}
