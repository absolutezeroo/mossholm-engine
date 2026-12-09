//! Async chunk meshing (ADR 0014): a loaded chunk waits in [`MeshQueue`] until its 26
//! neighbours are loaded, takes them as shared snapshots on the main thread (27 `Arc`s, no
//! copy), then is sampled, meshed and turned into a Bevy `Mesh` on the `AsyncComputeTaskPool`,
//! and uploaded within a per-frame main-thread time budget ([`MeshingSettings`]). Both queues
//! rank chunks by distance to the player with a bonus for those in front of the camera
//! ([`ViewPoint`]). A chunk known to have no visible face ([`known_empty`]: all air, buried
//! opaque, outside the world) needs no task and no neighbour wait. Edits stay synchronous
//! ([`ChunkMeshes::remesh_now`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockPos, BlockRegistry, ChunkPos, LocalPos, Neighbourhood, mesh_known_empty};

use super::chunks::{ChunkMeshes, build_mesh};
use crate::player::camera::OrbitCamera;
use crate::player::control::LocalPlayer;

/// Tunables of the chunk mesh pipeline. `Default` is the documented value set until the
/// client `settings.ron` loads it (step C5 of `docs/specs/0020-configuration.md`); values out
/// of range are clamped where they are used.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct MeshingSettings {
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
}

impl Default for MeshingSettings {
    /// 1 ms and 4 to 32 uploads: about 100 uploads fit in 1 ms in release (P1 measured at most
    /// 0.08 ms for the former fixed 8), so the ceiling decides in release and the floor in a
    /// slow build, where the former fixed count was 8. A chunk straight ahead ranks at half
    /// its distance, so terrain fills the view before the sides and the back.
    fn default() -> Self {
        Self {
            upload_budget_ms: 1.0,
            min_uploads_per_frame: 4,
            max_uploads_per_frame: 32,
            view_bonus: 0.5,
        }
    }
}

/// Highest [`MeshingSettings::view_bonus`] used: at 1 a chunk straight ahead would rank at
/// distance 0 whatever its real distance.
const MAX_VIEW_BONUS: f32 = 0.9;

/// Where meshing work is ranked from: the player's chunk (the server streams around the
/// player, INV-18) and the camera's forward direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewPoint {
    pub center: ChunkPos,
    /// A unit vector, or zero for no direction preference (no camera, headless).
    pub forward: Vec3,
    /// [`MeshingSettings::view_bonus`], clamped to `0..=MAX_VIEW_BONUS`.
    pub bonus: f32,
}

impl ViewPoint {
    #[cfg(test)]
    /// Nearest first, no direction preference.
    pub fn nearest(center: ChunkPos) -> Self {
        Self {
            center,
            forward: Vec3::ZERO,
            bonus: 0.0,
        }
    }

    pub fn new(center: ChunkPos, forward: Vec3, bonus: f32) -> Self {
        Self {
            center,
            forward: forward.normalize_or_zero(),
            // Not `clamp`, which keeps a NaN: a NaN or negative bonus is no bonus.
            bonus: if bonus > 0.0 {
                bonus.min(MAX_VIEW_BONUS)
            } else {
                0.0
            },
        }
    }

    /// Sort key of chunk `pos`, lowest first: the squared distance scaled by
    /// `(1 - bonus × cos)²` for a chunk in front (`cos` of the angle between the camera's
    /// forward and the direction to the chunk, 0 at a right angle or behind), in 1/256 of a
    /// chunk², then the squared distance, then the position. A total order on positions, so
    /// ties never depend on a map's iteration order. The float part only decides between
    /// chunks of this client's own queue (nothing simulated or sent depends on it).
    pub fn rank(&self, pos: ChunkPos) -> (u64, i64, ChunkPos) {
        let squared = distance_sq(pos, self.center);
        let d = |a: i32, b: i32| (i64::from(a) - i64::from(b)) as f32;
        let offset = Vec3::new(
            d(pos.x, self.center.x),
            d(pos.y, self.center.y),
            d(pos.z, self.center.z),
        );
        let facing = offset.normalize_or_zero().dot(self.forward).max(0.0);
        let scale = f64::from(1.0 - self.bonus * facing);
        // Non-negative and finite (squared distances stay far below 2^53 in the world bounds);
        // `as` saturates anyway.
        let ranked = (squared as f64 * scale * scale * 256.0).round() as u64;
        (ranked, squared, pos)
    }
}

/// How many finished meshes a frame uploads: while the time spent plus the estimated cost of
/// one more upload fits the budget, never fewer than the floor nor more than the ceiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadPacing {
    budget: Duration,
    min: usize,
    max: usize,
}

impl UploadPacing {
    pub fn new(settings: &MeshingSettings) -> Self {
        // A negative, NaN or huge budget is refused by `try_from_secs_f32`: no time budget,
        // the floor alone.
        let budget = Duration::try_from_secs_f32(settings.upload_budget_ms / 1000.0)
            .unwrap_or(Duration::ZERO);
        let min = settings.min_uploads_per_frame;
        Self {
            budget,
            min,
            max: settings.max_uploads_per_frame.max(min),
        }
    }

    /// Whether one more upload may start after `done` uploads that took `spent` this frame,
    /// one upload being expected to take `estimate`.
    pub fn allows(&self, done: usize, spent: Duration, estimate: Duration) -> bool {
        // Strictly below: a zero budget (bad setting) leaves the floor alone, even when the
        // first uploads of the session measure as zero.
        done < self.min || (done < self.max && spent + estimate < self.budget)
    }
}

