//! Async chunk meshing (ADR 0014): a loaded chunk waits in [`MeshQueue`] until its 26
//! neighbours are loaded, takes them as shared snapshots on the main thread (27 `Arc`s, no
//! copy), then is sampled, meshed and turned into a Bevy `Mesh` on the mesh threads,
//! and uploaded within a per-frame main-thread time budget ([`MeshingSettings`]). Both queues
//! rank chunks by distance to the player with a bonus for those in front of the camera
//! ([`ViewPoint`]). A chunk known to have no visible face ([`known_empty`]: all air, buried
//! opaque, outside the world) needs no task and no neighbour wait. The local player's edits
//! stay synchronous ([`ChunkMeshes::remesh_now`]); what the server changes (fluids, collapses,
//! other players' edits) goes through the queue, the chunks a change shows on together.
//!
//! - `queue`: [`MeshQueue`], the chunks waiting for a mesh, being meshed or waiting for
//!   upload, with its neighbour counters and its ready heap;
//! - `together`: [`Together`], the chunks to show in one frame;
//! - `pacing`: the order ([`ViewPoint`]) and the per-frame budgets of the main thread's
//!   share: uploads ([`UploadPacing`]) and, for `net::world_sync`, arrivals
//!   ([`ArrivalPacing`]);
//! - `threads`: [`MeshThreads`], the pool the chunks are meshed on;
//! - `afar`: [`SeenAfar`], the chunks drawn with the holes of their blocks closed;
//! - `attempts`: [`MESHES`], the way of each mesh, for the profiler.

mod afar;
mod attempts;
mod pacing;
mod queue;
#[cfg(test)]
mod tests;
mod threads;
mod together;

use std::sync::Arc;
use std::time::Instant;

use bevy::prelude::*;
use game_profiler::Measure;
use game_sim::{Blocks, SimPos, VoxelWorld};
use game_voxel::{
    BlockRegistry, ChunkPos,
    light::ChunkCells,
    mesher::{Neighbourhood, mesh_known_empty},
};

pub use afar::{Holes, SeenAfar};
pub use attempts::{Ending, MESHES, Reason, thrown_away};
pub use pacing::{ArrivalPacing, UploadPacing, ViewPoint};
pub use queue::{BuiltMesh, MeshQueue, NextChunk};
pub use threads::{MESH_POOL, MeshThreads};
pub use together::Together;

use super::chunks::{ChunkMeshes, Picture, build_mesh};
use super::places::WorkPlaces;
use crate::player::camera::OrbitCamera;
use crate::player::control::LocalPlayer;

