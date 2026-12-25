//! The frame's flow (ADR 0047): the fluid cells whose turn has come, at most
//! `fluid_updates_per_tick`, each a change like an edit (modified chunk, revision, journal row,
//! message), before the frame's blocks settle ([`FrameEdits::flow`]); then every change of the
//! frame, a player's or the flow's, gives the fluid around it a turn ([`FrameEdits::wake`]).
//!
//! Fluid moves only in chunks some client holds: elsewhere its turns wait. A flow never loads
//! a chunk.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use bevy::log::error;
use game_protocol::{BoundedList, ChangedCell, MAX_CHANGED_CELLS, WorldToClient};
use game_sim::{TICK_HZ, VoxelWorld, obstructs_player, stands_at};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, Face, FluidState,
    LocalPos, Loss,
};
use game_worldgen::splitmix64;

use super::super::FrameEdits;
use super::super::outcome::block_changed;
use super::schedule::Meeting;
use super::{FlowRules, Schedule, Write};
use crate::world::{ChunkMessages, ChunkResidency, EditRecord, ModifiedCaps};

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

/// Ticks before a turn that could not be taken (the modified chunks' cap, a body where a block
/// would form) comes again: one second.
const REFUSED_RETRY: u32 = TICK_HZ;

/// Cells whose surroundings changed told, per tick, to the fluid some cells off
/// ([`FrameEdits::wake`]), and waiting for it at most: past it the fluid keeps the way it had.
const FAR_WAKES_PER_TICK: usize = 64;
const MAX_FAR_WAKES: usize = 65_536;
/// Cells read per tick for each border of `fluid_borders_per_tick`: a border between two chunks
/// may hold 16,384 of them, or none.
const BORDER_CELLS: usize = 512;
/// Borders taken per tick, for each one of `fluid_borders_per_tick`: many are read at once, dry
/// or both the depths of one sea.
const PASSED_OVER: usize = 8;

/// The number a turn draws from: new at each turn, and no secret.
fn roll(pos: BlockPos, now: u32, turns: u64) -> u64 {
    let place =
        splitmix64((u64::from(pos.x.cast_unsigned()) << 32) | u64::from(pos.z.cast_unsigned()));
    let when = splitmix64(place ^ u64::from(pos.y.cast_unsigned()) ^ (u64::from(now) << 32));
    splitmix64(when ^ turns)
}

/// What the flow may do in a tick, and hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlowBudget {
    /// Cells having their turn.
    pub updates: usize,
    /// Of those, in one chunk.
    pub per_chunk: usize,
    /// Borders between chunks that just met, each worth `BORDER_CELLS` cells read.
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

/// The server's flow: its rules, the turns to come, and counters since the start.
#[derive(Default, Debug)]
pub struct FlowUpdates {
    pub rules: Arc<FlowRules>,
    pub schedule: Schedule,
    /// Fluids a command writes (air: removes), within the same budget, before the turns.
    writes: VecDeque<(BlockPos, BlockId)>,
    /// Changes the fluid some cells off is to be told of.
    far: VecDeque<BlockPos>,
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

