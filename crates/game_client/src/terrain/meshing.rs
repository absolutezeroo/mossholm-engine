//! Async chunk meshing (ADR 0014): a loaded chunk waits in [`MeshQueue`] until its 26
//! neighbours are loaded, is copied with them on the main thread (27 chunks), then sampled,
//! meshed and turned into a Bevy `Mesh` on the `AsyncComputeTaskPool`, and uploaded at most
//! [`UPLOAD_BUDGET`] chunks per frame, nearest to the player first. A chunk known to have no
//! visible face ([`known_empty`]: all air, buried opaque, outside the world) needs no task and
//! no neighbour wait. Edits stay synchronous ([`ChunkMeshes::remesh_now`]).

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
use crate::player::control::LocalPlayer;

/// Finished meshes put in the scene per frame; the rest waits for the next frame.
// ponytail: fixed count (Veloren uploads ~240 chunks/s); scale it by frame time if uploads
// show up in frame spikes.
pub const UPLOAD_BUDGET: usize = 8;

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
    /// Meshes handed out by the last [`MeshQueue::take_uploads`], for the debug graphs.
    last_uploads: usize,
    /// Main-thread time of the last frame's uploads (`ChunkMeshes::apply`), for diagnostics.
    last_upload_time: Duration,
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

    /// Takes the pending chunks that can be handled now, nearest to `center` first: a chunk
    /// [`known_empty`] whatever its neighbours and without a task slot, a chunk whose 26
    /// neighbours are loaded while a task slot is free. Stops at the first chunk that is ready
    /// but finds no free slot: the farther ones wait for the next frame. A chunk with a missing
    /// neighbour leaves the queue: [`Self::chunk_loaded`] of that neighbour brings it back, so
    /// the outer ring of the loaded area is never meshed.
    pub fn take_ready(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        center: ChunkPos,
    ) -> Vec<NextChunk> {
        // ponytail: sorts every pending chunk once a frame; a heap rebuilt when the player
        // changes chunk if the queue grows to thousands.
        let mut order: Vec<ChunkPos> = self.pending.iter().copied().collect();
        order.sort_by_key(|&pos| (distance_sq(pos, center), pos));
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

    /// Up to `budget` finished meshes, nearest to `center` first; the rest stays queued.
    pub fn take_uploads(&mut self, budget: usize, center: ChunkPos) -> Vec<(ChunkPos, BuiltMesh)> {
        let mut ready: Vec<ChunkPos> = self.finished.keys().copied().collect();
        ready.sort_by_key(|&pos| (distance_sq(pos, center), pos));
        let uploads: Vec<_> = ready
            .into_iter()
            .take(budget)
            .filter_map(|pos| self.finished.remove_entry(&pos))
            .collect();
        self.last_uploads = uploads.len();
        uploads
    }

    /// A chunk of the edit path was found [`known_empty`] (`ChunkMeshes::remesh_now`).
    pub(crate) fn count_skipped(&mut self) {
        self.skipped += 1;
    }

    /// Meshes handed out for upload by the last [`MeshQueue::take_uploads`] (once per frame).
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
        .add_systems(Update, run_meshing);
}

/// Uploads what finished since the last frame, then handles the chunks that are ready.
pub(crate) fn run_meshing(
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    players: Query<'_, '_, &Transform, With<LocalPlayer>>,
    mut registry: Local<'_, Option<Arc<BlockRegistry>>>,
    mut chunks: ChunkMeshes<'_, '_>,
) {
    let center = players.single().map_or(ChunkPos::default(), |transform| {
        let p = transform.translation.floor();
        BlockPos::new(p.x as i32, p.y as i32, p.z as i32).chunk()
    });

    chunks.queue.collect_finished();
    let uploading = Instant::now();
    for (pos, mesh) in chunks.queue.take_uploads(UPLOAD_BUDGET, center) {
        // A chunk or neighbour unloaded while meshing: drop the result.
        if neighbours_ready(&world, pos) {
            chunks.apply(pos, mesh);
        }
    }
    chunks.queue.last_upload_time = uploading.elapsed();

    // Shared by the tasks; rebuilt only when the registry changes (server snapshot).
    if blocks.is_changed() {
        *registry = None;
    }
    let registry = registry.get_or_insert_with(|| Arc::new(blocks.0.clone()));
    for next in chunks.queue.take_ready(&world, registry, center) {
        match next {
            NextChunk::Empty(pos) => chunks.apply(pos, None),
            NextChunk::Mesh(pos) => {
                // Only the 27 chunks are copied here; the task samples, meshes and builds the
                // Bevy mesh. Sampling 34³ blocks through `VoxelWorld::block` on the main
                // thread cost up to ~190 ms a frame in a dev build while flying (Chrome trace,
                // `reports/Debug tooling.md`, "First finding").
                let hood = Neighbourhood::collect(pos, |p| world.chunk(p).cloned());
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
            queue.take_ready(&world, &registry, center),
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
            queue.take_ready(&world, &registry, ORIGIN),
            [NextChunk::Mesh(ORIGIN)]
        );
        assert_eq!(queue.pending.len(), 1, "the other chunk keeps waiting");
        queue.start(ORIGIN, task(None));
        assert!(queue.take_ready(&world, &registry, ORIGIN).is_empty());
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
            queue.take_ready(&world, &registry, ORIGIN),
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
            queue.take_ready(&world, &registry, ORIGIN),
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
            queue.take_ready(&world, &registry, ORIGIN),
            [NextChunk::Empty(ORIGIN), NextChunk::Empty(outside)]
        );
        assert_eq!(queue.skipped(), 2);
        assert!(queue.is_idle(), "the edge chunk waits for its neighbours");
    }

    #[test]
    fn uploads_respect_the_budget_nearest_first() {
        let mut queue = MeshQueue::with_max_in_flight(1);
        for x in 0..5 {
            queue.finished.insert(ChunkPos::new(x, 0, 0), None);
        }
        let center = ChunkPos::new(4, 0, 0);
        let first: Vec<i32> = queue
            .take_uploads(2, center)
            .into_iter()
            .map(|(pos, _)| pos.x)
            .collect();
        assert_eq!(first, [4, 3]);
        assert_eq!(queue.take_uploads(10, center).len(), 3);
        assert!(queue.is_idle());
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
        let uploads = queue.take_uploads(UPLOAD_BUDGET, ORIGIN);
        assert_eq!(uploads.len(), 1);
        assert!(uploads[0].1.is_none(), "the older mesh must not be shown");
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
