//! The light's worker (ADR 0042 amendment of 2026-12-21): every write of the client's world
//! goes through [`LightWorker`], which writes it and numbers the event the light needs; once a
//! frame the events go to the engine, inline (headless tests: deterministic, in the frame) or
//! on the light thread (the game: never on the frame), and its results come back without
//! waiting.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use bevy::prelude::*;
use crossbeam_channel::{Receiver, Sender, TryRecvError};
use game_profiler::{Journey, MAX_STAGES, Measure, Trip, now};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, chunk::ColumnMask,
};
use game_work::Places;

use super::engine::{LightEngine, LightEvent, LightResult};
use crate::terrain::meshing::Together;
use crate::terrain::moving::passages::CellWritten;
use crate::terrain::places::WorkPlaces;

/// The chunks the server sends, until they can be meshed: waiting to be applied, then for their
/// light.
static ARRIVALS: Journey = Journey::new(
    "chunk arrival",
    &["inbox", "light"],
    &["sent"],
    &["lit", "sent again", "unloaded"],
);
const LIT: u8 = 0;
const SENT_AGAIN: u8 = 1;
const UNLOADED: u8 = 2;

/// The light thread's work between two results it publishes.
static BATCH: Measure = Measure::new("light.batch");

/// Where the light runs: the game's windowed client on its own thread, everything headless
/// inline in the frame (the same engine, deterministic tests).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightMode {
    #[default]
    Inline,
    Thread,
}

/// The light thread died (a panic): the session's light can no longer follow its blocks.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("the light thread stopped")]
pub struct LightThreadDied;

/// The session's light worker: what was sent, what came back, and the chunks waiting for it.
/// Reset with the session (its thread stops).
#[derive(Resource, Default)]
pub struct LightWorker {
    /// This frame's events, not yet handed to the engine.
    outbox: Vec<LightEvent>,
    /// The number of the last event sent (events are numbered from 1).
    sent: u64,
    /// The number of the last event the published light covers.
    through: u64,
    /// The chunks stored whose arrival's light is not published yet: they are meshed only once it
    /// is (their neighbours would read them dark).
    awaiting: HashMap<ChunkPos, Arrival>,
    /// Chunks whose blocks the local player changed, shown at once in their frame, each with the
    /// number of the event that changed them: remeshed together when that event's light is
    /// published.
    urgent: Vec<Urgent>,
    /// Chunks to remesh in this frame alone, for blocks whose copies leave or get there.
    copies: BTreeSet<ChunkPos>,
    /// Chunks whose blocks the server changed this frame, not yet told to the mesh queue.
    changed: Vec<(u64, BTreeSet<ChunkPos>)>,
    /// The cells whose block changed since the last exchange: every write comes through here, so
    /// what moves in a block's look follows them too (ADR 0059).
    written: Vec<CellWritten>,
    backend: Backend,
}

/// A chunk stored, whose light is not published yet.
struct Arrival {
    /// The number of its event.
    sent: u64,
    /// When it was received and stored, for the profiler.
    received: u64,
    stored: u64,
}

impl Arrival {
    fn ended(&self, pos: ChunkPos, ending: u8) {
        let mut moments = [0; MAX_STAGES + 1];
        [moments[0], moments[1], moments[2]] = [self.received, self.stored, now()];
        ARRIVALS.ended(Trip {
            item: [pos.x, pos.y, pos.z],
            reason: 0,
            ending,
            moments,
        });
    }
}

struct Urgent {
    through: u64,
    chunks: BTreeSet<ChunkPos>,
    /// Already shown with the light the mirror held then.
    shown: bool,
}

#[derive(Default)]
enum Backend {
    #[default]
    Idle,
    Inline(Box<LightEngine>),
    Thread(LightThread),
    Dead,
}

