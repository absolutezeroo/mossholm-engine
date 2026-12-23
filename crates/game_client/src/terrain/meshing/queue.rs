//! [`MeshQueue`]: the chunks waiting for a mesh, being meshed, or meshed and waiting for
//! upload, with the per-chunk counters of missing neighbours and the ready heap.
//!
//! Some fields are `pub(super)`: the parent's `run_meshing` records the uploads, and the
//! tests (`meshing/tests.rs`) look inside the queue.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::time::Duration;

use bevy::{
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};
use game_sim::VoxelWorld;
use game_voxel::{BlockRegistry, ChunkPos};

use super::pacing::{ViewPoint, next_upload_estimate};
use super::{known_empty, neighbours};

/// A chunk's Bevy meshes, built off the main thread, one per render bucket (ADR 0022 stage D):
/// `None` where the chunk has no visible face of that bucket.
#[derive(Default)]
pub struct BuiltMesh {
    pub opaque: Option<Mesh>,
    /// Faces of cutout blocks (leaves): drawn with the cutout material.
    pub cutout: Option<Mesh>,
    /// Faces of translucent fluids (ADR 0047) and blocks, in blending order: drawn with the translucent
    /// material.
    pub translucent: Option<Mesh>,
    /// Which of the chunk's faces see each other (cave culling, `super::super::sight`);
    /// `None`: forget it (the chunk left).
    pub sight: Option<game_voxel::FaceConnectivity>,
    /// When the moving parts it names were read (`super::super::moving::passages`).
    pub parts: u64,
}

impl BuiltMesh {
    /// No visible face at all, and no connectivity: the chunk left.
    pub const NONE: Self = Self {
        opaque: None,
        cutout: None,
        translucent: None,
        sight: None,
        parts: 0,
    };

    /// No visible face, sight through it `sight` (a chunk [`super::known_empty`]).
    pub fn empty(sight: game_voxel::FaceConnectivity) -> Self {
        Self {
            sight: Some(sight),
            // It names none.
            parts: u64::MAX,
            ..Self::NONE
        }
    }
}

/// Chunks waiting for a mesh, being meshed, or meshed and waiting for upload.
///
/// A chunk has at most one live result: starting a new task for it, or remeshing it
/// synchronously, drops the older task (dropping a `Task` cancels it, async-task 4.8) and
/// the older finished mesh. So a result sampled before a change is never shown.
///
/// Readiness is incremental (stage 1 of
/// `research_notes/Rendering performance/view_distance_scaling.md`): every chunk the queue
/// was told is loaded ([`Self::chunk_loaded`]) has a counter of its in-world neighbours not
/// loaded, updated by each load and unload (26 hash lookups), so no chunk is ever re-checked
/// against its 26 neighbours in `VoxelWorld` (up to 27 times per chunk before). The chunks to
/// mesh are `fresh` (queued since the last [`Self::take_ready`], classified there),
/// `waiting` (a neighbour missing: never looked at until a neighbour loads) or `ready`, a
/// heap ranked by [`ViewPoint::rank`] and re-ranked only when the view point changes chunk or
/// turns past `MeshingSettings::rerank_degrees` (no sort of every pending chunk per frame).
#[derive(Resource)]
pub struct MeshQueue {
    /// Every chunk registered as loaded, with how many of its 26 neighbours inside the world
    /// are not: 0 means it can be meshed. Client-only map (never iterated).
    pub(super) missing: HashMap<ChunkPos, u8>,
    /// To mesh, not classified yet.
    pub(super) fresh: HashSet<ChunkPos>,
    /// To mesh, with a neighbour missing.
    pub(super) waiting: HashSet<ChunkPos>,
    /// To mesh, with every neighbour loaded (or known empty when classified).
    pub(super) ready: ReadyQueue,
    pub(super) in_flight: HashMap<ChunkPos, Task<BuiltMesh>>,
    pub(super) finished: HashMap<ChunkPos, BuiltMesh>,
    max_in_flight: usize,
    /// Meshes taken for upload in the last frame (`run_meshing`), for the debug graphs.
    pub(super) last_uploads: usize,
    /// Main-thread time of the last frame's uploads (`ChunkMeshes::apply`), for diagnostics.
    pub(super) last_upload_time: Duration,
    /// Running estimate of one upload's main-thread cost ([`next_upload_estimate`]).
    pub(super) upload_estimate: Duration,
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

/// The ready chunks, lowest [`ViewPoint::rank`] first: a set, and a heap with lazy deletion
/// (an entry whose chunk left the set, or a duplicate, is dropped when it reaches the top).
/// The heap's ranks are those of one view point, `view`; it is rebuilt from the set when the
/// view point moves enough ([`Self::sync`]), or when stale entries outnumber live ones.
#[derive(Default)]
pub(super) struct ReadyQueue {
    set: HashSet<ChunkPos>,
    heap: BinaryHeap<Reverse<(u64, i64, ChunkPos)>>,
    pub(super) view: Option<ViewPoint>,
}

impl ReadyQueue {
    fn insert(&mut self, pos: ChunkPos) {
        if self.set.insert(pos)
            && let Some(view) = &self.view
        {
            self.heap.push(Reverse(view.rank(pos)));
        }
    }

