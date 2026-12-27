//! What is kept of the cells of the loaded chunks whose blocks change with time: when each
//! is next to change, and which are to have their speed judged again. It follows the world: whatever
//! made a cell what it is ([`TimedUpdates::settled`]), what is kept of it is of the block that stands
//! there. What the world database is to know of it is taken once a tick
//! ([`TimedUpdates::take_writes`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::log::warn;
use game_persistence::TimedRecord;
use game_protocol::Edit;
use game_sim::{ProcessRecord, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, LocalPos};

use super::arrival::row_of;
use super::{Held, TimedArrival, TimedRules};
use crate::mechanisms::Mechanism;
use crate::mechanisms::marks::{Changed, Marks};

/// Chunks with a cell to come looked at per tick: a bound on the bookkeeping. The next tick goes on
/// where it stopped.
const CHUNKS_LOOKED_AT: usize = 1024;
/// Cells time changed before their chunk came that a tick tells what is around them of: a field that
/// comes with its chunk is a chunk's cells at once.
const ARRIVED_PER_TICK: usize = 4096;
/// Cells looked at for one that reads what changed, that weigh as one speed judged.
const LOOKS_PER_CHECK: usize = 64;

/// What rows of the world database are to say, by cell; `None`: nothing is kept of it any more.
pub(crate) type TimedRows = BTreeMap<(ChunkPos, LocalPos), Option<TimedRecord>>;

/// The blocks that change with time (module doc), and counters since the start.
#[derive(Default, Debug)]
pub struct TimedUpdates {
    pub rules: Arc<TimedRules>,
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, TimedCells>,
    len: usize,
    /// The chunks with a cell whose speed is to be judged, or with marks to look at.
    checking: BTreeSet<ChunkPos>,
    /// The cells whose speed is known once this chunk loads: one beside theirs. Never an empty entry.
    parked: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    writes: TimedRows,
    /// The cells time changed before their chunk came, which nothing around them was told of yet.
    arrived: BTreeMap<ChunkPos, Vec<BlockPos>>,
    /// The last chunk whose changes were made, and the last whose speeds were judged.
    grown: Option<ChunkPos>,
    judged: Option<ChunkPos>,
    /// Changes made in the loaded world, and those made of chunks that came back.
    pub made: u64,
    pub caught_up: u64,
    /// Speeds judged.
    pub checks: u64,
    /// Changes put off: a player in the way, or a part of the block not loaded.
    pub put_off: u64,
    /// Blocks left as they are because their chunk holds the most it may.
    pub dormant: u64,
    /// Stored times that were ahead of the world's clock, taken as now (ADR 0052).
    pub ahead: u64,
}

/// A chunk's cells.
#[derive(Default, Debug)]
struct TimedCells {
    cells: BTreeMap<LocalPos, Held>,
    turns: BTreeSet<(u64, LocalPos)>,
    /// Those whose speed is to be judged.
    checks: BTreeSet<LocalPos>,
    /// The last whose speed was judged: the next is the one after it, so one that something changes at
    /// every tick never keeps the others waiting.
    checked: Option<LocalPos>,
    /// Those whose speed something around them changes.
    tested: BTreeSet<LocalPos>,
    /// What changed that they may read, not looked at yet.
    marked: Option<Changed>,
}

impl TimedCells {
    /// `held` is not kept of `local` any more: its turn goes, and what it counts for.
    fn let_go(&mut self, local: LocalPos, held: Held) {
        if let Some(turn) = held.turn {
            self.turns.remove(&(turn, local));
        }
        self.tested.remove(&local);
    }
}

impl TimedUpdates {
    /// `held` is kept of the cell `pos`, in place of what was. Whether its speed is to be judged stays
    /// known.
    pub(crate) fn keep(&mut self, pos: BlockPos, held: Held) {
        let (chunk, local) = pos.split();
        let cells = self.chunks.entry(chunk).or_default();
        match cells.cells.insert(local, held) {
            Some(before) => cells.let_go(local, before),
            None => self.len += 1,
        }
        if self.rules.is_tested(held.id) {
            cells.tested.insert(local);
        }
        if let Some(turn) = held.turn {
            cells.turns.insert((turn, local));
        }
    }

    /// Nothing is kept of the cell `pos` any more; what was.
    fn remove(&mut self, pos: BlockPos) -> Option<Held> {
        let (chunk, local) = pos.split();
        let cells = self.chunks.get_mut(&chunk)?;
        let held = cells.cells.remove(&local)?;
        cells.let_go(local, held);
        if cells.cells.is_empty() {
            self.chunks.remove(&chunk);
        }
        self.len = self.len.saturating_sub(1);
        Some(held)
    }

