//! [`MeshQueue`]: the chunks waiting for a mesh, being meshed, or meshed and waiting for
//! upload, with the per-chunk counters of missing neighbours and the ready heap.
//!
//! Some fields are `pub(super)`: the parent's `run_meshing` records the uploads, and the
//! tests (`meshing/tests.rs`) look inside the queue.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};
use std::time::Duration;

use bevy::{
    prelude::*,
    tasks::{Task, futures::check_ready},
};
use game_sim::VoxelWorld;
use game_voxel::{BlockRegistry, ChunkPos};

use super::afar::Holes;
use super::attempts::{Attempts, Ending, Reason};
use super::pacing::{ViewPoint, next_upload_estimate};
use super::{known_empty, neighbours};
use crate::terrain::facing::order::Runs;
use crate::terrain::models::ModelMesh;

/// A chunk's Bevy meshes, built off the main thread, one per render bucket (ADR 0022 stage D):
/// `None` where the chunk has no visible face of that bucket.
#[derive(Default)]
pub struct BuiltMesh {
    pub opaque: Option<Mesh>,
    /// Where the runs of its indices end, if they are in runs (`terrain::facing`).
    pub opaque_runs: Option<Runs>,
    /// Faces of cutout blocks (leaves): drawn with the cutout material.
    pub cutout: Option<Mesh>,
    pub cutout_runs: Option<Runs>,
    /// Faces of translucent fluids (ADR 0047) and blocks, in blending order: drawn with the translucent
    /// material.
    pub translucent: Option<Mesh>,
    /// The free models of its blocks' looks (ADR 0076).
    pub models: Option<ModelMesh>,
    /// The vertices on the grid of the blocks (`vertex::on_the_grid`) of its opaque, cutout and
    /// translucent faces, counted here, off the main thread.
    pub on_the_grid: [usize; 3],
    /// Which of the chunk's faces see each other (cave culling, `super::super::sight`);
    /// `None`: forget it (the chunk left).
    pub sight: Option<game_voxel::chunk::FaceConnectivity>,
    /// Whether the holes of its blocks are closed; `None`: it has none to close.
    pub holes: Option<Holes>,
    /// When the moving parts it names were read (`super::super::moving::passages`).
    pub parts: u64,
    /// When the work began and ended (`game_profiler::now`); zeros when there was none.
    pub built: [u64; 2],
}

impl BuiltMesh {
    /// No visible face at all, and no connectivity: the chunk left.
    pub const NONE: Self = Self {
        opaque: None,
        opaque_runs: None,
        cutout: None,
        cutout_runs: None,
        translucent: None,
        models: None,
        on_the_grid: [0; 3],
        sight: None,
        holes: None,
        parts: 0,
        built: [0; 2],
    };

    /// No visible face, sight through it `sight` (a chunk [`super::known_empty`]).
    pub fn empty(sight: game_voxel::chunk::FaceConnectivity) -> Self {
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
/// A chunk has at most one live result: loading it again, or remeshing it synchronously, drops
/// its older task (dropping a `Task` cancels it, async-task 4.8) and the older finished mesh, so
/// a result sampled before a local edit is never shown over it. A change of the server or of the
/// light cancels nothing: the chunk is meshed again once its running mesh is shown, or a chunk
/// that never stops changing (a flowing fluid) would never show.
///
/// The chunks one server change shows on (`changes`) are started from one state of the world, in
/// one [`Self::take_ready`], and uploaded in one frame (`together`), never one before the other:
/// no hole shows between them.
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
    /// What the server changed and no mesh was started for yet.
    pub(super) changes: Vec<Change>,
    /// The way of each mesh, for the profiler.
    attempts: Attempts,
    /// The chunks started together, being meshed or waiting for the others: shown in one frame.
    pub(super) together: Vec<BTreeSet<ChunkPos>>,
    /// Tasks at once at most ([`Self::limit_in_flight`]).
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
    /// One task at once, until `run_meshing` says how many ([`Self::limit_in_flight`]).
    fn default() -> Self {
        Self::with_max_in_flight(1)
    }
}

/// Blocks changed by the server, which show on `chunks`.
#[derive(Debug)]
pub(super) struct Change {
    pub(super) chunks: BTreeSet<ChunkPos>,
    /// The number of its last light event (`light::worker`).
    through: u64,
    /// Its light landed: its chunks are queued.
    lit: bool,
}

/// What [`MeshQueue::take_ready`] hands out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NextChunk {
    /// Known to have no visible face: remove its mesh, no task.
    Empty(ChunkPos),
    /// Its 26 neighbours are loaded and a task slot is free: mesh it.
    Mesh(ChunkPos),
}

