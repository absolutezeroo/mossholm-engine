//! Block updates (ADR 0033, ADR 0029): a block that needs a support breaks when
//! the neighbour across its needed face stops offering a support covering its needed area
//! (`BlockRegistry::stands_on`: the same rule as placing). Event-driven: every
//! applied change queues the neighbours whose needed face touches it (`dependents`: the cell
//! above for a block standing on the floor, the cell in front for a wall mount, the parts beside it
//! of a block of several cells, ADR 0056), and the
//! server checks at most `block_updates_per_tick` queued cells a tick
//! (`edit::FrameEdits::settle`). Nothing sweeps the loaded world (INV-30): the cost follows the
//! changes players make.
//!
//! What breaks leaves another block in its place when its type says so (ADR 0033, amendment of
//! 2026-12-23, [`game_voxel::registry::Loss::Unsupported`]) and that one stands there with no player in it.
//!
//! A break is a change like an edit: the chunk marked modified, its cached message bumped, a
//! journal row in the tick's commit, a `BlockChanged` to the clients holding the chunk; and it
//! queues the cells standing on it in turn, so a column of supported blocks falls one cell per
//! check.
//! However many of its blocks broke, a chunk is only marked stale: its cached bytes are encoded
//! again when somebody needs them (`world/stale.rs`).
//!
//! A check answers three ways (`support_of`, ADR 0038): the block stands, it lost its support,
//! or the cell across its needed face is not known yet. Never break on a guess: a cell waiting
//! for an unloaded neighbour is parked against that chunk ([`SupportCatchUp::park`]) and
//! judged when it loads. The checks owed by a chunk that loads (its interior cells already
//! unsupported, its borders once both sides are known; `game_voxel::chunk::scan_supports` in the
//! acquire task) are caught up the same way, after the queue, at most
//! `support_catch_up_per_tick` a tick: a queue or a stop that lost a check loses nothing for
//! good, since the next load of the chunk rebuilds what it owes. One exception: a block
//! that spans is never judged by a load, and waits for the next change near it.

mod chunks;
mod counters;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bevy::prelude::*;
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, BlockRegistry, ChunkPos, Face, LocalPos, chunk::SupportScan};

pub(crate) use chunks::ArrivesIn;
pub use chunks::ChunkOwes;
pub use counters::BlockCounters;

/// Least `block_updates_per_tick`: one for a block whose turn has come, one for the queue.
pub const MIN_BLOCK_UPDATES_PER_TICK: usize = 2;
/// Default of `block_updates_per_tick`.
pub const DEFAULT_BLOCK_UPDATES_PER_TICK: usize = 256;
/// Code ceiling of `block_updates_per_tick`.
pub const MAX_BLOCK_UPDATES_PER_TICK: usize = 4096;
/// Most cells waiting in the queue; past it a new one goes to the catch-up instead (judged
/// under its own budget, never lost) and is counted. A safety bound only: the queue grows by
/// at most six cells per change (`dependents`) and the blocks over nothing around it that span
/// ([`super::FallRules`]), and changes are rate limited per player.
pub const MAX_QUEUED_BLOCK_UPDATES: usize = 65_536;

/// Default of `support_catch_up_per_tick` (ADR 0038): owed checks judged per tick, a
/// placeholder until a load test measures it.
pub const DEFAULT_SUPPORT_CATCH_UP_PER_TICK: usize = 256;
/// Code ceiling of `support_catch_up_per_tick`.
pub const MAX_SUPPORT_CATCH_UP_PER_TICK: usize = 4096;