    fn remove(&mut self, pos: ChunkPos) -> bool {
        self.set.remove(&pos)
    }

    pub(super) fn len(&self) -> usize {
        self.set.len()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// Ranks from `view` from now on, re-ranking every ready chunk only if the view point
    /// changed chunk or bonus, or its forward turned by more than the angle whose cosine is
    /// `min_cos` (or the heap holds too many stale entries).
    fn sync(&mut self, view: &ViewPoint, min_cos: f32) {
        let stale = self.heap.len() > 2 * self.set.len() + 1024;
        let moved = self.view.is_none_or(|old| {
            old.center != view.center
                || old.bonus != view.bonus
                || (old.forward != view.forward && old.forward.dot(view.forward) < min_cos)
        });
        if !moved && !stale {
            return;
        }
        self.view = Some(*view);
        self.heap = self
            .set
            .iter()
            .map(|&pos| Reverse(view.rank(pos)))
            .collect();
    }

    /// The best ready chunk, without taking it.
    pub(super) fn peek(&mut self) -> Option<ChunkPos> {
        while let Some(&Reverse((_, _, pos))) = self.heap.peek() {
            if self.set.contains(&pos) {
                return Some(pos);
            }
            self.heap.pop();
        }
        None
    }

    /// Takes the chunk [`Self::peek`] returned.
    fn take(&mut self, pos: ChunkPos) {
        self.set.remove(&pos);
        // A duplicate entry of `pos`, if any, is dropped when it reaches the top.
        self.heap.pop();
    }
}

impl MeshQueue {
    pub fn with_max_in_flight(max_in_flight: usize) -> Self {
        Self {
            missing: HashMap::new(),
            fresh: HashSet::new(),
            waiting: HashSet::new(),
            ready: ReadyQueue::default(),
            in_flight: HashMap::new(),
            finished: HashMap::new(),
            max_in_flight,
            last_uploads: 0,
            last_upload_time: Duration::ZERO,
            upload_estimate: Duration::ZERO,
            skipped: 0,
        }
    }

    /// Chunk `pos` was loaded or replaced in `VoxelWorld`: it and its loaded neighbours
    /// (whose border it is) need a mesh, and their older async work is stale. Call it right
    /// after inserting the chunk, for every chunk inserted (whoever inserts it): the
    /// neighbour counters only know what this was told. A new chunk costs 26 hash lookups
    /// (its own counter, its neighbours' counters), a replaced one none.
    pub fn chunk_loaded(&mut self, pos: ChunkPos) {
        if !pos.is_in_world() {
            return;
        }
        if !self.missing.contains_key(&pos) {
            let mut absent = 0;
            for n in neighbours(pos) {
                match self.missing.get_mut(&n) {
                    Some(count) => *count = count.saturating_sub(1),
                    None if n.is_in_world() => absent += 1,
                    None => {}
                }
            }
            self.missing.insert(pos, absent);
        }
        self.requeue(pos);
        for n in neighbours(pos) {
            if self.missing.contains_key(&n) {
                self.requeue(n);
            }
        }
    }

    /// Chunk `pos` was unloaded: forget its pending, running and finished work, and count it
    /// missing for its neighbours (a ready one waits again; its running task's result will be
    /// dropped at upload).
    pub fn chunk_unloaded(&mut self, pos: ChunkPos) {
        self.meshed_now(pos);
        if self.missing.remove(&pos).is_none() {
            return;
        }
        for n in neighbours(pos) {
            if let Some(count) = self.missing.get_mut(&n) {
                *count = count.saturating_add(1);
                if self.ready.remove(n) {
                    self.waiting.insert(n);
                }
            }
        }
    }

