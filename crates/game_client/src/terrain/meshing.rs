//! Async chunk meshing (ADR 0014): a loaded chunk waits in [`MeshQueue`] until its 26
//! neighbours are loaded, is sampled on the main thread (34³ copy), meshed on the
//! `AsyncComputeTaskPool`, and uploaded at most [`UPLOAD_BUDGET`] chunks per frame, nearest
//! to the player first. Edits stay synchronous ([`ChunkMeshes::remesh_now`]).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockPos, BlockRegistry, ChunkMesh, ChunkPos, LocalPos, Neighbourhood, PaddedChunk, mesh_greedy,
};

use super::chunks::ChunkMeshes;
use crate::player::control::LocalPlayer;

/// Finished meshes turned into Bevy meshes per frame; the rest waits for the next frame.
// ponytail: fixed count (Veloren uploads ~240 chunks/s); scale it by frame time if uploads
// show up in frame spikes.
pub const UPLOAD_BUDGET: usize = 8;

/// Chunks waiting for a mesh, being meshed, or meshed and waiting for upload.
///
/// A chunk has at most one live result: starting a new task for it, or remeshing it
/// synchronously, drops the older task (dropping a `Task` cancels it, async-task 4.8) and
/// the older finished mesh. So a result sampled before a change is never shown.
#[derive(Resource)]
pub struct MeshQueue {
    pending: BTreeSet<ChunkPos>,
    in_flight: HashMap<ChunkPos, Task<ChunkMesh>>,
    finished: HashMap<ChunkPos, ChunkMesh>,
    max_in_flight: usize,
    /// Meshes handed out by the last [`MeshQueue::take_uploads`], for the debug graphs.
    last_uploads: usize,
    /// Main-thread time of the last frame's uploads (`ChunkMeshes::apply`), for diagnostics.
    last_upload_time: Duration,
}