/// The cells to check, in the order their changes happened, each once.
#[derive(Component, Default, Debug)]
pub struct BlockUpdates {
    queue: VecDeque<BlockPos>,
    queued: BTreeSet<BlockPos>,
    /// Blocks broken for want of a support, since the start.
    pub broken: u64,
    /// Cells past the queue's bound, handed to the catch-up, since the start.
    pub dropped: u64,
    /// Breaks not made because they would have modified a new chunk past
    /// `max_modified_chunks` (the cell is held until a modified chunk unloads), since the start.
    pub capped: u64,
    warned_full: bool,
    /// The checks owed by loaded chunks and the cells waiting for an unloaded neighbour (ADR
    /// 0038): a structure and a budget of their own, after the queue's.
    pub catch_up: SupportCatchUp,
    /// How fluids flow, and their turns to come (ADR 0047): a schedule and a budget of its own.
    pub flow: super::FlowUpdates,
    /// Changes blocks are owed at a later tick (ADR 0052): a budget of its own too.
    pub scheduled: super::ScheduledChanges,
    /// The blocks that come down when nothing is under them (ADR 0045): judged from
    /// this queue and the catch-up, within their budgets.
    pub falls: super::FallUpdates,
    /// The blocks that push others (ADR 0057): judged as those that come down.
    pub pushes: super::PushUpdates,
    /// What blocks answer to what happens to them (ADR 0058): a budget of its own.
    pub responses: super::ResponseUpdates,
    /// The blocks that change by themselves as time passes (ADR 0053): budgets of their
    /// own.
    pub timed: super::TimedUpdates,
    /// The cells that the blocks around them take (ADR 0060): budgets of their own.
    pub spreads: super::SpreadUpdates,
    /// The carriers of signals to look at (ADR 0075): a budget of its own.
    pub signals: super::SignalUpdates,
    /// The blocks that count what is around them, as many a tick as those that answer.
    pub senses: super::SenseUpdates,
    /// The cores of the structures players build (ADR 0094): a budget of its own.
    pub matches: super::MatchUpdates,
    /// The networks of connected blocks: kept as cells change and chunks come and go.
    pub networks: super::networks::Networks,
    /// The blocks that move stacks by themselves (ADR 0095): the item system's budget.
    pub movers: super::MoverUpdates,
    /// The blocks that keep a fluid, and those that move it (ADR 0098): a budget of its own.
    pub reservoirs: super::ReservoirUpdates,
}

/// Where a cell waits to be judged, so under whose budget.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Judges {
    /// The queue: what follows from a change of the frame.
    Queue,
    /// The catch-up (ADR 0038): what follows from a chunk that loaded, never ahead of the
    /// queue.
    CatchUp,
}

/// What a support check found (ADR 0038).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Support {
    /// Nothing to judge: no block known there, a block nothing needs to hold, or one held from
    /// outside the world alone (never a reason to break).
    Nothing,
    /// The neighbour across each needed face holds it.
    Stands,
    /// A neighbour across a needed face is known and does not hold it: it breaks.
    Lost,
    /// None does not hold it, but one is in a chunk not loaded: judged when that one loads.
    Unknown(ChunkPos),
}

/// The checks owed by loaded chunks and the cells waiting for a chunk to load (ADR 0038), in
/// a fixed order (`BTreeMap`s: a chunk then its cells), each cell once. Its sizes are kept up
/// to date as it changes, so reading them costs nothing (INV-30).
#[derive(Default, Debug)]
pub struct SupportCatchUp {
    /// Cells to judge, by chunk.
    candidates: BTreeMap<ChunkPos, BTreeSet<LocalPos>>,
    /// Cells waiting for the chunk across their needed face, or the one that may hold them by
    /// their side, by that chunk: one of the 26 around theirs.
    waiting: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// Cells whose break the modified-chunk cap refused, by chunk: a chunk's cells are judged
    /// again when a modified chunk unloads and frees one place, never on a timer.
    held: BTreeMap<ChunkPos, BTreeSet<LocalPos>>,
    candidate_count: usize,
    waiting_count: usize,
    held_count: usize,
    /// Owed checks judged, since the start: flat while the world idles.
    pub checks: u64,
    /// Blocks broken by a caught-up check, since the start.
    pub breaks: u64,
    /// Cells parked for an unknown neighbour, since the start.
    pub parked: u64,
}