/// Tunables of the chunk mesh pipeline. `Default` is the code default; the `meshing` section
/// of the client's `client.ron` (`crate::settings`) overrides it. Values out of range are
/// still clamped where they are used.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct MeshingSettings {
    /// Threads chunks are meshed on, theirs alone ([`MeshThreads`]); 0: chosen from the
    /// machine's cores. Read when the first chunk is meshed.
    pub mesh_threads: usize,
    /// Works run at once behind the frame at most: these meshes, the light, the far view, and in
    /// single player the server's chunks and far tiles ([`WorkPlaces`], ADR 0089). 0: half of the
    /// machine's threads. As many as there are, or more, is no limit. Read at start-up.
    pub background_places: usize,
    /// Chunks handed to each of those threads at most, the one being meshed included. They are
    /// handed out once a frame, so a thread without enough of them sits idle until the next
    /// one; those handed out keep their order whatever the player does since.
    pub mesh_tasks_per_thread: usize,
    /// Main-thread milliseconds a frame may spend putting finished meshes in the scene (an
    /// asset insert and an entity spawn each, ~0.01 ms in release since the mesh is built in
    /// the task). The loop stops before an upload that a running estimate of one upload's
    /// cost says would overrun it; `client/mesh/upload_ms` reports the time spent.
    pub upload_budget_ms: f32,
    /// Uploads done every frame whatever the time, so streaming never stalls (a dev build, a
    /// slow frame).
    pub min_uploads_per_frame: usize,
    /// Uploads per frame at most, whatever the time left: the budget measures the main thread
    /// only, while each upload also copies its vertex data into the GPU mesh slab in the render
    /// world (up to ~2 MB for a rough chunk). Raised to `min_uploads_per_frame` if lower.
    pub max_uploads_per_frame: usize,
    /// How strongly chunks in front of the camera come first, from 0 (nearest first) to 0.9:
    /// a chunk straight ahead ranks as if `1 - view_bonus` times as far, one at a right angle
    /// or behind at its distance, in between by the cosine of the angle. Applies to starting
    /// mesh tasks and to uploads.
    pub view_bonus: f32,
    /// How far, in degrees, the camera turns before the chunks ready to mesh are ranked
    /// again by [`ViewPoint`] (a heap, re-ranked only then or when the player changes chunk,
    /// never sorted every frame). 0: on any turn.
    pub rerank_degrees: f32,
    /// Main-thread milliseconds a frame may spend applying the world messages received from
    /// the server (chunk decoding and checks, block changes, unloads; `net::world_sync`).
    /// The messages beyond wait in an inbox, in order, for the next frames, and are
    /// acknowledged when applied (the server's window then paces what it sends).
    pub arrival_budget_ms: f32,
    /// World messages applied every frame whatever the time, so the inbox always drains.
    pub min_arrivals_per_frame: usize,
    /// Chunk unloads applied per frame at most (on top of the time budget): an unload is
    /// never urgent (the chunk is beyond the fog), and a chunk crossing unloads hundreds at
    /// view distance 32, whose despawns and GPU frees would land in one frame.
    pub max_unloads_per_frame: usize,
    /// First size, in MiB, of the GPU buffers ("slabs") chunk meshes share
    /// (`terrain::slabs`; read at start-up). Every vertex layout starts one this size.
    pub mesh_slab_min_mib: u32,
    /// Largest slab, in MiB: a full slab is never copied, another one is opened.
    pub mesh_slab_max_mib: u32,
    /// Factor a slab grows by when a mesh does not fit (each growth copies the whole slab
    /// into a new GPU buffer).
    pub mesh_slab_growth: f32,
    /// Shortest time, in ms, between two walks of cave culling (`terrain::sight`) when only
    /// chunks changed: while streaming, a mesh arrives every frame, and walking every reachable
    /// chunk each time cost 4.5 ms of a 10.7 ms frame at view distance 32
    /// (`reports/Performance baseline.md`). The camera entering another chunk walks at once;
    /// a chunk that arrives in between shows until the next walk.
    pub sight_rewalk_ms: u32,
    /// Whether the light changes smoothly over a face and corners are darkened by what stands
    /// beside them (ADR 0042). Off, each face has one light. The chunks drawn are meshed again
    /// when it changes, their old meshes shown meanwhile.
    pub smooth_light: bool,
    /// Whether the player sees through the blocks with holes that are near. Off, the blocks whose
    /// pack says so (`filled_afar`) are closed at every distance.
    pub open_holes: bool,
    /// How many chunks from the player a chunk is drawn with the holes of its blocks closed, for
    /// the blocks whose pack says so (`filled_afar`, `meshing::afar`); 0: nowhere. A chunk that
    /// passes this distance is meshed again, its old mesh shown meanwhile.
    pub fill_holes_from: u32,
    /// Light events (chunks stored, cells written, masks, departures) the light thread may
    /// have waiting before the frame stops applying world messages (`terrain::light`, ADR
    /// 0042 amendment of 2026-12-21): the inbox then waits, unacknowledged, so the server's
    /// window slows its sending; before `min_arrivals_per_frame`. No event is ever dropped.
    pub max_light_backlog: u32,
    /// Memory, in MiB, the world messages waiting to be applied may take; past it the client
    /// leaves the server (`net::world_sync::WorldInbox`).
    pub max_inbox_mib: u32,
    /// Memory, in MiB, the chunks the server sent may take with their light; past it the client
    /// leaves the server (`net::world_sync`).
    pub max_world_mib: u32,
}

/// `mib` MiB in bytes.
fn mib_bytes(mib: u32) -> usize {
    usize::try_from(mib)
        .unwrap_or(usize::MAX)
        .saturating_mul(1024 * 1024)
}

impl MeshingSettings {
    /// [`max_inbox_mib`](Self::max_inbox_mib) in bytes.
    pub fn max_inbox_bytes(&self) -> usize {
        mib_bytes(self.max_inbox_mib)
    }