impl NextChunk {
    fn pos(self) -> ChunkPos {
        match self {
            Self::Empty(pos) | Self::Mesh(pos) => pos,
        }
    }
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
            changes: Vec::new(),
            attempts: Attempts::default(),
            together: Vec::new(),
            max_in_flight,
            last_uploads: 0,
            last_upload_time: Duration::ZERO,
            upload_estimate: Duration::ZERO,
            skipped: 0,
        }
    }

    /// At most `most` tasks at once from now on; those running past it finish.
    pub fn limit_in_flight(&mut self, most: usize) {
        self.max_in_flight = most.max(1);
    }

    /// Whether a chunk that could be meshed waits for a free task.
    pub fn is_behind(&self) -> bool {
        !self.ready.is_empty()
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
        self.requeue(pos, Reason::Arrival);
        for n in neighbours(pos) {
            if self.missing.contains_key(&n) {
                self.requeue(n, Reason::Neighbour);
            }
        }
    }

    /// Chunk `pos` was unloaded: forget its pending, running and finished work, and count it
    /// missing for its neighbours (a ready one waits again; its running task's result will be
    /// dropped at upload).
    pub fn chunk_unloaded(&mut self, pos: ChunkPos) {
        self.drop_work(pos, Ending::Unloaded);
        if self.missing.remove(&pos).is_none() {
            return;
        }
        for n in neighbours(pos) {
            if let Some(count) = self.missing.get_mut(&n) {
                *count = count.saturating_add(1);
                if self.ready.remove(n) {
                    self.attempts.not_ready(n);
                    self.waiting.insert(n);
                }
            }
        }
    }

    /// The light `pos`'s mesh reads changed (ADR 0042), a moving part it names got where it
    /// went (ADR 0059), or it is seen from nearer or farther (`super::afar`): a loaded chunk is
    /// meshed again, asynchronously, its old mesh shown meanwhile (the owner's choice of
    /// 2026-12-20).
    pub fn mesh_again(&mut self, pos: ChunkPos, reason: Reason) {
        if self.missing.contains_key(&pos) {
            self.attempts.wanted(pos, reason);
            self.fresh.insert(pos);
        }
    }

    /// The chunks being meshed, or meshed and not shown yet, in no order.
    pub fn on_their_way(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.in_flight.keys().chain(self.finished.keys()).copied()
    }

    /// The server changed blocks that show on `chunks`: meshed asynchronously, from one state of
    /// the world, once the light of event `through` is published ([`Self::light_landed`]), so
    /// they are drawn once, rightly lit; sooner when one of them is meshed for another reason.
    pub fn blocks_changed(&mut self, chunks: BTreeSet<ChunkPos>, through: u64) {
        self.changes.push(Change {
            chunks,
            through,
            lit: false,
        });
    }

    /// The light is published up to event `through`: queues the changes that waited for it.
    pub fn light_landed(&mut self, through: u64) {
        for change in &mut self.changes {
            if !change.lit && change.through <= through {
                change.lit = true;
                self.fresh.extend(&change.chunks);
                for &pos in &change.chunks {
                    self.attempts.wanted(pos, Reason::ServerChange);
                }
            }
        }
    }

    /// `pos` was just meshed synchronously: any older async work on it is stale, and what the
    /// server changed in it shows (the other chunks of that change follow).
    pub fn meshed_now(&mut self, pos: ChunkPos) {
        self.drop_work(pos, Ending::Edited);
    }

    fn drop_work(&mut self, pos: ChunkPos, ending: Ending) {
        self.attempts.give_up(pos, ending);
        self.fresh.remove(&pos);
        self.waiting.remove(&pos);
        self.ready.remove(pos);
        self.in_flight.remove(&pos);
        self.finished.remove(&pos);
        self.forget_changes(pos);
        self.together.retain_mut(|chunks| {
            chunks.remove(&pos);
            !chunks.is_empty()
        });
    }

    /// `pos` waits for no change any more: it shows them, or will when it is meshed at last.
    fn forget_changes(&mut self, pos: ChunkPos) {
        self.changes.retain_mut(|change| {
            change.chunks.remove(&pos);
            !change.chunks.is_empty()
        });
    }

    /// `pos` needs a (new) mesh: older work on it is stale, and it is classified again. The
    /// chunks it was to be shown with start again with it.
    pub(super) fn requeue(&mut self, pos: ChunkPos, reason: Reason) {
        let shown_with = self.together.iter().position(|set| set.contains(&pos));
        if let Some(set) = shown_with.map(|index| self.together.swap_remove(index)) {
            for &other in &set {
                self.requeue_alone(other, reason);
            }
            self.changes.push(Change {
                chunks: set,
                through: 0,
                lit: true,
            });
        } else {
            self.requeue_alone(pos, reason);
        }
    }

    fn requeue_alone(&mut self, pos: ChunkPos, reason: Reason) {
        self.attempts.finish(pos, Ending::Replaced);
        self.attempts.wanted(pos, reason);
        self.attempts.not_ready(pos);
        self.in_flight.remove(&pos);
        self.finished.remove(&pos);
        self.waiting.remove(&pos);
        self.ready.remove(pos);
        self.fresh.insert(pos);
    }

    /// The chunks to mesh with `pos`: those of every change it waits for, of the changes these
    /// wait for, and so on, so that no change shows on one chunk and not on another. At most
    /// `most` chunks, or one change's: what is left out keeps its change and is meshed after.
    fn changed_with(&self, pos: ChunkPos, most: usize) -> BTreeSet<ChunkPos> {
        let mut chunks = BTreeSet::from([pos]);
        loop {
            let before = chunks.len();
            for change in &self.changes {
                if !change.chunks.is_disjoint(&chunks)
                    && (before == 1 && chunks.len() == 1
                        || chunks.union(&change.chunks).count() <= most)
                {
                    chunks.extend(&change.chunks);
                }
            }
            if chunks.len() == before {
                return chunks;
            }
        }
    }

    /// Whether `pos` is being meshed, or meshed and waiting for the chunks to show with it.
    fn is_busy(&self, pos: ChunkPos) -> bool {
        self.in_flight.contains_key(&pos) || self.waits_for_others(pos)
    }

    /// Whether the next mesh of `pos` is to be shown with others' ([`Self::hold`]).
    pub fn waits_for_others(&self, pos: ChunkPos) -> bool {
        self.together.iter().any(|set| set.contains(&pos))
    }

    /// The mesh of `pos`, known without a task, shown with the chunks started with it.
    pub fn hold(&mut self, pos: ChunkPos, mesh: BuiltMesh) {
        self.finished.insert(pos, mesh);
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
    /// loaded area is never meshed. A chunk of a server's change comes with every chunk it is to
    /// be shown with (up to `most`), in one free slot; one still being meshed waits for it.
    /// `min_cos`: the cosine of the turn that re-ranks the ready chunks
    /// (`MeshingSettings::rerank_degrees`).
    pub fn take_ready(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        view: &ViewPoint,
        min_cos: f32,
        most: usize,
    ) -> Vec<NextChunk> {
        self.ready.sync(view, min_cos);
        // Classify what was queued since the last frame: a few lookups each.
        for pos in std::mem::take(&mut self.fresh) {
            if known_empty(world, registry, pos) || self.neighbours_loaded(pos) {
                self.waiting.remove(&pos);
                self.attempts.ready(pos);
                self.ready.insert(pos);
            } else {
                self.wait_for_neighbours(pos);
            }
        }
        let mut free = self.max_in_flight.saturating_sub(self.in_flight.len());
        let mut next = Vec::new();
        let mut busy = Vec::new();
        while let Some(pos) = self.ready.peek() {
            let chunks = self.changed_with(pos, most);
            if chunks.iter().any(|&pos| self.is_busy(pos)) {
                self.ready.take(pos);
                busy.push(pos);
                continue;
            }
            // Asked again of each: known empty when classified, one may have been replaced since.
            let (mut started, mut apart) = (Vec::new(), Vec::new());
            for &pos in &chunks {
                if known_empty(world, registry, pos) {
                    self.attempts.known_empty(pos);
                    started.push(NextChunk::Empty(pos));
                } else if self.neighbours_loaded(pos) {
                    started.push(NextChunk::Mesh(pos));
                } else {
                    apart.push(pos);
                }
            }
            let tasks = started
                .iter()
                .filter(|next| matches!(next, NextChunk::Mesh(_)))
                .count();
            if tasks > 0 && free == 0 {
                break;
            }
            free = free.saturating_sub(tasks);
            self.skipped += (started.len() - tasks) as u64;
            self.changes
                .retain(|change| !change.chunks.is_subset(&chunks));
            self.ready.take(pos);
            for pos in chunks {
                self.ready.remove(pos);
                self.finished.remove(&pos);
            }
            for pos in apart {
                self.wait_for_neighbours(pos);
            }
            if started.len() > 1 {
                self.together
                    .push(started.iter().map(|next| next.pos()).collect());
            }
            next.extend(started);
        }
        for pos in busy {
            self.ready.insert(pos);
        }
        next
    }

    /// `pos` cannot be meshed before a neighbour loads, if it is loaded at all: it will then be
    /// meshed from what the world holds, and no other chunk waits for it.
    fn wait_for_neighbours(&mut self, pos: ChunkPos) {
        if self.missing.contains_key(&pos) {
            self.waiting.insert(pos);
            self.attempts.not_ready(pos);
        } else {
            self.attempts.give_up(pos, Ending::Unloaded);
        }
        self.forget_changes(pos);
    }

    /// Tracks the meshing task of `pos`, replacing (cancelling) older work on it.
    pub fn start(&mut self, pos: ChunkPos, task: Task<BuiltMesh>) {
        self.finished.remove(&pos);
        self.attempts.started(pos);
        self.in_flight.insert(pos, task);
    }

    /// Moves completed tasks to the upload list, without waiting for the others.
    pub fn collect_finished(&mut self) {
        let (finished, attempts) = (&mut self.finished, &mut self.attempts);
        self.in_flight.retain(|&pos, task| match check_ready(task) {
            Some(mesh) => {
                attempts.collected(pos, mesh.built);
                finished.insert(pos, mesh);
                false
            }
            None => true,
        });
    }

    /// The finished meshes in upload order, first by [`ViewPoint::rank`], each with those it is
    /// shown with; a set still being meshed is left out. `run_meshing` takes them one by one
    /// ([`Self::take_finished`]), a set in one go, while its `UploadPacing` allows. Few: at most
    /// the tasks finished since the last frame and those the pacing left.
    pub fn upload_order(&self, view: &ViewPoint) -> Vec<Vec<ChunkPos>> {
        let whole = self
            .together
            .iter()
            .filter(|set| set.iter().all(|pos| self.finished.contains_key(pos)))
            .map(|set| set.iter().copied().collect());
        let alone = self
            .finished
            .keys()
            .filter(|&&pos| !self.waits_for_others(pos))
            .map(|&pos| vec![pos]);
        let mut ready: Vec<Vec<ChunkPos>> = whole.chain(alone).collect();
        ready.sort_by_cached_key(|set| set.iter().map(|&pos| view.rank(pos)).min());
        ready
    }

    /// The finished mesh of `pos`, if any, removed from the queue; the chunks shown with it
    /// ([`Self::upload_order`]) are to be taken in the same frame.
    pub fn take_finished(&mut self, pos: ChunkPos) -> Option<BuiltMesh> {
        self.together.retain(|set| !set.contains(&pos));
        self.finished.remove(&pos)
    }

    /// The mesh taken for `pos` ([`Self::take_finished`]) was put on screen, or not.
    pub(super) fn ended(&mut self, pos: ChunkPos, ending: Ending) {
        self.attempts.finish(pos, ending);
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

    /// Chunks waiting for a neighbour.
    pub fn waiting_len(&self) -> usize {
        self.waiting.len()
    }

    /// Nothing to mesh that could be meshed, nothing meshing or waiting for upload (chunks
    /// waiting for a neighbour aside).
    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.fresh.is_empty()
            && self.ready.is_empty()
            && self.in_flight.is_empty()
            && self.finished.is_empty()
            && self.changes.is_empty()
    }
}