impl SupportCatchUp {
    /// A chunk entered the world with the checks it owes (`scan`): its interior cells already
    /// unsupported become candidates, and for each face (in `Face::ALL` order) its border
    /// cells become candidates when the neighbour is loaded (`loaded`), wait for it when it
    /// may still load, or are dropped when it never will (`never_loads`: outside the world, or
    /// a chunk the server will never have). The cells of neighbours waiting for this chunk
    /// become candidates too: a border is judged on both sides once both are known.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        scan: &SupportScan,
        loaded: impl Fn(ChunkPos) -> bool,
        never_loads: impl Fn(ChunkPos) -> bool,
    ) {
        for &local in &scan.unsupported {
            self.add(chunk.block(local));
        }
        for face in Face::ALL {
            let cells = scan.border(face);
            if cells.is_empty() {
                continue;
            }
            let neighbour = chunk.adjacent(face);
            if never_loads(neighbour) {
                continue;
            }
            for &local in cells {
                let pos = chunk.block(local);
                if loaded(neighbour) {
                    self.add(pos);
                } else {
                    self.park(pos, neighbour);
                }
            }
        }
        if let Some(cells) = self.waiting.remove(&chunk) {
            self.waiting_count = self.waiting_count.saturating_sub(cells.len());
            for pos in cells {
                self.add(pos);
            }
        }
    }

    /// `pos` is to be judged.
    pub(crate) fn add(&mut self, pos: BlockPos) {
        let (chunk, local) = pos.split();
        if self.candidates.entry(chunk).or_default().insert(local) {
            self.candidate_count += 1;
        }
    }

    /// `pos` waits for `chunk`, the chunk across its needed face, to load.
    pub(crate) fn park(&mut self, pos: BlockPos, chunk: ChunkPos) {
        if self.waiting.entry(chunk).or_default().insert(pos) {
            self.waiting_count += 1;
            self.parked = self.parked.saturating_add(1);
        }
    }

    /// `pos` broke against the modified-chunk cap: held until a modified chunk unloads.
    pub(crate) fn hold(&mut self, pos: BlockPos) {
        let (chunk, local) = pos.split();
        if self.held.entry(chunk).or_default().insert(local) {
            self.held_count += 1;
        }
    }

    /// `places` modified chunks unloaded and freed their places under the cap: the held cells
    /// of as many chunks (the first ones) are judged again; the others stay held. A break
    /// takes one place per chunk, so judging more would only hold them again.
    pub(crate) fn release_held(&mut self, places: usize) {
        for _ in 0..places {
            let Some((chunk, cells)) = self.held.pop_first() else {
                return;
            };
            self.held_count = self.held_count.saturating_sub(cells.len());
            for local in cells {
                self.add(chunk.block(local));
            }
        }
    }

    /// The next cell to judge: the first chunk's first cell.
    pub(crate) fn next(&mut self) -> Option<BlockPos> {
        let mut entry = self.candidates.first_entry()?;
        let chunk = *entry.key();
        let local = entry.get_mut().pop_first();
        if entry.get().is_empty() {
            entry.remove();
        }
        let local = local?;
        self.candidate_count = self.candidate_count.saturating_sub(1);
        Some(chunk.block(local))
    }

    /// `chunk` left the world: its candidates and held cells go (its next load rebuilds them,
    /// but for blocks that span), and so do its cells waiting for a neighbour; the neighbours'
    /// cells waiting for it keep waiting.
    pub(crate) fn unloaded(&mut self, chunk: ChunkPos) {
        if let Some(cells) = self.candidates.remove(&chunk) {
            self.candidate_count = self.candidate_count.saturating_sub(cells.len());
        }
        if let Some(cells) = self.held.remove(&chunk) {
            self.held_count = self.held_count.saturating_sub(cells.len());
        }
        // A roof may wait for a chunk past a corner.
        for neighbour in chunk.neighbourhood() {
            if let Some(cells) = self.waiting.get_mut(&neighbour) {
                let before = cells.len();
                cells.retain(|pos| pos.chunk() != chunk);
                self.waiting_count = self.waiting_count.saturating_sub(before - cells.len());
                if cells.is_empty() {
                    self.waiting.remove(&neighbour);
                }
            }
        }
    }

    /// Cells to judge.
    pub fn candidates(&self) -> usize {
        self.candidate_count
    }

    /// Cells waiting for a chunk to load.
    pub fn waiting(&self) -> usize {
        self.waiting_count
    }

    /// Cells held by the modified-chunk cap.
    pub fn held(&self) -> usize {
        self.held_count
    }
}

impl BlockUpdates {
    /// None yet, of another realm: its networks are counted with these.
    pub(crate) fn beside(&self) -> Self {
        Self {
            networks: self.networks.beside(),
            ..Self::default()
        }
    }

    /// The block at `pos` changed: queue the cells its change may leave without a support, and
    /// itself when it is one that falls.
    pub(crate) fn changed(&mut self, world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) {
        for cell in dependents(world, registry, pos) {
            self.push(cell);
        }
        self.push_falling(world, registry, &[pos]);
    }

    /// The blocks at `changed` did: queue each when it is one that falls, the one above, and
    /// those they may have held by their side.
    pub(crate) fn push_falling(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        changed: &[BlockPos],
    ) {
        for &pos in changed {
            for at in [pos, Face::PosY.neighbor(pos)] {
                self.owe_falling(world, at, Judges::Queue);
            }
        }
        self.owe_leaning(world, registry, changed, Judges::Queue);
    }

    /// The blocks over nothing that what was at `changed` may have held by their side are to be
    /// judged by `judges`.
    pub(crate) fn owe_leaning(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        changed: &[BlockPos],
        judges: Judges,
    ) {
        let read = |at| world.cell(at).zip(world.fluid(at));
        for at in self.falls.rules.leaning(registry, changed, read) {
            self.owe(at, judges);
        }
    }

    /// The block at `pos` is to be judged by `judges` when it is one that falls.
    pub(crate) fn owe_falling(&mut self, world: &VoxelWorld, pos: BlockPos, judges: Judges) {
        let falls = !self.falls.rules.is_empty()
            && world
                .cell(pos)
                .is_some_and(|cell| self.falls.rules.falls(cell));
        if falls {
            self.owe(pos, judges);
        }
    }