impl Default for MeshQueue {
    /// At most one task per core but one (the main thread's).
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        Self::with_max_in_flight(cores.saturating_sub(1).max(1))
    }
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
    /// waiting for it leave the queue on their own (`next_ready`).
    pub fn chunk_unloaded(&mut self, pos: ChunkPos) {
        self.meshed_now(pos);
    }

    /// `pos` was just meshed synchronously: any older async work on it is stale.
    pub fn meshed_now(&mut self, pos: ChunkPos) {
        self.pending.remove(&pos);
        self.in_flight.remove(&pos);
        self.finished.remove(&pos);
    }

    /// Nearest pending chunk to `center` that can be meshed now, if a task slot is free.
    /// Chunks with a missing neighbour leave the queue: [`Self::chunk_loaded`] of that
    /// neighbour brings them back, so the outer ring of the loaded area is never meshed.
    pub fn next_ready(&mut self, world: &VoxelWorld, center: ChunkPos) -> Option<ChunkPos> {
        if self.in_flight.len() >= self.max_in_flight {
            return None;
        }
        // ponytail: O(pending) scan per pop; a heap rebuilt when the player changes chunk
        // if the queue grows to thousands.
        while let Some(pos) = self
            .pending
            .iter()
            .copied()
            .min_by_key(|&pos| distance_sq(pos, center))
        {
            self.pending.remove(&pos);
            if neighbours_ready(world, pos) {
                return Some(pos);
            }
        }
        None
    }

    /// Tracks the meshing task of `pos`, replacing (cancelling) older work on it.
    pub fn start(&mut self, pos: ChunkPos, task: Task<ChunkMesh>) {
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
    pub fn take_uploads(&mut self, budget: usize, center: ChunkPos) -> Vec<(ChunkPos, ChunkMesh)> {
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

    /// Meshes handed out for upload by the last [`MeshQueue::take_uploads`] (once per frame).
    pub fn last_uploads(&self) -> usize {
        self.last_uploads
    }

    /// Main-thread time `run_meshing` spent uploading in the last frame.
    pub fn last_upload_time(&self) -> Duration {
        self.last_upload_time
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

/// Uploads what finished since the last frame, then fills the free task slots.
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
    while let Some(pos) = chunks.queue.next_ready(&world, center) {
        // The 27 chunks are copied here and sampled in the task: sampling 34³ blocks through
        // `VoxelWorld::block` on the main thread cost up to ~190 ms a frame in a dev build
        // while flying (Chrome trace, `reports/Debug tooling.md`, "First finding").
        let hood = Neighbourhood::collect(pos, |p| world.chunk(p).cloned());
        let registry = Arc::clone(registry);
        let appearances = Arc::clone(&chunks.appearances.0);
        let task = AsyncComputeTaskPool::get().spawn(async move {
            let padded = PaddedChunk::sample(pos, |p| hood.block(p));
            mesh_greedy(&padded, &registry, &appearances)
        });
        chunks.queue.start(pos, task);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bevy::tasks::TaskPool;
    use game_voxel::{BlockAppearances, ChunkStorage, WORLD_MAX_Y};

    use super::*;
    use crate::terrain::chunks::{self, ChunkEntities, block_or_air};

    const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

    /// Chunks with every coordinate in `-r..=r` around `center`, all air.
    fn cube(center: ChunkPos, r: i32) -> VoxelWorld {
        let mut world = VoxelWorld::default();
        for y in -r..=r {
            for z in -r..=r {
                for x in -r..=r {
                    let pos = ChunkPos::new(center.x + x, center.y + y, center.z + z);
                    world.insert_chunk(pos, ChunkStorage::default());
                }
            }
        }
        world
    }

    fn task(mesh: ChunkMesh) -> Task<ChunkMesh> {
        AsyncComputeTaskPool::get_or_init(TaskPool::new).spawn(async move { mesh })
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
        let mut world = cube(ORIGIN, 1);
        assert!(neighbours_ready(&world, ORIGIN));
        // The outer ring has missing neighbours.
        assert!(!neighbours_ready(&world, ChunkPos::new(1, 0, 0)));
        // A missing corner (diagonal) neighbour is enough to wait: it feeds the AO.
        world.remove_chunk(ChunkPos::new(1, 1, 1));
        assert!(!neighbours_ready(&world, ORIGIN));
        // So is the chunk itself missing.
        let mut world = cube(ORIGIN, 1);
        world.remove_chunk(ORIGIN);
        assert!(!neighbours_ready(&world, ORIGIN));
    }

    #[test]
    fn neighbours_outside_the_world_count_as_ready() {
        let top = ChunkPos::new(0, (WORLD_MAX_Y >> 5) - 1, 0);
        let mut world = cube(top, 1);
        let above = ChunkPos::new(0, top.y + 1, 0);
        assert!(!above.is_in_world());
        world.remove_chunk(above);
        assert!(neighbours_ready(&world, top));
    }

    #[test]
    fn nearest_ready_chunk_comes_first_and_unready_ones_leave_the_queue() {
        let world = cube(ORIGIN, 2);
        let mut queue = MeshQueue::with_max_in_flight(8);
        let near = ChunkPos::new(0, 0, 1);
        let far = ChunkPos::new(-1, 1, -1);
        let border = ChunkPos::new(0, 0, 2);
        queue.pending.extend([far, border, near]);
        let center = ChunkPos::new(0, 0, 2);
        // `border` is the nearest but has missing neighbours: skipped and dropped.
        assert_eq!(queue.next_ready(&world, center), Some(near));
        assert_eq!(queue.next_ready(&world, center), Some(far));
        assert_eq!(queue.next_ready(&world, center), None);
        assert!(queue.pending.is_empty());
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
        let world = cube(ORIGIN, 2);
        let mut queue = MeshQueue::with_max_in_flight(1);
        queue.pending.extend([ORIGIN, ChunkPos::new(1, 0, 0)]);
        assert_eq!(queue.next_ready(&world, ORIGIN), Some(ORIGIN));
        queue.start(ORIGIN, task(ChunkMesh::default()));
        assert_eq!(queue.next_ready(&world, ORIGIN), None);
        assert_eq!(queue.pending.len(), 1, "the other chunk keeps waiting");
    }

    #[test]
    fn uploads_respect_the_budget_nearest_first() {
        let mut queue = MeshQueue::with_max_in_flight(1);
        for x in 0..5 {
            queue
                .finished
                .insert(ChunkPos::new(x, 0, 0), ChunkMesh::default());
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
        queue.start(ORIGIN, task(ChunkMesh::default()));
        collect_until_finished(&mut queue);
        assert_eq!(queue.finished.len(), 1);
        queue.meshed_now(ORIGIN);
        assert!(queue.is_idle());
        // Still in flight when the edit lands: the task is dropped (cancelled).
        queue.start(ORIGIN, task(ChunkMesh::default()));
        queue.meshed_now(ORIGIN);
        assert!(queue.is_idle());
    }

    #[test]
    fn reloading_a_neighbour_discards_older_async_results() {
        let mut queue = MeshQueue::with_max_in_flight(4);
        queue.start(ORIGIN, task(ChunkMesh::default()));
        collect_until_finished(&mut queue);
        queue.start(ChunkPos::new(1, 0, 0), task(ChunkMesh::default()));
        queue.chunk_loaded(ChunkPos::new(1, 1, 1));
        assert!(queue.finished.is_empty() && queue.in_flight.is_empty());
        assert!(queue.pending.contains(&ORIGIN));
    }

    #[test]
    fn a_new_task_replaces_an_older_result_of_the_same_chunk() {
        let mut queue = MeshQueue::with_max_in_flight(4);
        let old = ChunkMesh {
            indices: vec![0, 1, 2],
            ..default()
        };
        queue.start(ORIGIN, task(old));
        collect_until_finished(&mut queue);
        queue.start(ORIGIN, task(ChunkMesh::default()));
        collect_until_finished(&mut queue);
        let uploads = queue.take_uploads(UPLOAD_BUDGET, ORIGIN);
        assert_eq!(uploads.len(), 1);
        assert!(uploads[0].1.is_empty(), "the older mesh must not be shown");
    }

    /// Bumpy stone terrain crossing chunk borders (x and z in `-2..2`, y in `-1..=0`), in a
    /// one-chunk shell of air, like the server's world.
    fn bumpy_world(registry: &BlockRegistry) -> VoxelWorld {
        let stone = registry.id_of("core:stone").expect("core:stone exists");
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

    /// Headless app: the pipeline ends idle with a mesh entity for exactly the non-empty
    /// chunks whose neighbours are loaded, the meshes a synchronous pass would build.
    #[test]
    fn headless_app_meshes_exactly_the_chunks_with_loaded_neighbours() {
        let registry = crate::content::load_core_registry().expect("core content loads");
        let world = bumpy_world(&registry);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<Mesh>>()
            .insert_resource(Blocks(registry.clone()))
            .insert_resource(world.clone())
            .add_plugins((chunks::plugin, plugin));
        let mut queue = app.world_mut().resource_mut::<MeshQueue>();
        for pos in world.chunk_positions() {
            queue.chunk_loaded(pos);
        }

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
        let meshed: BTreeSet<ChunkPos> = app
            .world()
            .resource::<ChunkEntities>()
            .positions()
            .collect();
        println!(
            "{} of {} chunks meshed in {frames} frames, {:?}",
            meshed.len(),
            world.chunk_positions().count(),
            start.elapsed()
        );

        let expected: BTreeSet<ChunkPos> = world
            .chunk_positions()
            .filter(|&pos| neighbours_ready(&world, pos))
            .filter(|&pos| {
                let padded = PaddedChunk::sample(pos, |p| block_or_air(&world, p));
                !mesh_greedy(&padded, &registry, &BlockAppearances::default()).is_empty()
            })
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(meshed, expected);
        assert_eq!(app.world().resource::<Assets<Mesh>>().len(), expected.len());
    }
}