    /// The row of the cell `pos` is to say `record`.
    fn write(&mut self, pos: BlockPos, record: Option<ProcessRecord>) {
        self.writes.insert(pos.split(), record.map(row_of));
    }

    /// What is kept of the cell `pos`.
    pub(crate) fn held(&self, pos: BlockPos) -> Option<Held> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk)?.cells.get(&local).copied()
    }

    /// Whether the chunk `chunk` has cells whose speed something changes.
    pub(crate) fn has_tested(&self, chunk: ChunkPos) -> bool {
        let cells = self.chunks.get(&chunk);
        cells.is_some_and(|cells| !cells.tested.is_empty())
    }

    /// The speed of the cell `pos` is to be judged, if something changes it.
    fn check(&mut self, pos: BlockPos) {
        let (chunk, local) = pos.split();
        let Some(cells) = self.chunks.get_mut(&chunk) else {
            return;
        };
        if cells.tested.contains(&local) {
            cells.checks.insert(local);
            self.checking.insert(chunk);
        }
    }

    /// The state `here` stands alone at `pos` at the tick `now` (`None`: something else does): what is
    /// kept of the cell follows. A block that is in the stage it was in goes on; one put in another
    /// is at its beginning, at the speed it had; any other begins, or is gone.
    pub(crate) fn settled(&mut self, pos: BlockPos, here: Option<BlockId>, now: u64) {
        let held = self.held(pos);
        if held.map(|held| held.id) == here {
            return;
        }
        let Some(id) = here.filter(|&id| self.rules.changes(id)) else {
            if self.remove(pos).is_some() {
                self.write(pos, None);
            }
            return;
        };
        let rules = Arc::clone(&self.rules);
        let before = held.filter(|held| rules.alike(held.id, id));
        let begun = match before {
            Some(before) => match rules.put(pos, before, id, now) {
                // Turned, or pressed for something else: only what it reads may differ.
                Some(same) if same.record == before.record => {
                    self.keep(pos, same);
                    self.check(pos);
                    return;
                }
                begun => begun,
            },
            None if held.is_none() && self.is_full(pos.chunk()) => {
                self.leaves(pos.chunk(), 1);
                return;
            }
            None => rules.begin(pos, id, now),
        };
        let Some(begun) = begun else {
            return;
        };
        self.keep(pos, begun);
        self.write(pos, Some(begun.record));
        self.check(pos);
    }

    /// Time took the block of the cell `pos` to what `held` says, `None` for one that stays as it is.
    pub(crate) fn grew(&mut self, pos: BlockPos, held: Option<Held>) {
        self.made = self.made.saturating_add(1);
        let before = self.remove(pos);
        if let Some(held) = held {
            self.keep(pos, held);
            // The tests are of the block's own sides, which its new state may turn; one begun waits
            // for them.
            self.check(pos);
        }
        let record = held.map(|held| held.record);
        if before.map(|before| before.record) != record {
            self.write(pos, record);
        }
    }

    /// The block of the cell `pos` is the one that stands there, by what `held` says: due later than it
    /// was, or begun again after others it was meanwhile.
    pub(crate) fn stays(&mut self, pos: BlockPos, held: Held) {
        let before = self.held(pos).map(|before| before.record);
        self.keep(pos, held);
        if before != Some(held.record) {
            self.write(pos, Some(held.record));
            self.check(pos);
        }
    }

    /// The change of the cell `pos` could not be made: at `turn` again.
    pub(crate) fn put_off(&mut self, pos: BlockPos, turn: u64) {
        if let Some(held) = self.held(pos) {
            self.put_off = self.put_off.saturating_add(1);
            self.keep(
                pos,
                Held {
                    turn: Some(turn),
                    ..held
                },
            );
        }
    }

    /// What is around the cell `pos` gives it the speed `speed` from `now` on; for one just begun,
    /// since it began.
    pub(crate) fn judge(&mut self, pos: BlockPos, speed: u16, now: u64) {
        let Some(held) = self.held(pos) else {
            return;
        };
        if held.judged && held.record.speed == speed {
            return;
        }
        let record = if held.judged {
            held.record.at_speed(speed, now)
        } else {
            ProcessRecord {
                speed,
                ..held.record
            }
        };
        let judged = Held {
            record,
            judged: true,
            ..held
        };
        let judged = self.rules.to_come(judged, now);
        self.keep(pos, judged);
        if record != held.record {
            self.write(pos, Some(record));
        }
    }

    /// The speed of the cell `pos` is judged once `chunk` is loaded.
    pub(crate) fn park(&mut self, pos: BlockPos, chunk: ChunkPos) {
        self.parked.entry(chunk).or_default().insert(pos);
    }

    /// The cells `marks` names are to be looked at when their chunk's turn comes ([`Self::read`]).
    pub(crate) fn mark(&mut self, marks: &Marks) {
        for (chunk, changed) in marks.chunks() {
            if let Some(cells) = self.chunks.get_mut(&chunk)
                && !cells.tested.is_empty()
            {
                cells.marked.get_or_insert_default().join(changed);
                self.checking.insert(chunk);
            }
        }
    }

    /// The cells of `chunk` whose tests read what is marked there have their speed to judge; what
    /// finding them weighs, in speeds judged.
    pub(crate) fn read(&mut self, chunk: ChunkPos) -> usize {
        let Some(cells) = self.chunks.get_mut(&chunk) else {
            return 0;
        };
        let Some(marked) = cells.marked.take() else {
            return 0;
        };
        for &at in &cells.tested {
            let [around, sky] = marked.marks(at);
            let rule = cells
                .cells
                .get(&at)
                .and_then(|held| self.rules.rule(held.id));
            let reads = rule.is_some_and(|(rule, _)| {
                (around && rule.looks.around.is_some()) || (sky && rule.looks.up.is_some())
            });
            if reads {
                cells.checks.insert(at);
            }
        }
        cells.tested.len().div_ceil(LOOKS_PER_CHECK)
    }

    /// The chunks to look at for changes due, from the one after the last.
    pub(crate) fn chunks(&self) -> Vec<ChunkPos> {
        crate::round_robin::round_robin(&self.chunks, self.grown)
            .take(CHUNKS_LOOKED_AT)
            .collect()
    }

    /// `chunk` has its share of the tick's changes: the next tick starts after it.
    pub(crate) fn served(&mut self, chunk: ChunkPos) {
        self.grown = Some(chunk);
    }

    /// The next cell of `chunk` due at `now`, which stays so until the caller says what became of it.
    pub(crate) fn due(&self, chunk: ChunkPos, now: u64) -> Option<(BlockPos, Held)> {
        let cells = self.chunks.get(&chunk)?;
        let &(_, local) = cells.turns.first().filter(|&&(turn, _)| turn <= now)?;
        Some((chunk.block(local), *cells.cells.get(&local)?))
    }

    /// The next chunk with a speed to judge.
    pub(crate) fn next_to_check(&mut self) -> Option<ChunkPos> {
        let chunk = crate::round_robin::round_robin(&self.checking, self.judged).next()?;
        self.judged = Some(chunk);
        Some(chunk)
    }

    /// The next cell of `chunk` whose speed is to be judged, taken out.
    pub(crate) fn take_check(&mut self, chunk: ChunkPos) -> Option<(BlockPos, Held)> {
        if let Some(cells) = self.chunks.get_mut(&chunk) {
            loop {
                let next = crate::round_robin::round_robin(&cells.checks, cells.checked).next();
                let Some(local) = next else {
                    break;
                };
                cells.checks.remove(&local);
                cells.checked = Some(local);
                // One gone since then has nothing to judge.
                if let Some(&held) = cells.cells.get(&local) {
                    self.checks = self.checks.saturating_add(1);
                    return Some((chunk.block(local), held));
                }
            }
        }
        self.checking.remove(&chunk);
        None
    }

    /// Whether `chunk` keeps something of as many cells as it may.
    fn is_full(&self, chunk: ChunkPos) -> bool {
        let held = self.chunks.get(&chunk).map_or(0, |cells| cells.cells.len());
        held >= self.rules.world.max_per_chunk
    }

    /// `chunk` leaves `blocks` as they are: it holds the most it may.
    fn leaves(&mut self, chunk: ChunkPos, blocks: usize) {
        if blocks == 0 {
            return;
        }
        if self.dormant == 0 {
            warn!(
                ?chunk,
                max = self.rules.world.max_per_chunk,
                "operator alert: a chunk holds the most blocks that change with time it may; those \
                 past it stay as they are (see `timed_records_per_chunk`)"
            );
        }
        let blocks = u64::try_from(blocks).unwrap_or(u64::MAX);
        self.dormant = self.dormant.saturating_add(blocks);
    }

    /// `times` of those stored of `chunk` were ahead of the world's clock.
    fn brings_back(&mut self, chunk: ChunkPos, times: usize) {
        if times == 0 {
            return;
        }
        if self.ahead == 0 {
            warn!(
                ?chunk,
                times,
                "operator alert: the world database holds times ahead of the world's clock, as when \
                 part of a backup was put back; they are taken as now"
            );
        }
        let times = u64::try_from(times).unwrap_or(u64::MAX);
        self.ahead = self.ahead.saturating_add(times);
    }

    /// The chunk where `edit`, which changes `cells`, would put a block that changes with time while
    /// it holds the most it may: refused, so a player does not set one that stays as it is. What is
    /// kept follows the world at the end of the frame: of several set in one, the last may. `worked`: what a
    /// press makes of a block that what is in hand works.
    pub(crate) fn refuses(
        &self,
        registry: &BlockRegistry,
        (edit, worked): (Edit, Option<BlockId>),
        cells: &[BlockPos],
    ) -> Option<ChunkPos> {
        if self.rules.is_empty() {
            return None;
        }
        let written = match edit {
            Edit::Interact { face, expected, .. } => registry.pressed(expected, face).or(worked)?,
            Edit::Place { block, .. } => block,
            // Never refused for what it leaves, which then stays as it is.
            Edit::Break { .. }
            | Edit::BreakPart { .. }
            | Edit::Scoop { .. }
            | Edit::Pour { .. } => return None,
        };
        // Something is kept of the first of its cells alone.
        let written = registry.as_part(written, 0).unwrap_or(written);
        if !self.rules.changes(written) || cells.iter().any(|&pos| self.held(pos).is_some()) {
            return None;
        }
        let mut chunks = cells.iter().map(|pos| pos.chunk());
        chunks.find(|&chunk| self.is_full(chunk))
    }

    /// `chunk` entered the world with what `arrival` keeps of its cells, all of whose speeds are to be
    /// judged; so are those that waited for it. Its changes and its rows are the caller's to save.
    pub(crate) fn integrated(&mut self, chunk: ChunkPos, arrival: &TimedArrival) {
        for &(local, held) in &arrival.cells {
            let pos = chunk.block(local);
            self.keep(pos, held);
            self.check(pos);
        }
        self.leaves(chunk, arrival.dormant);
        self.brings_back(chunk, arrival.ahead);
        let edits = u64::try_from(arrival.edits.len()).unwrap_or(u64::MAX);
        self.caught_up = self.caught_up.saturating_add(edits);
        if !arrival.edits.is_empty() {
            let cells = arrival.edits.iter().map(|edit| edit.pos).collect();
            self.arrived.insert(chunk, cells);
        }
        for pos in self.parked.remove(&chunk).unwrap_or_default() {
            self.check(pos);
        }
    }

    /// Whether something is kept of the cells of `chunk`: as it leaves the world, the database is then
    /// to know when.
    pub(crate) fn holds(&self, chunk: ChunkPos) -> bool {
        self.chunks.contains_key(&chunk)
    }

    /// The rows the world database is to be told of, since they were last taken.
    pub(crate) fn take_writes(&mut self) -> TimedRows {
        std::mem::take(&mut self.writes)
    }

    /// The next cells time changed before their chunk came: those a tick tells of.
    pub(crate) fn take_arrived(&mut self) -> Vec<BlockPos> {
        let mut told = Vec::new();
        while told.len() < ARRIVED_PER_TICK
            && let Some(mut cells) = self.arrived.first_entry()
        {
            let left = ARRIVED_PER_TICK - told.len();
            let rest = cells.get().len().saturating_sub(left);
            told.extend(cells.get_mut().drain(rest..));
            if rest == 0 {
                cells.remove();
            }
        }
        told
    }

    /// Cells something is kept of.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The chunks with speeds left to judge.
    #[must_use]
    pub fn checking(&self) -> usize {
        self.checking.len()
    }
}

impl Mechanism for TimedUpdates {
    type Rules = TimedRules;

    fn follow(&mut self, rules: &Arc<TimedRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world, with what was kept of its cells ([`Self::holds`]).
    fn unloaded(&mut self, chunk: ChunkPos) {
        self.checking.remove(&chunk);
        self.arrived.remove(&chunk);
        let cells = self.chunks.remove(&chunk);
        self.len = self
            .len
            .saturating_sub(cells.as_ref().map_or(0, |cells| cells.cells.len()));
        // A block reads no farther than a chunk beside its own (`game_content::blocks::MAX_NEAR`,
        // `game_voxel::registry::MAX_PART_DISTANCE`).
        for near in chunk.neighbourhood() {
            if let Some(waiting) = self.parked.get_mut(&near) {
                waiting.retain(|pos| pos.chunk() != chunk);
                if waiting.is_empty() {
                    self.parked.remove(&near);
                }
            }
        }
    }
}

/// What stands alone at `pos`: nothing of a cell that holds two blocks, nor of one not loaded.
pub(crate) fn alone(world: &VoxelWorld, pos: BlockPos) -> Option<BlockId> {
    let cell = world.cell(pos)?;
    (!cell.is_mixed()).then_some(cell.first)
}