    /// The size, in MiB, of the blocks of the graphics card's memory the chunk meshes fill.
    pub fn gpu_block_mib(&self) -> u64 {
        super::slabs::block_mib(self)
    }

    /// [`max_world_mib`](Self::max_world_mib) in bytes.
    pub fn max_world_bytes(&self) -> usize {
        mib_bytes(self.max_world_mib)
    }
}

impl Default for MeshingSettings {
    /// 8 chunks a thread: a thread meshes one in about 2 ms in release, so 8 last a frame at
    /// 60 a second. With 2, a flight never meshed more than 2 chunks a thread and a frame,
    /// however many waited; more would only be chosen earlier than it needs to be.
    /// 1 ms and 4 to 32 uploads: about 100 uploads fit in 1 ms in release (P1 measured at most
    /// 0.08 ms for the former fixed 8), so the ceiling decides in release and the floor in a
    /// slow build, where the former fixed count was 8. A chunk straight ahead ranks at half
    /// its distance, so terrain fills the view before the sides and the back. 10° of turn
    /// before re-ranking: under a sector of the server's order (22.5°). 2 ms of world
    /// messages per frame: a window of 32 paletted chunks takes ~1–3 ms to check and store
    /// (`research_notes/Rendering performance/view_distance_scaling.md`, C1–C2), so at most
    /// one extra frame in release, never a burst; at least 8 messages so a slow build drains.
    /// 64 unloads per frame: a crossing's ~620 unloads at view distance 32 over ~10 frames.
    /// Slabs of 8 to 256 MiB growing ×2: the reasoning and the memory cost are in
    /// `terrain::slabs`. Cave culling walks at most every 250 ms while chunks stream in: a
    /// chunk drawn a quarter of a second too long costs nothing visible. Holes closed from 8
    /// chunks on: a block is then under 6 pixels tall on a 1080p screen, and 93 % of a wooded
    /// land's triangles lay farther at view distance 32, half of them leaves. 256 light events
    /// waiting: the server's whole window of chunks (at most 256), so streaming never waits
    /// on the light thread unless it falls a window behind (a chunk full of emitters costs
    /// ~20 ms there). 256 MiB of messages waiting: an honest server has at most 256 chunks
    /// unacknowledged (its window's ceiling), 48 MiB if each had three layers of noise, and the
    /// ~44,000 unloads of a player sent far away at view distance 32 take about 10 MiB.
    /// 4 GiB of chunks: the 116,000 chunks of the farthest view, the whole world high, take
    /// 3.6 GiB if every one of them mixes up to 16 blocks (16 KiB) under a sky light that varies
    /// from cell to cell (16 KiB more); most chunks are of one block and take next to nothing.
    fn default() -> Self {
        Self {
            mesh_threads: 0,
            background_places: 0,
            mesh_tasks_per_thread: 8,
            upload_budget_ms: 1.0,
            min_uploads_per_frame: 4,
            max_uploads_per_frame: 32,
            view_bonus: 0.5,
            rerank_degrees: 10.0,
            arrival_budget_ms: 2.0,
            min_arrivals_per_frame: 8,
            max_unloads_per_frame: 64,
            mesh_slab_min_mib: 8,
            mesh_slab_max_mib: 256,
            mesh_slab_growth: 2.0,
            sight_rewalk_ms: 250,
            smooth_light: true,
            open_holes: true,
            fill_holes_from: 8,
            max_light_backlog: 256,
            max_inbox_mib: 256,
            max_world_mib: 4_096,
        }
    }
}

impl MeshingSettings {
    /// The most chunks being meshed at once.
    pub fn max_in_flight(&self) -> usize {
        MeshThreads::wanted(self).saturating_mul(self.mesh_tasks_per_thread.max(1))
    }

    /// The most chunks the changes of the server are joined into to be shown in one frame
    /// ([`Together`]): what a frame uploads at most.
    pub fn max_shown_together(&self) -> usize {
        self.max_uploads_per_frame.max(self.min_uploads_per_frame)
    }
}

/// Highest [`MeshingSettings::view_bonus`] used: at 1 a chunk straight ahead would rank at
/// distance 0 whatever its real distance.
pub const MAX_VIEW_BONUS: f32 = 0.9;