/// What a frame learnt from the worker.
#[derive(Default)]
pub struct Landed {
    /// The published results, in order.
    pub results: Vec<LightResult>,
    /// The chunks whose arrival's light is now published (and still held): ready to mesh.
    pub arrived: Vec<ChunkPos>,
    /// The chunks to remesh in this frame, together: blocks the local player changed (shown at
    /// once) or changed blocks whose light just landed.
    pub now: BTreeSet<ChunkPos>,
    /// The chunks the server changed, each set to be shown in one frame, with the number of its
    /// last event: to mesh off the frame once its light is published.
    pub changed: Vec<(u64, BTreeSet<ChunkPos>)>,
    /// The number of the last event the published light covers.
    pub through: u64,
    /// The cells whose block changed, in order.
    pub written: Vec<CellWritten>,
}

impl LightWorker {
    /// Stores a chunk from the server in `world` and tells the light: an arrival, or only a
    /// new open mask when every layer is the one held (a server sending one
    /// chunk again and again costs a comparison, never a relight). True for an arrival.
    pub fn store_chunk(
        &mut self,
        world: &mut VoxelWorld,
        pos: ChunkPos,
        blocks: ChunkStorage,
        seconds: Option<ChunkStorage>,
        fluids: Option<ChunkStorage>,
        sky: ColumnMask,
    ) -> bool {
        let same = world.chunk(pos) == Some(&blocks)
            && world.second_layer(pos).map(|layer| &**layer) == seconds.as_ref()
            && world.fluid_layer(pos).map(|layer| &**layer) == fluids.as_ref();
        if same {
            self.send(LightEvent::SetSky { pos, sky });
            return false;
        }
        let blocks = Arc::new(blocks);
        let seconds = seconds.map(Arc::new);
        let fluids = fluids.map(Arc::new);
        match &seconds {
            Some(seconds) => world.insert_chunk_with_parts(pos, blocks.clone(), seconds.clone()),
            None => world.insert_chunk(pos, blocks.clone()),
        };
        if let Some(fluids) = &fluids {
            world.insert_fluid_layer(pos, fluids.clone());
        }
        self.send(LightEvent::Arrive {
            pos,
            blocks,
            seconds,
            fluids,
            sky,
        });
        let (sent, stored) = (self.sent, now());
        let arrival = Arrival {
            sent,
            received: stored,
            stored,
        };
        if let Some(older) = self.awaiting.insert(pos, arrival) {
            older.ended(pos, SENT_AGAIN);
        }
        true
    }

    /// The chunk just stored at `pos` had been received at `at` (`game_profiler::now`).
    pub fn received(&mut self, pos: ChunkPos, at: u64) {
        if let Some(arrival) = self.awaiting.get_mut(&pos) {
            arrival.received = arrival.received.min(at);
        }
    }

    /// The chunks stored whose light is not published yet.
    pub fn awaiting_len(&self) -> usize {
        self.awaiting.len()
    }

    /// A held chunk's open mask is now `sky` (`SkyChanged`).
    pub fn set_sky(&mut self, pos: ChunkPos, sky: ColumnMask) {
        self.send(LightEvent::SetSky { pos, sky });
    }

    /// Writes `cell` and its `fluid` (air for none) at `pos` in `world` (a held chunk only) and
    /// tells the light.
    pub fn write(&mut self, world: &mut VoxelWorld, pos: BlockPos, cell: Cell, fluid: BlockId) {
        if let Some(old) = world.set_cell(pos, cell) {
            world.set_fluid(pos, fluid);
            let new = cell;
            self.written(CellWritten { pos, old, new }, fluid);
        }
    }

    /// `cell` was written with its `fluid` by the shared simulation's edit rules (a prediction).
    pub fn written(&mut self, cell: CellWritten, fluid: BlockId) {
        self.send(LightEvent::Cell {
            pos: cell.pos,
            cell: cell.new,
            fluid,
        });
        if cell.old != cell.new {
            self.written.push(cell);
        }
    }

    /// Removes chunk `pos` from `world` and tells the light.
    pub fn remove_chunk(&mut self, world: &mut VoxelWorld, pos: ChunkPos) {
        world.remove_chunk(pos);
        if let Some(arrival) = self.awaiting.remove(&pos) {
            arrival.ended(pos, UNLOADED);
        }
        self.send(LightEvent::Leave { pos });
    }