    /// The light `pos`'s mesh reads changed (ADR 0042), or a moving part it names got where it
    /// went (ADR 0059): a loaded chunk is meshed again, asynchronously, its old mesh shown
    /// meanwhile (the owner's choice of 2026-12-20).
    pub fn mesh_again(&mut self, pos: ChunkPos) {
        if self.missing.contains_key(&pos) {
            self.requeue(pos);
        }
    }

    /// `pos` was just meshed synchronously: any older async work on it is stale.
    pub fn meshed_now(&mut self, pos: ChunkPos) {
        self.fresh.remove(&pos);
        self.waiting.remove(&pos);
        self.ready.remove(pos);
        self.in_flight.remove(&pos);
        self.finished.remove(&pos);
    }

    /// `pos` needs a (new) mesh: older work on it is stale, and it is classified again.
    pub(super) fn requeue(&mut self, pos: ChunkPos) {
        self.in_flight.remove(&pos);
        self.finished.remove(&pos);
        self.waiting.remove(&pos);
        self.ready.remove(pos);
        self.fresh.insert(pos);
    }

    /// Whether `pos` is loaded with its 26 neighbours (those inside the world), by the
    /// counters: what [`super::neighbours_ready`] says, without its 27 lookups in `VoxelWorld`.
    pub fn neighbours_loaded(&self, pos: ChunkPos) -> bool {
        self.missing.get(&pos) == Some(&0)
    }

    /// Takes the chunks that can be handled now, first by [`ViewPoint::rank`] (nearest, with
    /// a bonus in front of the camera): a chunk [`known_empty`] whatever its neighbours and
    /// without a task slot, a chunk whose 26 neighbours are loaded while a task slot is free.
    /// Stops at the first chunk that is ready but finds no free slot: the lower-ranked ones
    /// wait for the next frame. A chunk with a missing neighbour waits, untouched, until that
    /// neighbour loads ([`Self::chunk_loaded`] queues it again), so the outer ring of the
    /// loaded area is never meshed. `min_cos`: the cosine of the turn that re-ranks the ready
    /// chunks (`MeshingSettings::rerank_degrees`).
    pub fn take_ready(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        view: &ViewPoint,
        min_cos: f32,
    ) -> Vec<NextChunk> {
        self.ready.sync(view, min_cos);
        // Classify what was queued since the last frame: a few lookups each.
        for pos in std::mem::take(&mut self.fresh) {
            if known_empty(world, registry, pos) || self.neighbours_loaded(pos) {
                self.ready.insert(pos);
            } else if self.missing.contains_key(&pos) {
                self.waiting.insert(pos);
            }
            // Else: not loaded (any more), nothing to mesh.
        }
        let mut free = self.max_in_flight.saturating_sub(self.in_flight.len());
        let mut ready = Vec::new();
        while let Some(pos) = self.ready.peek() {
            if known_empty(world, registry, pos) {
                self.skipped += 1;
                ready.push(NextChunk::Empty(pos));
            } else if !self.neighbours_loaded(pos) {
                // Known empty when classified, no longer (replaced since): wait like any.
                if self.missing.contains_key(&pos) {
                    self.waiting.insert(pos);
                }
            } else if free > 0 {
                free -= 1;
                ready.push(NextChunk::Mesh(pos));
            } else {
                break;
            }
            self.ready.take(pos);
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
    /// them one by one ([`Self::take_finished`]) while its `UploadPacing` allows. Few: at
    /// most the tasks finished since the last frame and those the pacing left.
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
    pub(super) fn record_upload(&mut self, sample: Duration) {
        self.upload_estimate = next_upload_estimate(self.upload_estimate, sample);
    }

    /// A chunk of the edit path was found [`known_empty`] (`ChunkMeshes::remesh_now`).
    pub fn count_skipped(&mut self) {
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

    /// Chunks (to mesh once ready, being meshed, meshed and waiting for upload), for the
    /// debug overlay. The first count leaves out the chunks waiting for a neighbour (the
    /// outer ring of the loaded area, which never gets one): what the pipeline still has to
    /// do.
    pub fn counts(&self) -> (usize, usize, usize) {
        (
            self.fresh.len() + self.ready.len(),
            self.in_flight.len(),
            self.finished.len(),
        )
    }

    /// Nothing to mesh that could be meshed, nothing meshing or waiting for upload (chunks
    /// waiting for a neighbour aside).
    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.fresh.is_empty()
            && self.ready.is_empty()
            && self.in_flight.is_empty()
            && self.finished.is_empty()
    }
}