    /// What was in the cells `left` is there no more: `judges` is to look at the cells that stood
    /// on it, and at what took its place when that falls.
    pub(crate) fn left(
        &mut self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        left: &[BlockPos],
        judges: Judges,
    ) {
        for &pos in left {
            for cell in dependents(world, registry, pos) {
                self.owe(cell, judges);
            }
            for at in [pos, Face::PosY.neighbor(pos)] {
                self.owe_falling(world, at, judges);
            }
        }
        self.owe_leaning(world, registry, left, judges);
    }

    /// The cells `changed` did: `judges` is to look at the blocks that push which they stopped,
    /// and at those they hold that are not where they want to be ([`super::PushUpdates`]).
    pub(crate) fn wake_pushes(&mut self, world: &VoxelWorld, changed: &[BlockPos], judges: Judges) {
        if self.pushes.rules.is_empty() {
            return;
        }
        for &pos in changed {
            for asked in self.pushes.changed(pos, world.cell(pos)) {
                self.owe(asked, judges);
            }
        }
    }

    /// `pos` is to be judged by `judges`.
    pub(crate) fn owe(&mut self, pos: BlockPos, judges: Judges) {
        match judges {
            Judges::Queue => self.push(pos),
            Judges::CatchUp => self.catch_up.add(pos),
        }
    }

    /// Queues `pos` itself (once until it is checked).
    pub(crate) fn push(&mut self, pos: BlockPos) {
        if self.queued.contains(&pos) {
            return;
        }
        if self.queue.len() >= MAX_QUEUED_BLOCK_UPDATES {
            self.dropped = self.dropped.saturating_add(1);
            if !self.warned_full {
                self.warned_full = true;
                warn!(
                    max = MAX_QUEUED_BLOCK_UPDATES,
                    "operator alert: the block update queue is full; the cells past it are \
                     checked later, under the catch-up budget"
                );
            }
            // Never lost (ADR 0038): judged by the catch-up.
            self.catch_up.add(pos);
            return;
        }
        self.queued.insert(pos);
        self.queue.push_back(pos);
    }

    /// The next cell to check.
    pub(crate) fn next(&mut self) -> Option<BlockPos> {
        let pos = self.queue.pop_front()?;
        self.queued.remove(&pos);
        Some(pos)
    }

    /// Cells waiting for their check.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// The cells next to `pos` whose block something holds across the face touching `pos` (its support,
/// or another part of its block, [`BlockRegistry::held_faces`]): those
/// a change at `pos` may leave unsupported (at most six lookups; usually none or the cell
/// above).
pub fn dependents<'a>(
    world: &'a VoxelWorld,
    registry: &'a BlockRegistry,
    pos: BlockPos,
) -> impl Iterator<Item = BlockPos> + 'a {
    Face::ALL.into_iter().filter_map(move |face| {
        let cell = face.neighbor(pos);
        let held = registry.held_faces(world.block(cell)?);
        (held & 1 << face.opposite() as u8 != 0).then_some(cell)
    })
}

/// What the block at `pos` owes what holds it (module doc): it lost it when the neighbour across
/// a needed face is known and does not hold it ([`BlockRegistry::held_by`]): it offers no support
/// covering the needed area (a mixed cell with its two parts together), or is not the
/// part of its block that belongs there (ADR 0056). An unknown neighbour is
/// never a reason to break: [`Support::Unknown`] names its chunk, one at a time.
pub fn support_of(world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> Support {
    let Some(block) = world.block(pos) else {
        return Support::Nothing;
    };
    let held = registry.held_faces(block);
    let mut found = Support::Nothing;
    for face in Face::ALL {
        if held & 1 << face as u8 == 0 {
            continue;
        }
        let across = face.neighbor(pos);
        if !across.is_in_world() {
            continue;
        }
        match world.cell(across) {
            Some(cell) if !registry.held_by(block, face, cell) => return Support::Lost,
            Some(_) if found == Support::Nothing => found = Support::Stands,
            None if !matches!(found, Support::Unknown(_)) => {
                found = Support::Unknown(across.chunk());
            }
            Some(_) | None => {}
        }
    }
    found
}

/// Whether the block at `pos` lost its support ([`support_of`] is [`Support::Lost`]).
#[cfg(test)]
pub fn unsupported(world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> bool {
    support_of(world, registry, pos) == Support::Lost
}

#[cfg(test)]
mod catch_up_tests;
#[cfg(test)]
mod chunk_tests;
#[cfg(test)]
mod tests;