    /// `chunks` show blocks the local player changed: remeshed in this frame, and again when the
    /// light of the events sent so far is published.
    pub fn show_now(&mut self, chunks: impl IntoIterator<Item = ChunkPos>) {
        let chunks: BTreeSet<ChunkPos> = chunks.into_iter().collect();
        if !chunks.is_empty() {
            self.urgent.push(Urgent {
                through: self.sent,
                chunks,
                shown: false,
            });
        }
    }

    /// `chunks` show blocks whose copies leave or get there (`terrain::fall::columns`, a bounded
    /// number): remeshed in this frame. Where their light changes, once it is published, they are
    /// meshed off the frame, as every other chunk it reaches.
    pub fn show_copies(&mut self, chunks: impl IntoIterator<Item = ChunkPos>) {
        self.copies.extend(chunks);
    }

    /// `chunks` show blocks the server changed: meshed off the frame, each set shown in one
    /// frame, once the light of the events sent so far is published.
    pub fn show_together(&mut self, chunks: Together) {
        let through = self.sent;
        self.changed
            .extend(chunks.into_sets().map(|set| (through, set)));
    }

    /// The events sent but not yet covered by published light.
    #[must_use]
    pub fn backlog(&self) -> u64 {
        self.sent - self.through
    }

    fn send(&mut self, event: LightEvent) {
        self.sent += 1;
        self.outbox.push(event);
    }

    /// Hands the frame's events to the engine and takes what it published, never waiting;
    /// then what the frame must mesh. `Err` once the light thread died.
    pub fn exchange(
        &mut self,
        mode: LightMode,
        registry: &BlockRegistry,
        places: &WorkPlaces,
    ) -> Result<Landed, LightThreadDied> {
        if matches!(self.backend, Backend::Idle) {
            let engine = LightEngine::new(Arc::new(registry.clone()));
            self.backend = match mode {
                LightMode::Inline => Backend::Inline(Box::new(engine)),
                LightMode::Thread => {
                    Backend::Thread(LightThread::spawn(engine, Arc::clone(&places.0)))
                }
            };
        }
        let events = std::mem::take(&mut self.outbox);
        let mut landed = Landed {
            written: std::mem::take(&mut self.written),
            now: std::mem::take(&mut self.copies),
            ..Landed::default()
        };
        match &mut self.backend {
            // Reported once, when it died: the session is ending.
            Backend::Idle | Backend::Dead => return Ok(landed),
            Backend::Inline(engine) => {
                if !events.is_empty() {
                    for event in events {
                        engine.apply(event);
                    }
                    landed.results.push(engine.finish(self.sent));
                }
            }
            Backend::Thread(thread) => {
                let sent = if events.is_empty() {
                    Ok(())
                } else {
                    thread.send(Batch {
                        events,
                        through: self.sent,
                    })
                };
                if sent
                    .and_then(|()| thread.receive(&mut landed.results))
                    .is_err()
                {
                    self.backend = Backend::Dead;
                    return Err(LightThreadDied);
                }
            }
        }
        if let Some(last) = landed.results.last() {
            self.through = last.through;
        }
        let through = self.through;
        landed.through = through;
        landed.changed = std::mem::take(&mut self.changed);
        self.awaiting.retain(|&pos, arrival| {
            let lit = arrival.sent <= through;
            if lit {
                arrival.ended(pos, LIT);
                landed.arrived.push(pos);
            }
            !lit
        });
        let relit: BTreeSet<ChunkPos> = landed
            .results
            .iter()
            .flat_map(|result| result.remesh.iter().copied())
            .collect();
        self.urgent.retain_mut(|urgent| {
            if urgent.through <= through {
                // The block was shown already: only a light that changed needs a new mesh.
                if urgent.shown {
                    landed.now.extend(urgent.chunks.intersection(&relit));
                } else {
                    landed.now.extend(&urgent.chunks);
                }
                false
            } else {
                if !urgent.shown {
                    landed.now.extend(&urgent.chunks);
                    urgent.shown = true;
                }
                true
            }
        });
        Ok(landed)
    }
}