/// Running estimate of one upload's main-thread cost: an exponential moving average that
/// gives each new sample 1/8 of the weight, so one slow upload does not halve the next frame.
pub fn next_upload_estimate(estimate: Duration, sample: Duration) -> Duration {
    (estimate * 7 + sample) / 8
}

/// A chunk's Bevy mesh, built off the main thread; `None` when the chunk has no visible face.
pub type BuiltMesh = Option<Mesh>;

/// Chunks waiting for a mesh, being meshed, or meshed and waiting for upload.
///
/// A chunk has at most one live result: starting a new task for it, or remeshing it
/// synchronously, drops the older task (dropping a `Task` cancels it, async-task 4.8) and
/// the older finished mesh. So a result sampled before a change is never shown.
#[derive(Resource)]
pub struct MeshQueue {
    pending: BTreeSet<ChunkPos>,
    in_flight: HashMap<ChunkPos, Task<BuiltMesh>>,
    finished: HashMap<ChunkPos, BuiltMesh>,
    max_in_flight: usize,
    /// Meshes taken for upload in the last frame (`run_meshing`), for the debug graphs.
    last_uploads: usize,
    /// Main-thread time of the last frame's uploads (`ChunkMeshes::apply`), for diagnostics.
    last_upload_time: Duration,
    /// Running estimate of one upload's main-thread cost ([`next_upload_estimate`]).
    upload_estimate: Duration,
    /// Chunks found [`known_empty`] since the start, async or edit path: no task, no mesh.
    skipped: u64,
}

impl Default for MeshQueue {
    /// Two tasks per `AsyncComputeTaskPool` thread: one running and one queued behind it, so a
    /// thread that finishes between two frames does not idle until `run_meshing` refills it.
    /// More would only queue tasks that a newer change of their chunk may cancel anyway. The
    /// pool is the client's own since the server generates on a pool of its own (step P2,
    /// `generation_threads`); `TaskPoolPlugin` sizes it (Bevy's default: a quarter of the
    /// logical cores, 1 to 4 threads). One thread if the pool does not exist yet.
    fn default() -> Self {
        let threads = AsyncComputeTaskPool::try_get().map_or(1, |pool| pool.thread_num());
        Self::with_max_in_flight(2 * threads.max(1))
    }
}

/// What [`MeshQueue::take_ready`] hands out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NextChunk {
    /// Known to have no visible face: remove its mesh, no task.
    Empty(ChunkPos),
    /// Its 26 neighbours are loaded and a task slot is free: mesh it.
    Mesh(ChunkPos),
}

impl MeshQueue {
    pub fn with_max_in_flight(max_in_flight: usize) -> Self {
        Self {
            pending: BTreeSet::new(),
            in_flight: HashMap::new(),
            finished: HashMap::new(),
            max_in_flight,
            last_uploads: 0,
            last_upload_time: Duration::ZERO,
            upload_estimate: Duration::ZERO,
            skipped: 0,
        }
    }

    /// Chunk `pos` was loaded or replaced: it and its 26 neighbours (whose border it is)
    /// need a mesh, and their older async work is stale. Call it from whatever inserts
    /// chunks into `VoxelWorld`.
    pub fn chunk_loaded(&mut self, pos: ChunkPos) {
        for n in neighbourhood(pos) {
            self.in_flight.remove(&n);
            self.finished.remove(&n);
            self.pending.insert(n);
        }
    }

    /// Chunk `pos` was unloaded: forget its pending, running and finished work. Neighbours
    /// waiting for it leave the queue on their own (`take_ready`).
    pub fn chunk_unloaded(&mut self, pos: ChunkPos) {
        self.meshed_now(pos);
    }

    /// `pos` was just meshed synchronously: any older async work on it is stale.
    pub fn meshed_now(&mut self, pos: ChunkPos) {
        self.pending.remove(&pos);
        self.in_flight.remove(&pos);
        self.finished.remove(&pos);
    }

    /// Takes the pending chunks that can be handled now, first by [`ViewPoint::rank`]
    /// (nearest, with a bonus in front of the camera): a chunk [`known_empty`] whatever its
    /// neighbours and without a task slot, a chunk whose 26 neighbours are loaded while a task
    /// slot is free. Stops at the first chunk that is ready but finds no free slot: the
    /// lower-ranked ones wait for the next frame. A chunk with a missing neighbour leaves the
    /// queue: [`Self::chunk_loaded`] of that neighbour brings it back, so the outer ring of the
    /// loaded area is never meshed.
    pub fn take_ready(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        view: &ViewPoint,
    ) -> Vec<NextChunk> {
        // ponytail: sorts every pending chunk once a frame; a heap rebuilt when the player
        // changes chunk if the queue grows to thousands.
        let mut order: Vec<ChunkPos> = self.pending.iter().copied().collect();
        // Cached: the rank (a normalisation and a dot product) is computed once per chunk.
        order.sort_by_cached_key(|&pos| view.rank(pos));
        let mut free = self.max_in_flight.saturating_sub(self.in_flight.len());
        let mut ready = Vec::new();
        for pos in order {
            if known_empty(world, registry, pos) {
                self.skipped += 1;
                ready.push(NextChunk::Empty(pos));
            } else if !neighbours_ready(world, pos) {
                // Dropped: the missing neighbour's `chunk_loaded` queues it again.
            } else if free > 0 {
                free -= 1;
                ready.push(NextChunk::Mesh(pos));
            } else {
                break;
            }
            self.pending.remove(&pos);
        }
        ready
    }

    /// Tracks the meshing task of `pos`, replacing (cancelling) older work on it.
    pub fn start(&mut self, pos: ChunkPos, task: Task<BuiltMesh>) {
        self.finished.remove(&pos);
        self.in_flight.insert(pos, task);
    }