    fn tell_far(&mut self, pos: BlockPos) {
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

/// What the flow writes to.
pub(crate) struct FlowContext<'a> {
    pub world: &'a mut VoxelWorld,
    pub registry: &'a BlockRegistry,
    pub residency: &'a mut ChunkResidency,
    pub caps: ModifiedCaps,
    pub messages: &'a mut ChunkMessages,
    /// The tick, counted from the server's start.
    pub now: u32,
}

/// What the `cell` at `pos` leaves in its place once a fluid washed it away (ADR 0033, amendment of
/// 2026-12-23): air for nothing, as where it would not stand or would hold a player. `None` when
/// the cell that would hold it up is not known.
fn left_by_wash(
    ctx: &FlowContext<'_>,
    pos: BlockPos,
    cell: Cell,
    bodies: &[Aabb],
) -> Option<BlockId> {
    let left = ctx.registry.left_by(cell.first, Loss::Washed);
    if cell.is_mixed() || left == BlockId::AIR {
        return Some(BlockId::AIR);
    }
    let stays = stands_at(ctx.world, ctx.registry, left, pos).ok()?
        && !obstructs_player(ctx.world, ctx.registry, pos, Cell::single(left), bodies);
    Some(if stays { left } else { BlockId::AIR })
}

impl FrameEdits {
    /// Takes the tick's turns. `observed`: some client holds the chunk; `bodies`: the players'
    /// boxes (no block forms around one, nor closes a neighbour's shape on one).
    pub(crate) fn flow(
        &mut self,
        ctx: &mut FlowContext<'_>,
        flow: &mut FlowUpdates,
        budget: FlowBudget,
        observed: impl Fn(ChunkPos) -> bool,
        bodies: &[Aabb],
    ) {
        if self.not_saving || flow.rules.is_empty() {
            return;
        }
        let rules = Arc::clone(&flow.rules);
        let granted = budget.borders.saturating_mul(BORDER_CELLS);
        let mut cells = granted;
        for _ in 0..budget.borders.saturating_mul(PASSED_OVER) {
            if cells == 0 {
                break;
            }
            let Some(border) = flow.schedule.border() else {
                break;
            };
            let sides = [border.chunk, border.other];
            // Never: a chunk that unloads takes its borders with it.
            if sides.iter().any(|&side| ctx.world.chunk(side).is_none()) {
                flow.schedule.met();
                continue;
            }
            let met = rules.meeting(
                ctx.world,
                ctx.registry,
                sides,
                border.offset,
                border.read,
                &mut cells,
            );
            for pos in met.owing {
                flow.schedule.add(pos, ctx.now);
            }
            match met.stopped_at {
                Some(cell) => flow.schedule.read_up_to(cell),
                None => flow.schedule.met(),
            }
        }
        flow.border_cells = flow.border_cells.saturating_add((granted - cells) as u64);
        let start = self.records.len();
        // Of each record from `start`, whether only its fluid changed.
        let mut fluid_only = Vec::new();
        let mut left = budget.updates;
        for _ in 0..left.min(flow.writes.len()) {
            let Some((pos, fluid)) = flow.writes.pop_front() else {
                break;
            };
            left -= 1;
            let fits = ctx
                .world
                .cell(pos)
                .is_some_and(|cell| ctx.registry.fits_fluid(cell, fluid));
            if !fits {
                // Its chunk left, or a block came there since.
                flow.refused = flow.refused.saturating_add(1);
            } else if self.apply(ctx, Write::Fluid(pos, fluid), bodies, &mut fluid_only) {
                flow.changed = flow.changed.saturating_add(1);
            } else {
                // Past the modified chunks' cap: asked for again.
                flow.refused = flow.refused.saturating_add(1);
                flow.writes.push_back((pos, fluid));
            }
        }
        for chunk in flow.schedule.chunks() {
            if left == 0 {
                break;
            }
            flow.schedule.served(chunk);
            if !observed(chunk) {
                continue;
            }
            for _ in 0..left.min(budget.per_chunk) {
                let Some(pos) = flow.schedule.next(chunk, ctx.now) else {
                    break;
                };
                left -= 1;
                flow.steps = flow.steps.saturating_add(1);
                let roll = roll(pos, ctx.now, flow.steps);
                let schedule = &mut flow.schedule;
                let ripe = |contact| schedule.touches(pos, contact, ctx.now).then_some(roll);
                for write in rules.step(ctx.world, ctx.registry, pos, ripe) {
                    let blocked = matches!(write, Write::Block(at, block)
                        if obstructs_player(ctx.world, ctx.registry, at, Cell::single(block), bodies));
                    if !blocked && self.apply(ctx, write, bodies, &mut fluid_only) {
                        flow.changed = flow.changed.saturating_add(1);
                    } else {
                        flow.refused = flow.refused.saturating_add(1);
                        flow.schedule
                            .add(pos, ctx.now.saturating_add(REFUSED_RETRY));
                    }
                }
            }
        }
        let records = self.records.get(start..).unwrap_or_default();
        self.flowed = flow_messages(records, &fluid_only);
        self.flow_records = start..self.records.len();
    }

    /// Makes one write, as an edit is made; whether it was. A block washed away leaves nothing
    /// around one of the `bodies`.
    fn apply(
        &mut self,
        ctx: &mut FlowContext<'_>,
        write: Write,
        bodies: &[Aabb],
        fluid_only: &mut Vec<bool>,
    ) -> bool {
        let pos = write.pos();
        let chunk = pos.chunk();
        if !ctx.residency.admits_flow(chunk, ctx.caps) {
            return false;
        }
        // Checked before the world changes, as for an edit.
        if ctx.messages.revision(chunk).is_none() {
            if ctx.world.chunk(chunk).is_some() {
                error!(
                    ?chunk,
                    "a loaded chunk has no cached message: no flow there"
                );
            }
            return false;
        }
        let Some(mut cell) = ctx.world.cell(pos) else {
            return false;
        };
        let (block, fluid) = match write {
            Write::Fluid(_, fluid) => (None, Some(fluid)),
            Write::Wash(_, fluid) => {
                // Where nobody knows yet whether what is left stands, the flow waits.
                let Some(left) = left_by_wash(ctx, pos, cell, bodies) else {
                    return false;
                };
                let enters = ctx.registry.fits_fluid(Cell::single(left), fluid);
                (Some(left), enters.then_some(fluid))
            }
            Write::Turn(_, fluid) => (Some(BlockId::AIR), Some(fluid)),
            Write::Block(_, block) => (Some(block), None),
        };
        if let Some(block) = block {
            cell = Cell::single(block);
            let Some((_, [_, held])) = ctx.world.write_cell(ctx.registry, pos, cell) else {
                return false;
            };
            self.record(ctx.messages, pos, cell, held);
            fluid_only.push(false);
            self.reshaped.push(pos);
        }
        if let Some(fluid) = fluid {
            match ctx.world.set_fluid(pos, fluid) {
                None => return false,
                Some(old) if old == fluid && block.is_none() => return true,
                Some(old) => {
                    let source = |id| ctx.registry.fluid(id).is_some_and(FluidState::is_source);
                    if source(old) || source(fluid) {
                        self.reshaped.push(pos);
                    }
                }
            }
            self.answered.fluid_alone(self.records.len());
            self.record(ctx.messages, pos, cell, fluid);
            fluid_only.push(true);
        }
        // As an edit: the chunk must not unload before the change is saved.
        ctx.residency.mark_modified_by_flow(chunk);
        true
    }

