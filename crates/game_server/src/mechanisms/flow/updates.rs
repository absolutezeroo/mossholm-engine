//! The state of the flow: the turns to come, the fluids a command writes, and what it may do in a tick.

use std::collections::VecDeque;
use std::sync::Arc;

use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, LocalPos};

use super::schedule::Meeting;
use super::{FlowRules, Schedule};
use crate::mechanisms::{Bounded, Mechanism};

/// Default of `fluid_updates_per_tick`.
pub const DEFAULT_FLUID_UPDATES_PER_TICK: usize = 256;
/// Code ceiling of `fluid_updates_per_tick`.
pub const MAX_FLUID_UPDATES_PER_TICK: usize = 4096;
/// Default of `fluid_updates_per_chunk_per_tick`: a flood in one chunk leaves turns to others.
pub const DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK: usize = 32;
/// Default of `fluid_borders_per_tick`.
pub const DEFAULT_FLUID_BORDERS_PER_TICK: usize = 16;
/// Code ceiling of `fluid_borders_per_tick`.
pub const MAX_FLUID_BORDERS_PER_TICK: usize = 1024;
/// Default of `max_waiting_fluid_borders`: as many as the other queues hold.
pub const DEFAULT_MAX_WAITING_FLUID_BORDERS: usize = 65_536;
/// Code ceiling of `max_waiting_fluid_borders`: about a hundred megabytes.
pub const MAX_WAITING_FLUID_BORDERS: usize = 1_048_576;

/// Changes waiting to be told to the fluid some cells off (`edit::frame`), at most: past it the fluid
/// keeps the way it had.
const MAX_FAR_WAKES: usize = 65_536;

/// What the flow may do in a tick, and hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlowBudget {
    /// Cells having their turn.
    pub updates: usize,
    /// Of those, in one chunk.
    pub per_chunk: usize,
    /// Borders between chunks that just met, each worth 512 cells read
    /// (`BORDER_CELLS` of `edit::frame`).
    pub borders: usize,
    /// Borders between chunks as generated that may wait for a tick.
    pub waiting: usize,
}

impl Default for FlowBudget {
    fn default() -> Self {
        Self {
            updates: DEFAULT_FLUID_UPDATES_PER_TICK,
            per_chunk: DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
            borders: DEFAULT_FLUID_BORDERS_PER_TICK,
            waiting: DEFAULT_MAX_WAITING_FLUID_BORDERS,
        }
    }
}

impl Bounded for FlowBudget {
    fn clamped(self) -> Self {
        Self {
            updates: self.updates.clamp(1, MAX_FLUID_UPDATES_PER_TICK),
            per_chunk: self.per_chunk.clamp(1, MAX_FLUID_UPDATES_PER_TICK),
            borders: self.borders.clamp(1, MAX_FLUID_BORDERS_PER_TICK),
            waiting: self.waiting.clamp(1, MAX_WAITING_FLUID_BORDERS),
        }
    }
}

/// The server's flow: its rules, the turns to come, and counters since the start.
#[derive(Default, Debug)]
pub struct FlowUpdates {
    pub rules: Arc<FlowRules>,
    pub schedule: Schedule,
    /// Fluids a command writes (air: removes), within the same budget, before the turns.
    pub(crate) writes: VecDeque<(BlockPos, BlockId)>,
    /// Changes the fluid some cells off is to be told of.
    pub(crate) far: VecDeque<BlockPos>,
    /// Whether chunks as generated are looked at too: what they were laid by changed since.
    pub(crate) distrusts_generated: bool,
    /// Cells read where two chunks meet, a judged one counting for several.
    pub border_cells: u64,
    /// Turns taken.
    pub steps: u64,
    /// Cells changed.
    pub changed: u64,
    /// Changes put off: past the modified chunks' cap, or a block forming in a body.
    pub refused: u64,
}

impl FlowUpdates {
    #[must_use]
    pub fn new(rules: Arc<FlowRules>) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }

    /// `pos` is to hold `fluid` (air: none). The caller bounds how many it asks for.
    pub fn write(&mut self, pos: BlockPos, fluid: BlockId) {
        self.writes.push_back((pos, fluid));
    }

    pub(crate) fn tell_far(&mut self, pos: BlockPos) {
        if self.far.len() < MAX_FAR_WAKES {
            self.far.push_back(pos);
        }
    }

    /// Writes waiting for a tick.
    pub(crate) fn writes(&self) -> usize {
        self.writes.len()
    }

    /// `chunk` entered the world: the turns its own cells are owed (`owed`, from
    /// [`FlowRules::scan`]) come at once, and it is to meet the chunks around it where fluid is
    /// and one of the two was changed since it was generated (`revision`, a loaded chunk's):
    /// nothing generated flows, so sailing over a sea costs nothing. In a world whose generated
    /// fluid is distrusted, all fluid is, what was changed first ([`Meeting`]): within its
    /// budget of borders a tick, a sea takes a while, and at most `most` such borders wait
    /// ([`Schedule::integrated`]).
    pub(crate) fn integrated(
        &mut self,
        world: &VoxelWorld,
        chunk: ChunkPos,
        owed: &[LocalPos],
        revision: impl Fn(ChunkPos) -> Option<ChunkRevision>,
        most: usize,
        now: u32,
    ) {
        if self.rules.is_empty() {
            return;
        }
        for &local in owed {
            self.schedule.add(chunk.block(local), now);
        }
        let wet = |chunk| world.fluid_layer(chunk).is_some();
        let changed = |chunk| revision(chunk) != Some(ChunkRevision(0));
        let distrusts = self.distrusts_generated;
        let here = (wet(chunk), changed(chunk));
        self.schedule.integrated(chunk, most, |other| {
            if world.chunk(other).is_none() || !(here.0 || wet(other)) {
                None
            } else if here.1 || changed(other) {
                Some(Meeting::Changed)
            } else {
                distrusts.then_some(Meeting::Generated)
            }
        });
    }

    /// Whether nothing at all waits.
    #[cfg(test)]
    pub(crate) fn is_quiet(&self) -> bool {
        self.schedule.is_empty()
            && self.schedule.borders() == 0
            && self.writes.is_empty()
            && self.far.is_empty()
    }
}

impl Mechanism for FlowUpdates {
    type Rules = FlowRules;

    fn follow(&mut self, rules: &Arc<FlowRules>) {
        self.rules = Arc::clone(rules);
    }

    fn unloaded(&mut self, chunk: ChunkPos) {
        self.schedule.unloaded(chunk);
    }
}