    /// Moves completed tasks to the upload list, without waiting for the others.
    pub fn collect_finished(&mut self) {
        let finished = &mut self.finished;
        self.in_flight.retain(|&pos, task| match check_ready(task) {
            Some(mesh) => {
                finished.insert(pos, mesh);
                false
            }
            None => true,
        });
    }

    /// The finished meshes in upload order, first by [`ViewPoint::rank`]. `run_meshing` takes
    /// them one by one ([`Self::take_finished`]) while its [`UploadPacing`] allows.
    pub fn upload_order(&self, view: &ViewPoint) -> Vec<ChunkPos> {
        let mut ready: Vec<ChunkPos> = self.finished.keys().copied().collect();
        ready.sort_by_cached_key(|&pos| view.rank(pos));
        ready
    }

    /// The finished mesh of `pos`, if any, removed from the queue.
    pub fn take_finished(&mut self, pos: ChunkPos) -> Option<BuiltMesh> {
        self.finished.remove(&pos)
    }

    /// Records one upload's main-thread time in the running estimate.
    fn record_upload(&mut self, sample: Duration) {
        self.upload_estimate = next_upload_estimate(self.upload_estimate, sample);
    }

    /// A chunk of the edit path was found [`known_empty`] (`ChunkMeshes::remesh_now`).
    pub(crate) fn count_skipped(&mut self) {
        self.skipped += 1;
    }

    /// Meshes taken for upload in the last frame.
    pub fn last_uploads(&self) -> usize {
        self.last_uploads
    }

    /// Main-thread time `run_meshing` spent uploading in the last frame.
    pub fn last_upload_time(&self) -> Duration {
        self.last_upload_time
    }

    /// Chunks found [`known_empty`] since the start: no task, no mesh.
    pub fn skipped(&self) -> u64 {
        self.skipped
    }

    /// Chunks (pending, being meshed, meshed and waiting for upload), for the debug overlay.
    pub fn counts(&self) -> (usize, usize, usize) {
        (
            self.pending.len(),
            self.in_flight.len(),
            self.finished.len(),
        )
    }

    /// Nothing pending, meshing or waiting for upload.
    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.pending.is_empty() && self.in_flight.is_empty() && self.finished.is_empty()
    }
}

/// Whether chunk `pos` can be meshed: it and its 26 neighbours are loaded, or outside the
/// world (where blocks read as air). Otherwise border faces and AO would be wrong.
pub fn neighbours_ready(world: &VoxelWorld, pos: ChunkPos) -> bool {
    neighbourhood(pos)
        .all(|n| !n.is_in_world() || world.block(n.block(LocalPos::default())).is_some())
}

/// Whether chunk `pos` has no visible face, known without meshing it: outside the world (it
/// holds no block), or loaded and [`mesh_known_empty`] (all air, whatever its neighbours; or a
/// single opaque block throughout, its 6 face neighbours loaded and the same). Such a chunk
/// needs no task and no neighbour wait. An edit turns a uniform chunk into a paletted one, so
/// an edited air chunk is meshed again.
pub fn known_empty(world: &VoxelWorld, registry: &BlockRegistry, pos: ChunkPos) -> bool {
    if !pos.is_in_world() {
        return true;
    }
    world.chunk(pos).is_some_and(|chunk| {
        mesh_known_empty(chunk, registry, |face| {
            let [dx, dy, dz] = face.offset();
            world.chunk(ChunkPos::new(pos.x + dx, pos.y + dy, pos.z + dz))
        })
    })
}

/// `pos` and its 26 neighbours (faces, edges, corners).
fn neighbourhood(pos: ChunkPos) -> impl Iterator<Item = ChunkPos> {
    (-1..=1).flat_map(move |dy| {
        (-1..=1).flat_map(move |dz| {
            (-1..=1).map(move |dx| ChunkPos::new(pos.x + dx, pos.y + dy, pos.z + dz))
        })
    })
}

fn distance_sq(a: ChunkPos, b: ChunkPos) -> i64 {
    let d = |a: i32, b: i32| i64::from(a) - i64::from(b);
    let (x, y, z) = (d(a.x, b.x), d(a.y, b.y), d(a.z, b.z));
    x * x + y * y + z * z
}

pub fn plugin(app: &mut App) {
    // Chunks are queued by whatever inserts them (`net::world_sync`).
    app.init_resource::<MeshQueue>()
        .init_resource::<MeshingSettings>()
        .add_systems(Update, run_meshing);
}