    /// After every change of the frame: the fluid in each changed cell and beside it has a
    /// turn, once its delay has passed. Where a block or a source came or went, so has the
    /// fluid whose search for a way down may cross the cell. (A cell that a flow alone enters
    /// or leaves stays as open to its own fluid; another fluid some cells off is not told.)
    pub(crate) fn wake(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        flow: &mut FlowUpdates,
        now: u32,
    ) {
        let arrived = self.aged.arrived();
        if flow.rules.is_empty()
            || (self.records.is_empty() && arrived.is_empty() && flow.far.is_empty())
        {
            return;
        }
        // Nothing to tell where no fluid is near (every change of a dry land, however many).
        let mut wet: BTreeMap<ChunkPos, bool> = BTreeMap::new();
        let mut near_fluid = |pos: BlockPos| {
            let chunk = pos.chunk();
            *wet.entry(chunk).or_insert_with(|| {
                let around = || -1..=1;
                around().any(|dx| {
                    around().any(|dy| {
                        around().any(|dz| {
                            let near = ChunkPos::new(
                                chunk.x.saturating_add(dx),
                                chunk.y.saturating_add(dy),
                                chunk.z.saturating_add(dz),
                            );
                            world.fluid_layer(near).is_some()
                        })
                    })
                })
            })
        };
        let mut around: BTreeSet<BlockPos> = BTreeSet::new();
        // How strong a signal is changes nothing a fluid sees: its block and its shape stay.
        let records = self.records.iter().enumerate();
        let records = records.filter(|(i, _)| !self.signalled.records.contains(i));
        let changed = records.map(|(i, record)| (record.pos, self.flow_records.contains(&i)));
        // Those time changed before their chunk came: no record says them.
        for (pos, flowed) in changed.chain(arrived.iter().map(|&pos| (pos, false))) {
            if !near_fluid(pos) {
                continue;
            }
            around.insert(pos);
            around.extend(Face::ALL.map(|face| face.neighbor(pos)));
            if !flowed {
                flow.tell_far(pos);
            }
        }
        for &pos in &self.reshaped {
            flow.tell_far(pos);
        }
        let reach = flow.rules.reach();
        for _ in 0..FAR_WAKES_PER_TICK {
            let Some(at) = flow.far.pop_front() else {
                break;
            };
            for dx in -reach..=reach {
                let across = reach - dx.abs();
                for dz in -across..=across {
                    // Its own height, and just above: a way down opened or closed.
                    around.extend([0, 1].map(|dy| BlockPos::new(at.x + dx, at.y + dy, at.z + dz)));
                }
            }
        }
        for pos in around {
            let wake = flow.rules.wake(world, registry, pos);
            // A contact that is to last counts from now.
            flow.schedule
                .touches(pos, wake.and_then(|wake| wake.contact), now);
            if let Some(wake) = wake {
                flow.schedule.add(pos, now.saturating_add(wake.turn));
            }
        }
    }
}

/// The messages of the flow's `records`, each with its chunk: per chunk, in revision order, runs
/// of cells whose fluid alone changed (`FluidsChanged`), and each block changed on its own: a
/// `BlocksChanged` right after a collapse is what fell.
fn flow_messages(records: &[EditRecord], fluid_only: &[bool]) -> Vec<(ChunkPos, WorldToClient)> {
    let mut by_chunk: BTreeMap<ChunkPos, Vec<(&EditRecord, bool)>> = BTreeMap::new();
    for (record, &fluid) in records.iter().zip(fluid_only) {
        by_chunk
            .entry(record.pos.chunk())
            .or_default()
            .push((record, fluid));
    }
    let mut out = Vec::new();
    for (chunk, records) in by_chunk {
        for run in records.chunk_by(|a, b| a.1 && b.1) {
            if let [(record, false)] = run {
                out.push((chunk, block_changed(record)));
                continue;
            }
            for run in run.chunks(MAX_CHANGED_CELLS) {
                let cells: Vec<ChangedCell> = run
                    .iter()
                    .filter_map(|(record, _)| {
                        Some(ChangedCell {
                            index: u16::try_from(record.pos.split().1.index()).ok()?,
                            block: record.fluid,
                        })
                    })
                    .collect();
                let (Some((last, _)), Some(cells)) = (run.last(), BoundedList::new(cells)) else {
                    continue;
                };
                out.push((
                    chunk,
                    WorldToClient::FluidsChanged {
                        chunk,
                        revision: last.revision,
                        cells,
                    },
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