/// Whether chunk `pos` can be meshed: it and its 26 neighbours are loaded, or outside the
/// world (where blocks read as air). Otherwise border faces and AO would be wrong. 27 lookups:
/// the reference the tests hold [`MeshQueue`]'s counters to (both mesh paths read those,
/// which also wait for the light, ADR 0042 amendment of 2026-12-21).
#[cfg(test)]
pub fn neighbours_ready(world: &VoxelWorld, pos: ChunkPos) -> bool {
    pos.neighbourhood()
        .into_iter()
        .all(|n| !n.is_in_world() || world.chunk(n).is_some())
}

/// Whether chunk `pos` has no visible face, known without meshing it: outside the world (it
/// holds no block), or loaded and [`mesh_known_empty`] (all air, whatever its neighbours; a
/// single opaque block throughout, its 6 face neighbours loaded and the same; or the deep of a
/// fluid). Such a chunk
/// needs no task and no neighbour wait. An edit turns a uniform chunk into a paletted one, so
/// an edited air chunk is meshed again.
pub fn known_empty(world: &VoxelWorld, registry: &BlockRegistry, pos: ChunkPos) -> bool {
    if !pos.is_in_world() {
        return true;
    }
    let cells = |pos: ChunkPos| {
        Some(ChunkCells {
            blocks: world.chunk(pos)?,
            seconds: world.second_layer(pos).map(|layer| &**layer),
            fluids: world.fluid_layer(pos).map(|layer| &**layer),
        })
    };
    cells(pos)
        .is_some_and(|center| mesh_known_empty(center, registry, |face| cells(pos.adjacent(face))))
}

/// The 26 neighbours of `pos` (faces, edges, corners), without `pos`.
fn neighbours(pos: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    pos.neighbourhood().into_iter().filter(move |&n| n != pos)
}

pub fn plugin(app: &mut App) {
    // A new queue at a session's end: its in-flight tasks are dropped (cancelled), so no old
    // mesh reaches the next session's world (ADR 0028).
    crate::session::reset_on_leave::<MeshQueue>(app);
    // Chunks are queued by whatever inserts them (`net::world_sync`).
    app.init_resource::<MeshQueue>()
        .init_resource::<MeshThreads>()
        .init_resource::<MeshingSettings>();
    let places = WorkPlaces::of(app.world().resource::<MeshingSettings>());
    app.insert_resource(places)
        // Not before the handshake installs the registry.
        .add_systems(
            Update,
            run_meshing
                .run_if(resource_exists::<Blocks>)
                .in_set(crate::schedule::ClientSet::Terrain),
        );
}

/// The main thread's two shares: the finished meshes put in the scene, and the ready chunks given
/// to the mesh threads.
static UPLOAD: Measure = Measure::new("mesh.upload");
static HAND_OUT: Measure = Measure::new("mesh.hand_out");