/// The events of one frame, and the number of its last.
struct Batch {
    events: Vec<LightEvent>,
    through: u64,
}

/// The light thread: it owns the engine; dropping this stops it (it does not finish a dead
/// session's backlog) and never waits for it.
struct LightThread {
    events: Sender<Batch>,
    results: Receiver<LightResult>,
    stop: Arc<AtomicBool>,
    _handle: Option<JoinHandle<()>>,
}

impl LightThread {
    fn spawn(engine: LightEngine, places: Arc<Places>) -> Self {
        let (events, inbox) = crossbeam_channel::unbounded::<Batch>();
        let (outbox, results) = crossbeam_channel::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("light".to_owned())
            .spawn(move || run(engine, &inbox, &outbox, &flag, &places))
            .inspect_err(|error| {
                // The closure, and the results' sender with it, is gone: the first exchange
                // finds the thread dead and the session ends.
                error!(%error, "cannot start the light thread");
            })
            .ok();
        Self {
            events,
            results,
            stop,
            _handle: handle,
        }
    }

    fn send(&self, batch: Batch) -> Result<(), LightThreadDied> {
        self.events.send(batch).map_err(|_| LightThreadDied)
    }

    /// Every result published so far, never waiting.
    fn receive(&self, into: &mut Vec<LightResult>) -> Result<(), LightThreadDied> {
        loop {
            match self.results.try_recv() {
                Ok(result) => into.push(result),
                Err(TryRecvError::Empty) => return Ok(()),
                // Only the thread's end drops its sender while this is held: a panic.
                Err(TryRecvError::Disconnected) => return Err(LightThreadDied),
            }
        }
    }
}

impl Drop for LightThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The light thread's loop: the batches are applied in order, and a result is published as soon as
/// the frame has taken the one before, so that a flood of arrivals reaches the screen frame after
/// frame instead of all at once when it ends. No chunk is meshed before its light is published, so
/// the light never waits for a place: it takes one from the rest of the work behind the frame.
fn run(
    engine: LightEngine,
    inbox: &Receiver<Batch>,
    outbox: &Sender<LightResult>,
    stop: &AtomicBool,
    places: &Places,
) {
    let mut work = LightWork {
        engine,
        outbox,
        applied: 0,
        published: 0,
        began: 0,
    };
    while let Ok(first) = inbox.recv() {
        let _place = places.take();
        work.began = now();
        let mut batch = Some(first);
        while let Some(Batch { events, through }) = batch {
            let divisible = may_be_cut(&events);
            let mut left = events.len() as u64;
            for event in events {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                work.engine.apply(event);
                left -= 1;
                work.applied = through - left;
                if (divisible || left == 0) && outbox.is_empty() && !work.publish() {
                    return;
                }
            }
            batch = inbox.try_recv().ok();
        }
        // What was applied since the last result: no other event is waiting.
        if !work.publish() {
            return;
        }
    }
}

/// What the light thread did, and has not published yet.
struct LightWork<'a> {
    engine: LightEngine,
    outbox: &'a Sender<LightResult>,
    /// The numbers of the last event applied, and of the last one published.
    applied: u64,
    published: u64,
    /// When the work not published yet began, for the profiler.
    began: u64,
}

impl LightWork<'_> {
    /// Publishes what the events applied since the last result changed, if there are any. False
    /// once nobody listens.
    fn publish(&mut self) -> bool {
        if self.applied == self.published {
            return true;
        }
        self.published = self.applied;
        let result = self.engine.finish(self.applied);
        let ended = now();
        BATCH.record(self.began, ended);
        self.began = ended;
        self.outbox.send(result).is_ok()
    }
}

/// Whether light may be published between two of a frame's events. Not when it writes cells: the
/// chunks one change shows on are shown in one frame, so its light is published whole.
fn may_be_cut(events: &[LightEvent]) -> bool {
    !events
        .iter()
        .any(|event| matches!(event, LightEvent::Cell { .. }))
}

#[cfg(test)]
mod tests;