/// Uploads what finished since the last frame, then handles the chunks that are ready.
pub(crate) fn run_meshing(
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    settings: Res<'_, MeshingSettings>,
    players: Query<'_, '_, &Transform, With<LocalPlayer>>,
    cameras: Query<'_, '_, &Transform, With<OrbitCamera>>,
    mut registry: Local<'_, Option<Arc<BlockRegistry>>>,
    mut chunks: ChunkMeshes<'_, '_>,
) {
    let center = players.single().map_or(ChunkPos::default(), |transform| {
        let p = transform.translation.floor();
        BlockPos::new(p.x as i32, p.y as i32, p.z as i32).chunk()
    });
    // The orbit camera, or the F4 free camera (the same entity): what the player looks at.
    let forward = cameras
        .single()
        .map_or(Vec3::ZERO, |camera| camera.forward().as_vec3());
    let view = ViewPoint::new(center, forward, settings.view_bonus);

    chunks.queue.collect_finished();
    let pacing = UploadPacing::new(&settings);
    let uploading = Instant::now();
    let mut uploaded = 0;
    for pos in chunks.queue.upload_order(&view) {
        if !pacing.allows(uploaded, uploading.elapsed(), chunks.queue.upload_estimate) {
            break;
        }
        let Some(mesh) = chunks.queue.take_finished(pos) else {
            continue;
        };
        let started = Instant::now();
        // A chunk or neighbour unloaded while meshing: drop the result.
        if neighbours_ready(&world, pos) {
            chunks.apply(pos, mesh);
        }
        chunks.queue.record_upload(started.elapsed());
        uploaded += 1;
    }
    chunks.queue.last_uploads = uploaded;
    chunks.queue.last_upload_time = uploading.elapsed();

    // Shared by the tasks; rebuilt only when the registry changes (server snapshot).
    if blocks.is_changed() {
        *registry = None;
    }
    let registry = registry.get_or_insert_with(|| Arc::new(blocks.0.clone()));
    for next in chunks.queue.take_ready(&world, registry, &view) {
        match next {
            NextChunk::Empty(pos) => chunks.apply(pos, None),
            NextChunk::Mesh(pos) => {
                // The 27 chunks are shared, not copied: 27 reference counts on the main
                // thread (an edit meanwhile copies the chunk it changes, `VoxelWorld`). The
                // task samples, meshes and builds the Bevy mesh. Sampling 34³ blocks through
                // `VoxelWorld::block` on the main thread cost up to ~190 ms a frame in a dev
                // build while flying (Chrome trace, `reports/Debug tooling.md`, "First
                // finding").
                let hood = Neighbourhood::collect(pos, |p| world.shared_chunk(p).cloned());
                let registry = Arc::clone(registry);
                let looks = Arc::clone(&chunks.appearances.0);
                let task = AsyncComputeTaskPool::get()
                    .spawn(async move { build_mesh(&hood.borrowed(), &registry, &looks) });
                chunks.queue.start(pos, task);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bevy::asset::RenderAssetUsages;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::render::render_resource::PrimitiveTopology;
    use bevy::tasks::TaskPool;
    use game_voxel::{BlockId, ChunkStorage, PaddedChunk, WORLD_MAX_Y, mesh_greedy};

    use super::*;
    use crate::terrain::chunks::{self, Appearances, ChunkEntities, block_or_air, to_bevy_mesh};
    use crate::terrain::culling::GpuCulling;

    const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

    fn registry() -> BlockRegistry {
        crate::content::load_core_registry().expect("core content loads")
    }

    fn stone(registry: &BlockRegistry) -> BlockId {
        registry.id_of("core:stone").expect("core:stone exists")
    }

    /// Air with one stone block: not uniform, so never [`known_empty`].
    fn speck(registry: &BlockRegistry) -> ChunkStorage {
        let mut chunk = ChunkStorage::default();
        chunk.set(
            LocalPos::new(5, 5, 5).expect("in the chunk"),
            stone(registry),
        );
        chunk
    }

    /// Chunks with every coordinate in `-r..=r` around `center`, each a copy of `chunk`.
    fn cube(center: ChunkPos, r: i32, chunk: &ChunkStorage) -> VoxelWorld {
        let mut world = VoxelWorld::default();
        for y in -r..=r {
            for z in -r..=r {
                for x in -r..=r {
                    let pos = ChunkPos::new(center.x + x, center.y + y, center.z + z);
                    world.insert_chunk(pos, chunk.clone());
                }
            }
        }
        world
    }

    fn task(mesh: BuiltMesh) -> Task<BuiltMesh> {
        AsyncComputeTaskPool::get_or_init(TaskPool::new).spawn(async move { mesh })
    }

    fn some_mesh() -> BuiltMesh {
        Some(Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        ))
    }

    fn collect_until_finished(queue: &mut MeshQueue) {
        let start = Instant::now();
        while !queue.in_flight.is_empty() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "task never finished"
            );
            std::thread::sleep(Duration::from_millis(1));
            queue.collect_finished();
        }
    }

    #[test]
    fn a_chunk_is_ready_only_with_its_26_neighbours() {
        let air = ChunkStorage::default();
        let mut world = cube(ORIGIN, 1, &air);
        assert!(neighbours_ready(&world, ORIGIN));
        // The outer ring has missing neighbours.
        assert!(!neighbours_ready(&world, ChunkPos::new(1, 0, 0)));
        // A missing corner (diagonal) neighbour is enough to wait: it feeds the AO.
        world.remove_chunk(ChunkPos::new(1, 1, 1));
        assert!(!neighbours_ready(&world, ORIGIN));
        // So is the chunk itself missing.
        let mut world = cube(ORIGIN, 1, &air);
        world.remove_chunk(ORIGIN);
        assert!(!neighbours_ready(&world, ORIGIN));
    }

    #[test]
    fn neighbours_outside_the_world_count_as_ready() {
        let top = ChunkPos::new(0, (WORLD_MAX_Y >> 5) - 1, 0);
        let mut world = cube(top, 1, &ChunkStorage::default());
        let above = ChunkPos::new(0, top.y + 1, 0);
        assert!(!above.is_in_world());
        world.remove_chunk(above);
        assert!(neighbours_ready(&world, top));
    }

    #[test]
    fn nearest_ready_chunk_comes_first_and_unready_ones_leave_the_queue() {
        let registry = registry();
        let world = cube(ORIGIN, 2, &speck(&registry));
        let mut queue = MeshQueue::with_max_in_flight(8);
        let near = ChunkPos::new(0, 0, 1);
        let far = ChunkPos::new(-1, 1, -1);
        let border = ChunkPos::new(0, 0, 2);
        queue.pending.extend([far, border, near]);
        let center = ChunkPos::new(0, 0, 2);
        // `border` is the nearest but has missing neighbours: skipped and dropped.
        assert_eq!(
            queue.take_ready(&world, &registry, &ViewPoint::nearest(center)),
            [NextChunk::Mesh(near), NextChunk::Mesh(far)]
        );
        assert!(queue.pending.is_empty());
        assert_eq!(queue.skipped(), 0);
    }

    #[test]
    fn loading_a_chunk_queues_its_neighbourhood() {
        let mut queue = MeshQueue::with_max_in_flight(1);
        queue.chunk_loaded(ORIGIN);
        assert_eq!(queue.pending.len(), 27);
        assert!(queue.pending.contains(&ChunkPos::new(-1, 1, -1)));
    }

    #[test]
    fn no_new_task_while_all_slots_are_busy() {
        let registry = registry();
        let world = cube(ORIGIN, 2, &speck(&registry));
        let mut queue = MeshQueue::with_max_in_flight(1);
        queue.pending.extend([ORIGIN, ChunkPos::new(1, 0, 0)]);
        assert_eq!(
            queue.take_ready(&world, &registry, &ViewPoint::nearest(ORIGIN)),
            [NextChunk::Mesh(ORIGIN)]
        );
        assert_eq!(queue.pending.len(), 1, "the other chunk keeps waiting");
        queue.start(ORIGIN, task(None));
        assert!(
            queue
                .take_ready(&world, &registry, &ViewPoint::nearest(ORIGIN))
                .is_empty()
        );
        assert_eq!(queue.pending.len(), 1, "the other chunk keeps waiting");
    }

    /// All air: no task, no neighbour wait, no slot needed, and meshed again once edited.
    #[test]
    fn an_air_chunk_needs_no_task_and_no_neighbours() {
        let registry = registry();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ORIGIN, ChunkStorage::default());
        let mut queue = MeshQueue::with_max_in_flight(1);
        queue.start(ChunkPos::new(9, 9, 9), task(None)); // every slot busy
        queue.pending.insert(ORIGIN);
        assert_eq!(
            queue.take_ready(&world, &registry, &ViewPoint::nearest(ORIGIN)),
            [NextChunk::Empty(ORIGIN)]
        );
        assert_eq!(queue.skipped(), 1);
        assert!(queue.pending.is_empty());
        assert_eq!(queue.in_flight.len(), 1, "no task started");

        // Edited, it holds a block: meshed like any chunk once its neighbours are loaded.
        let mut world = cube(ORIGIN, 1, &ChunkStorage::default());
        world.set_block(BlockPos::new(3, 3, 3), stone(&registry));
        assert!(!known_empty(&world, &registry, ORIGIN));
        let mut queue = MeshQueue::with_max_in_flight(1);
        queue.pending.insert(ORIGIN);
        assert_eq!(
            queue.take_ready(&world, &registry, &ViewPoint::nearest(ORIGIN)),
            [NextChunk::Mesh(ORIGIN)]
        );
    }

    /// Uniform stone under uniform stone on its 6 faces: empty without a task; a chunk with a
    /// face neighbour missing is not known empty and waits like any other.
    #[test]
    fn a_buried_opaque_chunk_needs_no_task() {
        let registry = registry();
        let world = cube(ORIGIN, 1, &ChunkStorage::Uniform(stone(&registry)));
        assert!(known_empty(&world, &registry, ORIGIN));
        let edge = ChunkPos::new(1, 0, 0);
        assert!(!known_empty(&world, &registry, edge));
        let outside = ChunkPos::new(0, WORLD_MAX_Y >> 5, 0);
        assert!(known_empty(&world, &registry, outside), "no block there");

        let mut queue = MeshQueue::with_max_in_flight(1);
        queue.pending.extend([ORIGIN, edge, outside]);
        assert_eq!(
            queue.take_ready(&world, &registry, &ViewPoint::nearest(ORIGIN)),
            [NextChunk::Empty(ORIGIN), NextChunk::Empty(outside)]
        );
        assert_eq!(queue.skipped(), 2);
        assert!(queue.is_idle(), "the edge chunk waits for its neighbours");
    }

    #[test]
    fn uploads_come_nearest_first_and_leave_the_queue() {
        let mut queue = MeshQueue::with_max_in_flight(1);
        for x in 0..5 {
            queue.finished.insert(ChunkPos::new(x, 0, 0), None);
        }
        let view = ViewPoint::nearest(ChunkPos::new(4, 0, 0));
        let order: Vec<i32> = queue.upload_order(&view).iter().map(|p| p.x).collect();
        assert_eq!(order, [4, 3, 2, 1, 0]);
        assert_eq!(queue.take_finished(ChunkPos::new(4, 0, 0)), Some(None));
        assert_eq!(
            queue.take_finished(ChunkPos::new(4, 0, 0)),
            None,
            "taken once"
        );
        assert_eq!(queue.upload_order(&view).len(), 4);
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn pacing(budget_ms: f32, min: usize, max: usize) -> UploadPacing {
        UploadPacing::new(&MeshingSettings {
            upload_budget_ms: budget_ms,
            min_uploads_per_frame: min,
            max_uploads_per_frame: max,
            ..MeshingSettings::default()
        })
    }

    /// The floor goes through whatever the time, then the budget and the ceiling decide.
    #[test]
    fn upload_pacing_keeps_the_floor_the_budget_and_the_ceiling() {
        let pacing = pacing(2.0, 2, 5);
        // Floor: even far over budget.
        assert!(pacing.allows(0, ms(50), ms(50)));
        assert!(pacing.allows(1, ms(50), ms(50)));
        assert!(!pacing.allows(2, ms(50), ms(50)));
        // Budget: the next upload must fit, by the estimate.
        assert!(pacing.allows(2, ms(1), Duration::from_micros(990)));
        assert!(!pacing.allows(2, ms(1), Duration::from_micros(1010)));
        // Ceiling: even with time left.
        assert!(pacing.allows(4, Duration::ZERO, Duration::ZERO));
        assert!(!pacing.allows(5, Duration::ZERO, Duration::ZERO));
    }

    /// Out-of-range settings: no time budget (floor only), a ceiling below the floor raised.
    #[test]
    fn upload_pacing_survives_bad_settings() {
        for budget in [-1.0, f32::NAN, f32::INFINITY] {
            let pacing = pacing(budget, 3, 10);
            assert!(pacing.allows(2, ms(5), ms(5)), "{budget}: floor");
            assert!(
                !pacing.allows(3, Duration::ZERO, Duration::ZERO),
                "{budget}"
            );
        }
        let pacing = pacing(1.0, 6, 2);
        assert!(
            pacing.allows(5, ms(9), ms(9)),
            "the floor wins over the ceiling"
        );
        assert!(!pacing.allows(6, Duration::ZERO, Duration::ZERO));
    }

    /// The estimate moves 1/8 of the way to each sample and settles on a steady cost.
    #[test]
    fn upload_estimate_is_a_moving_average() {
        assert_eq!(next_upload_estimate(Duration::ZERO, ms(8)), ms(1));
        assert_eq!(next_upload_estimate(ms(8), ms(8)), ms(8));
        let mut estimate = Duration::ZERO;
        for _ in 0..100 {
            estimate = next_upload_estimate(estimate, ms(2));
        }
        assert!(ms(2) - estimate < Duration::from_micros(1), "{estimate:?}");
    }

    const NORTH: Vec3 = Vec3::NEG_Z;

    /// At the same distance, the chunk ahead comes before the ones at the side and behind;
    /// with no bonus or no direction, nearest first and ties by position.
    #[test]
    fn chunks_in_front_of_the_camera_come_first() {
        let ahead = ChunkPos::new(0, 0, -3);
        let behind = ChunkPos::new(0, 0, 3);
        let side = ChunkPos::new(3, 0, 0);
        let near_behind = ChunkPos::new(0, 0, 2);
        let far_ahead = ChunkPos::new(0, 0, -5);
        let mut chunks = vec![far_ahead, behind, side, near_behind, ahead];

        let view = ViewPoint::new(ORIGIN, NORTH, 0.5);
        chunks.sort_by_key(|&pos| view.rank(pos));
        // Ahead at 3 ranks as 1.5, near behind as 2, far ahead at 5 as 2.5, behind and side
        // as 3 (tied, by position).
        assert_eq!(chunks, [ahead, near_behind, far_ahead, behind, side]);

        for view in [
            ViewPoint::new(ORIGIN, NORTH, 0.0),
            ViewPoint::new(ORIGIN, Vec3::ZERO, 0.5),
            ViewPoint::nearest(ORIGIN),
        ] {
            chunks.sort_by_key(|&pos| view.rank(pos));
            // Distance 3 ties broken by `ChunkPos` order (x, then y, then z).
            assert_eq!(
                chunks,
                [near_behind, ahead, behind, side, far_ahead],
                "{view:?}"
            );
        }
    }

    /// The forward vector need not be normalised, the bonus is clamped (a NaN is none), and
    /// the player's own chunk comes first even with the strongest bonus.
    #[test]
    fn view_rank_is_robust() {
        let ahead = ChunkPos::new(0, 0, -3);
        let scaled = ViewPoint::new(ORIGIN, NORTH * 40.0, 0.5);
        assert_eq!(
            scaled.rank(ahead),
            ViewPoint::new(ORIGIN, NORTH, 0.5).rank(ahead)
        );
        assert_eq!(ViewPoint::new(ORIGIN, NORTH, 5.0).bonus, MAX_VIEW_BONUS);
        assert_eq!(ViewPoint::new(ORIGIN, NORTH, f32::NAN).bonus, 0.0);
        assert_eq!(ViewPoint::new(ORIGIN, NORTH, -1.0).bonus, 0.0);
        assert_eq!(ViewPoint::new(ORIGIN, Vec3::NAN, 0.5).forward, Vec3::ZERO);

        let center = ChunkPos::new(-7, 2, 9);
        let forward = Vec3::new(1.0, -0.3, 0.2);
        let view = ViewPoint::new(center, forward, 5.0);
        let mut all: Vec<ChunkPos> = (-3..=3)
            .flat_map(|y| {
                (-3..=3).flat_map(move |z| {
                    (-3..=3).map(move |x| ChunkPos::new(center.x + x, center.y + y, center.z + z))
                })
            })
            .collect();
        all.sort_by_key(|&pos| view.rank(pos));
        assert_eq!(all[0], center);
        // The neighbour most nearly ahead ranks at 0.1² of 1 chunk² at most, still above 0.
        let next = view.rank(ChunkPos::new(center.x + 1, center.y, center.z));
        assert!(next.0 > 0, "{next:?}");
    }

    /// The queue starts mesh tasks in view order: ahead before behind at equal distance.
    #[test]
    fn mesh_tasks_start_in_view_order() {
        let registry = registry();
        let world = cube(ORIGIN, 3, &speck(&registry));
        let mut queue = MeshQueue::with_max_in_flight(1);
        let (ahead, behind) = (ChunkPos::new(0, 0, -1), ChunkPos::new(0, 0, 1));
        queue.pending.extend([ahead, behind]);
        let view = ViewPoint::new(ORIGIN, NORTH, 0.5);
        assert_eq!(
            queue.take_ready(&world, &registry, &view),
            [NextChunk::Mesh(ahead)]
        );
        let mut queue = MeshQueue::with_max_in_flight(1);
        queue.pending.extend([ahead, behind]);
        let view = ViewPoint::new(ORIGIN, -NORTH, 0.5);
        assert_eq!(
            queue.take_ready(&world, &registry, &view),
            [NextChunk::Mesh(behind)]
        );
    }

    #[test]
    fn a_synchronous_remesh_discards_older_async_results() {
        let mut queue = MeshQueue::with_max_in_flight(4);
        // Finished but not uploaded yet when the edit lands.
        queue.start(ORIGIN, task(None));
        collect_until_finished(&mut queue);
        assert_eq!(queue.finished.len(), 1);
        queue.meshed_now(ORIGIN);
        assert!(queue.is_idle());
        // Still in flight when the edit lands: the task is dropped (cancelled).
        queue.start(ORIGIN, task(None));
        queue.meshed_now(ORIGIN);
        assert!(queue.is_idle());
    }

    #[test]
    fn reloading_a_neighbour_discards_older_async_results() {
        let mut queue = MeshQueue::with_max_in_flight(4);
        queue.start(ORIGIN, task(None));
        collect_until_finished(&mut queue);
        queue.start(ChunkPos::new(1, 0, 0), task(None));
        queue.chunk_loaded(ChunkPos::new(1, 1, 1));
        assert!(queue.finished.is_empty() && queue.in_flight.is_empty());
        assert!(queue.pending.contains(&ORIGIN));
    }

    #[test]
    fn a_new_task_replaces_an_older_result_of_the_same_chunk() {
        let mut queue = MeshQueue::with_max_in_flight(4);
        queue.start(ORIGIN, task(some_mesh()));
        collect_until_finished(&mut queue);
        queue.start(ORIGIN, task(None));
        collect_until_finished(&mut queue);
        assert_eq!(queue.upload_order(&ViewPoint::nearest(ORIGIN)), [ORIGIN]);
        let upload = queue.take_finished(ORIGIN).expect("one finished mesh");
        assert!(upload.is_none(), "the older mesh must not be shown");
    }

    /// Bumpy stone terrain crossing chunk borders (x and z in `-2..2`, y in `-1..=0`), in a
    /// one-chunk shell of air, like the server's world.
    fn bumpy_world(registry: &BlockRegistry) -> VoxelWorld {
        let stone = stone(registry);
        let mut world = VoxelWorld::default();
        for cx in -3..=2 {
            for cz in -3..=2 {
                for cy in -2..=1 {
                    let pos = ChunkPos::new(cx, cy, cz);
                    let mut chunk = ChunkStorage::default();
                    if (-2..2).contains(&cx) && (-2..2).contains(&cz) && (-1..=0).contains(&cy) {
                        for local in LocalPos::all() {
                            let p = pos.block(local);
                            if p.y < (p.x * 7 + p.z * 13).rem_euclid(9) - 4 {
                                chunk.set(local, stone);
                            }
                        }
                        chunk.compact();
                    }
                    world.insert_chunk(pos, chunk);
                }
            }
        }
        world
    }

    /// Headless app with the chunk and meshing plugins, `world` loaded but not queued.
    fn headless_app(registry: &BlockRegistry, world: VoxelWorld) -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<Mesh>>()
            .insert_resource(Blocks(registry.clone()))
            .insert_resource(world)
            .add_plugins((chunks::plugin, plugin));
        app
    }

    /// Runs frames until nothing is pending, meshing or waiting for upload.
    fn update_until_idle(app: &mut App) -> usize {
        let start = Instant::now();
        let mut frames = 1;
        app.update();
        while !app.world().resource::<MeshQueue>().is_idle() {
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "meshing never ends"
            );
            app.update();
            frames += 1;
        }
        frames
    }

    /// The mesh the scene shows for chunk `pos`, if any.
    fn shown_mesh(app: &App, pos: ChunkPos) -> Option<Mesh> {
        let handle = app.world().resource::<ChunkEntities>().handle(pos)?;
        app.world().resource::<Assets<Mesh>>().get(handle).cloned()
    }

    /// The mesh of chunk `pos` built the way the edit path did before P1: 34³ reads through
    /// `VoxelWorld::block` on the main thread, then the same mesher and conversion.
    fn reference_mesh(app: &App, pos: ChunkPos) -> Option<Mesh> {
        let world = app.world().resource::<VoxelWorld>();
        let registry = app.world().resource::<Blocks>();
        let looks = &app.world().resource::<Appearances>().0;
        let padded = PaddedChunk::sample(pos, |p| block_or_air(world, p));
        to_bevy_mesh(mesh_greedy(&padded, registry, looks.appearances()), looks)
    }

    /// Headless app: the pipeline ends idle with a mesh entity for exactly the non-empty
    /// chunks whose neighbours are loaded, the meshes a synchronous pass would build.
    #[test]
    fn headless_app_meshes_exactly_the_chunks_with_loaded_neighbours() {
        let registry = registry();
        let world = bumpy_world(&registry);
        let mut app = headless_app(&registry, world.clone());
        let mut queue = app.world_mut().resource_mut::<MeshQueue>();
        for pos in world.chunk_positions() {
            queue.chunk_loaded(pos);
        }

        let start = Instant::now();
        let frames = update_until_idle(&mut app);
        let meshed: BTreeSet<ChunkPos> = app
            .world()
            .resource::<ChunkEntities>()
            .positions()
            .collect();
        println!(
            "{} of {} chunks meshed in {frames} frames, {:?}, {} skipped",
            meshed.len(),
            world.chunk_positions().count(),
            start.elapsed(),
            app.world().resource::<MeshQueue>().skipped(),
        );

        let expected: BTreeSet<ChunkPos> = world
            .chunk_positions()
            .filter(|&pos| neighbours_ready(&world, pos))
            .filter(|&pos| reference_mesh(&app, pos).is_some())
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(meshed, expected);
        assert_eq!(app.world().resource::<Assets<Mesh>>().len(), expected.len());
        for pos in expected {
            assert!(
                shown_mesh(&app, pos) == reference_mesh(&app, pos),
                "{pos:?}"
            );
        }
        assert!(
            app.world().resource::<MeshQueue>().skipped() > 0,
            "the air shell is skipped"
        );
    }

    fn remesh_edit(
        In(edit): In<BlockPos>,
        world: Res<'_, VoxelWorld>,
        blocks: Res<'_, Blocks>,
        mut chunks: ChunkMeshes<'_, '_>,
    ) {
        chunks.remesh_now(edit.chunks_to_remesh(), &world, &blocks);
    }

    /// An edit at a chunk corner remeshes the 8 chunks around it in one system run (one
    /// frame), each mesh equal to the one the old main-thread path built, with no async task.
    #[test]
    fn an_edit_remeshes_its_chunks_in_the_same_frame_as_before() {
        let registry = registry();
        let mut app = headless_app(&registry, bumpy_world(&registry));
        let positions: Vec<ChunkPos> = app
            .world()
            .resource::<VoxelWorld>()
            .chunk_positions()
            .collect();
        let mut queue = app.world_mut().resource_mut::<MeshQueue>();
        for pos in positions {
            queue.chunk_loaded(pos);
        }
        update_until_idle(&mut app);
        let before = shown_mesh(&app, ORIGIN);

        // A floating stone at the corner shared by 8 chunks.
        let edit = BlockPos::new(0, 0, 0);
        let changed = app
            .world_mut()
            .resource_mut::<VoxelWorld>()
            .set_block(edit, stone(&registry));
        assert_eq!(changed, Some(BlockId::AIR));
        app.world_mut()
            .run_system_once_with(remesh_edit, edit)
            .expect("the remesh system runs");

        let remeshed: Vec<ChunkPos> = edit.chunks_to_remesh().collect();
        assert_eq!(remeshed.len(), 8);
        for pos in remeshed {
            assert!(
                shown_mesh(&app, pos) == reference_mesh(&app, pos),
                "{pos:?} differs from the main-thread mesh"
            );
        }
        assert!(shown_mesh(&app, ORIGIN) != before, "the edit shows");
        assert!(
            app.world().resource::<MeshQueue>().is_idle(),
            "no async task"
        );
    }

    /// Chunk entities are spawned without CPU culling when the GPU culls (`terrain::culling`),
    /// and keep it otherwise: render world not answered yet, no GPU culling, or headless.
    #[test]
    fn chunk_entities_opt_out_of_cpu_culling_only_when_the_gpu_culls() {
        use bevy::camera::visibility::NoCpuCulling;

        use crate::terrain::chunks::TerrainChunk;

        let registry = registry();
        for answer in [None, Some(None), Some(Some(false)), Some(Some(true))] {
            // Only the centre chunk has its 26 neighbours: one mesh entity.
            let world = cube(ORIGIN, 1, &speck(&registry));
            let mut app = headless_app(&registry, world);
            if let Some(answer) = answer {
                let culling = GpuCulling::default();
                culling.record(answer);
                app.insert_resource(culling);
            }
            app.world_mut()
                .resource_mut::<MeshQueue>()
                .chunk_loaded(ORIGIN);
            update_until_idle(&mut app);
            let flags: Vec<bool> = app
                .world_mut()
                .query_filtered::<Has<NoCpuCulling>, With<TerrainChunk>>()
                .iter(app.world())
                .collect();
            assert_eq!(flags, [answer == Some(Some(true))], "{answer:?}");
        }
    }

    /// A chunk replaced by uniform stone inside uniform stone loses its mesh in one frame,
    /// with no task for it or for its 26 neighbours (all buried too).
    #[test]
    fn a_buried_chunk_loses_its_mesh_without_a_task() {
        let registry = registry();
        let solid = ChunkStorage::Uniform(stone(&registry));
        let mut world = cube(ORIGIN, 2, &solid);
        let mut pocket = solid.clone();
        pocket.set(
            LocalPos::new(16, 16, 16).expect("in the chunk"),
            BlockId::AIR,
        );
        world.insert_chunk(ORIGIN, pocket);
        let mut app = headless_app(&registry, world);
        app.world_mut()
            .resource_mut::<MeshQueue>()
            .chunk_loaded(ORIGIN);
        update_until_idle(&mut app);
        assert!(shown_mesh(&app, ORIGIN).is_some(), "the pocket's faces");
        let skipped = app.world().resource::<MeshQueue>().skipped();

        app.world_mut()
            .resource_mut::<VoxelWorld>()
            .insert_chunk(ORIGIN, solid);
        app.world_mut()
            .resource_mut::<MeshQueue>()
            .chunk_loaded(ORIGIN);
        app.update();
        let queue = app.world().resource::<MeshQueue>();
        assert!(queue.is_idle(), "no task started");
        assert_eq!(queue.skipped() - skipped, 27);
        assert!(
            app.world()
                .resource::<ChunkEntities>()
                .handle(ORIGIN)
                .is_none()
        );
    }
}