/// Uploads what finished since the last frame, then handles the chunks that are ready.
pub fn run_meshing(
    world: Res<'_, VoxelWorld>,
    light: Res<'_, super::light::TerrainLight>,
    blocks: Res<'_, Blocks>,
    settings: Res<'_, MeshingSettings>,
    places: Res<'_, WorkPlaces>,
    players: Query<'_, '_, &SimPos, With<LocalPlayer>>,
    cameras: Query<'_, '_, &Transform, With<OrbitCamera>>,
    mut registry: Local<'_, Option<Arc<BlockRegistry>>>,
    mut threads: ResMut<'_, MeshThreads>,
    mut chunks: ChunkMeshes<'_, '_>,
    mut smooth_before: Local<'_, Option<bool>>,
) {
    // The simulated position, not the drawn `Transform` (interpolated between the last two
    // ticks, at most one tick behind): what the server streams around, in integers, like
    // F3+G's chunk borders. The two differ only in the frames the player crosses a border.
    let center = players
        .single()
        .map_or(ChunkPos::default(), |pos| pos.0.block().chunk());
    // The orbit camera, or the F4 free camera (the same entity): what the player looks at.
    let forward = cameras
        .single()
        .map_or(Vec3::ZERO, |camera| camera.forward().as_vec3());
    let view = ViewPoint::new(center, forward, settings.view_bonus);

    let upload_scope = UPLOAD.scope();
    chunks.queue.collect_finished();
    let pacing = UploadPacing::new(&settings);
    let uploading = Instant::now();
    let mut uploaded = 0;
    for shown_together in chunks.queue.upload_order(&view) {
        if !pacing.allows(uploaded, uploading.elapsed(), chunks.queue.upload_estimate) {
            break;
        }
        for pos in shown_together {
            let Some(mesh) = chunks.queue.take_finished(pos) else {
                continue;
            };
            let started = Instant::now();
            // A chunk or neighbour unloaded while meshing: drop the result. (A chunk known empty
            // needs no neighbour.)
            let ending = if chunks.queue.neighbours_loaded(pos) || known_empty(&world, &blocks, pos)
            {
                chunks.apply(pos, mesh);
                Ending::Shown
            } else {
                Ending::NeighbourLeft
            };
            chunks.queue.ended(pos, ending);
            chunks.queue.record_upload(started.elapsed());
            uploaded += 1;
        }
    }
    chunks.queue.last_uploads = uploaded;
    chunks.queue.last_upload_time = uploading.elapsed();
    drop(upload_scope);
    let _hand_out = HAND_OUT.scope();

    // The moving parts that got where they went leave their slot (ADR 0059).
    for pos in chunks.moving.settle() {
        chunks.queue.mesh_again(pos, Reason::MovingPart);
    }

    // The chunks the player came near, or left behind, change their look.
    for pos in chunks.afar.look_from(center, &settings) {
        chunks.queue.mesh_again(pos, Reason::Distance);
    }

    // Every mesh there is or is to come was asked for with the other light.
    if smooth_before.replace(settings.smooth_light) == Some(!settings.smooth_light) {
        chunks.mesh_all_again(Reason::Setting);
    }

    // Shared by the tasks; rebuilt only when the registry changes (server snapshot).
    if blocks.is_changed() {
        *registry = None;
    }
    let registry = registry.get_or_insert_with(|| Arc::new(blocks.0.clone()));
    // `cos` of a turn: a float only ranks this client's own queue (nothing simulated).
    let min_cos = settings.rerank_degrees.clamp(0.0, 180.0).to_radians().cos();
    let most = settings.max_shown_together();
    chunks.queue.limit_in_flight(settings.max_in_flight());
    for next in chunks
        .queue
        .take_ready(&world, registry, &view, min_cos, most)
    {
        match next {
            NextChunk::Empty(pos) => {
                let sight = super::sight::sight_of_unmeshed(&world, registry, pos);
                let mesh = BuiltMesh::empty(sight);
                if chunks.queue.waits_for_others(pos) {
                    chunks.queue.hold(pos, mesh);
                } else {
                    chunks.apply(pos, mesh);
                }
            }
            NextChunk::Mesh(pos) => {
                // The 27 chunks are shared, not copied: 27 reference counts on the main
                // thread (an edit meanwhile copies the chunk it changes, `VoxelWorld`). The
                // task samples, meshes and builds the Bevy mesh. Sampling 34³ blocks through
                // `VoxelWorld::block` on the main thread cost up to ~190 ms a frame in a dev
                // build while flying (Chrome trace, `reports/Debug tooling.md`, "First
                // finding").
                let hood = Neighbourhood::collect(pos, |p| world.shared_chunk(p).cloned());
                // The second layers too, shared the same way; usually none.
                let layers = Neighbourhood::collect(pos, |p| world.second_layer(p).cloned());
                // And the fluid layers (ADR 0047).
                let fluids = Neighbourhood::collect(pos, |p| world.fluid_layer(p).cloned());
                // Their light too (ADR 0042), shared the same way.
                let light = light.around(pos);
                let picture = Picture {
                    in_runs: chunks.in_runs(),
                    looks: chunks.look_numbers(),
                    ..Picture::of(pos, &settings, &chunks.drops, &chunks.moving, &chunks.afar)
                };
                let registry = Arc::clone(registry);
                let looks = Arc::clone(&chunks.appearances.0);
                let task = threads.spawn(&settings, &places, async move {
                    build_mesh(
                        &hood.borrowed(),
                        &layers.borrowed(),
                        &fluids.borrowed(),
                        &light,
                        &picture,
                        &registry,
                        &looks,
                    )
                });
                chunks.queue.start(pos, task);
            }
        }
    }
}
