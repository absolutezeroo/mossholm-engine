//! Blocks that change by themselves as time passes (ADR 0053): the content's `timed`
//! components on the world's ids ([`TimedRules`]). What stage a cell is at is a pure function of the
//! world's clock and of the little that is kept of it (`game_sim::Process`), so nothing counts and
//! nothing sweeps the world (INV-30). A cell costs something:
//!
//! - when its chunk comes, off the tick: it is where the time it was away took it ([`arrival`]);
//! - when its next stage is due, in a chunk some client holds, within the tick's budget
//!   (`edit::frame`): one that is late is where it should be all the same;
//! - when something its tests read changes: its speed is judged again, and kept until then. What
//!   may have changed is told by the frame's own changes and by the sky's ([`super::marks`]), never looked
//!   for.
//!
//! [`updates`] holds what is kept of the cells of the loaded chunks, and what is to be written to the
//! world database. A cell that holds such a block with nothing kept of it stays as it is: one past the
//! most its chunk may hold ([`TimedWorld::max_per_chunk`]), until that chunk loads again.

use super::{Bounded, MAX_REVERT_RETRY_TICKS};
use game_content::blocks::{Timed, TimedEnd};
use game_sim::{
    FULL_SPEED, Process, ProcessEnd, ProcessRecord, Reached, TICK_HZ, process_seed, speed_of,
};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage,
    registry::{BlockType, PropertyId},
    shape::CellTurn,
};

pub(crate) mod arrival;
pub(crate) mod updates;

pub use arrival::TimedArrival;
pub(crate) use updates::TimedRows;
pub use updates::TimedUpdates;
pub(crate) use updates::alone;

use super::around::{Around, Looks, Names, Standing, Test, settle, standing};

/// Default of `timed_changes_per_tick`.
pub const DEFAULT_TIMED_CHANGES_PER_TICK: usize = 256;
/// Code ceiling of `timed_changes_per_tick`.
pub const MAX_TIMED_CHANGES_PER_TICK: usize = 4096;
/// Default of `timed_changes_per_chunk_per_tick`.
pub const DEFAULT_TIMED_CHANGES_PER_CHUNK_PER_TICK: usize = 32;
/// Default of `timed_checks_per_tick`.
pub const DEFAULT_TIMED_CHECKS_PER_TICK: usize = 1024;
/// Code ceiling of `timed_checks_per_tick`.
pub const MAX_TIMED_CHECKS_PER_TICK: usize = 16_384;
/// Default of `timed_records_per_chunk`: four layers of a chunk.
pub const DEFAULT_TIMED_RECORDS_PER_CHUNK: usize = 4096;
/// Code ceiling of `timed_records_per_chunk`: a chunk's cells.
pub const MAX_TIMED_RECORDS_PER_CHUNK: usize = 32_768;
/// Default of `timed_max_unloaded_ticks`: seven days of the running world.
pub const DEFAULT_TIMED_MAX_UNLOADED_TICKS: u32 = 7 * 24 * 3_600 * TICK_HZ;
/// Code ceiling of `timed_max_unloaded_ticks`: a year, as long as the longest stage.
pub const MAX_TIMED_MAX_UNLOADED_TICKS: u32 = 365 * 24 * 3_600 * TICK_HZ;

/// Blocks that become one another without an end of their own: so many follow in one look at the
/// cell, and the last goes on from there. A stage lasts a second at least, so one looked at in time is
/// far from it.
const MAX_ENDS: usize = 16;

/// What the blocks that change with time may do in one tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimedLimits {
    /// Changes made.
    pub per_tick: usize,
    /// Of those, in one chunk.
    pub per_chunk: usize,
    /// Speeds judged again.
    pub checks: usize,
    /// Ticks before a change that could not be made is tried again.
    pub retry_ticks: u32,
}

impl Default for TimedLimits {
    fn default() -> Self {
        Self {
            per_tick: DEFAULT_TIMED_CHANGES_PER_TICK,
            per_chunk: DEFAULT_TIMED_CHANGES_PER_CHUNK_PER_TICK,
            checks: DEFAULT_TIMED_CHECKS_PER_TICK,
            retry_ticks: super::DEFAULT_REVERT_RETRY_TICKS,
        }
    }
}

impl Bounded for TimedLimits {
    fn clamped(self) -> Self {
        Self {
            per_tick: self.per_tick.clamp(1, MAX_TIMED_CHANGES_PER_TICK),
            per_chunk: self.per_chunk.clamp(1, MAX_TIMED_CHANGES_PER_TICK),
            checks: self.checks.clamp(1, MAX_TIMED_CHECKS_PER_TICK),
            retry_ticks: self.retry_ticks.clamp(1, MAX_REVERT_RETRY_TICKS),
        }
    }
}

/// What the rules read of the world they run in, the same for the whole run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimedWorld {
    pub seed: u64,
    /// The world's clock when it was opened: since when a chunk that was loaded as the world stopped
    /// has been away.
    pub opened: u64,
    /// The most the time a chunk spends unloaded counts for (`timed_max_unloaded_ticks`).
    pub max_unloaded_ticks: u64,
    /// The most cells one chunk keeps something of (`timed_records_per_chunk`).
    pub max_per_chunk: usize,
}

impl Default for TimedWorld {
    fn default() -> Self {
        Self {
            seed: 0,
            opened: 0,
            max_unloaded_ticks: DEFAULT_TIMED_MAX_UNLOADED_TICKS.into(),
            max_per_chunk: DEFAULT_TIMED_RECORDS_PER_CHUNK,
        }
    }
}

/// The rules of every block that changes with time, on a world's ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TimedRules {
    /// By block id: its type's rule, and which stage it is, for a state that does not stay as it is.
    /// Of a block of several cells (ADR 0056), its first part alone. Empty when no block has any.
    of: Vec<Option<(u16, u16)>>,
    rules: Vec<Rule>,
    /// What all of them read together.
    pub(crate) looks: Looks,
    pub(crate) world: TimedWorld,
}

/// A type's rule.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Rule {
    process: Process,
    /// The property whose values are its stages; `None`: it has one.
    property: Option<PropertyId>,
    /// What it is once over, and whether that keeps the values both have.
    becomes: Option<(BlockType, bool)>,
    /// Whether what it gives when it goes comes out of it then.
    gives: bool,
    /// Whether it starts again once over.
    restarts: bool,
    /// How each state is turned.
    turns: Vec<CellTurn>,
    /// It goes on while they all hold.
    needs: Vec<Test>,
    /// Each that holds changes its speed, by so many hundredths of it.
    speeds: Vec<(Test, u16)>,
    /// What those tests read.
    looks: Looks,
    /// What judging them once weighs, 1 at least.
    cost: usize,
    while_unloaded: bool,
}

/// What is kept of a cell whose block changes with time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Held {
    /// The state that stands there.
    pub id: BlockId,
    pub record: ProcessRecord,
    /// Whether what is around it was looked at since it began. Until then it stands still, and the
    /// time that takes is not lost.
    judged: bool,
    /// When its block is next to change.
    pub(crate) turn: Option<u64>,
}

/// Where a block that changes with time is, for whoever asks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Progress {
    /// Its stage, from 0, and how many there are.
    pub stage: usize,
    pub stages: usize,
    /// The world's clock when its block is next to change; `None`: not as things are around it.
    pub turn: Option<u64>,
    /// How fast it goes ([`FULL_SPEED`]); `None`: what is around it was not looked at yet.
    pub speed: Option<u16>,
    pub while_unloaded: bool,
}

impl Rule {
    /// `content`'s rule for the type `block`; `None` when the world's registry has nothing of what it
    /// names (the content's loader checked it against its own).
    fn new(
        content: &game_content::blocks::TimedRule,
        block: BlockType,
        names: &Names<'_>,
    ) -> Option<Self> {
        let registry = names.registry;
        let property = match &content.property {
            Some(name) => Some(registry.property_id(block, name)?),
            None => None,
        };
        let mut gives_then = false;
        let (end, becomes) = match &content.end {
            TimedEnd::Stops => (ProcessEnd::Stops, None),
            TimedEnd::Restarts => (ProcessEnd::Restarts, None),
            TimedEnd::Becomes {
                block,
                keeps,
                gives,
            } => {
                gives_then = *gives;
                let becomes = (registry.type_of(block)?, keeps.unwrap_or(true));
                (ProcessEnd::Leaves, Some(becomes))
            }
        };
        // None draws: the content's loader refuses `chance` here.
        let mut draws = 0;
        let needs = content.needs.iter();
        let needs: Vec<Test> = needs
            .map(|test| Test::new(test, names, &mut draws))
            .collect();
        let speeds = content.speeds.iter();
        let speeds: Vec<(Test, u16)> = speeds
            .map(|speed| (Test::new(&speed.test, names, &mut draws), speed.percent))
            .collect();
        let far = |cell: &[i8; 3]| cell.iter().map(|axis| axis.unsigned_abs()).max();
        let spread = registry
            .type_multi_cell(block)
            .and_then(|parts| parts.cells.iter().filter_map(far).max())
            .unwrap_or(0);
        let mut looks = Looks::default();
        for test in needs.iter().chain(speeds.iter().map(|(test, _)| test)) {
            test.looks(spread, &mut looks);
        }
        let speed_tests = content.speeds.iter().map(|speed| &speed.test);
        let reads: usize = content
            .needs
            .iter()
            .chain(speed_tests)
            .map(game_content::blocks::ResponseTest::reads)
            .sum();
        Some(Self {
            process: Process::new(&content.lasts_ms, content.jitter, end),
            property,
            becomes,
            gives: gives_then,
            restarts: end == ProcessEnd::Restarts,
            turns: content.turns.clone(),
            needs,
            speeds,
            looks,
            cost: 1 + reads / 64,
            while_unloaded: content.while_unloaded,
        })
    }

    /// Whether something around it changes how fast it goes.
    fn is_tested(&self) -> bool {
        !self.needs.is_empty() || !self.speeds.is_empty()
    }

    /// The stage of the state `id`.
    fn stage(&self, registry: &BlockRegistry, id: BlockId) -> Option<u16> {
        match self.property {
            Some(property) => registry.value(id, property),
            None => Some(0),
        }
    }

    /// `id` in its stage `stage`; as it is when that is no stage of its.
    fn at_stage(&self, registry: &BlockRegistry, id: BlockId, stage: usize) -> BlockId {
        self.property
            .zip(u16::try_from(stage).ok())
            .and_then(|(property, stage)| registry.with_property(id, property, stage))
            .unwrap_or(id)
    }

    /// What takes the place of `id` once it is over.
    fn after(&self, registry: &BlockRegistry, id: BlockId) -> Option<BlockId> {
        let (block, keeps) = self.becomes?;
        if keeps {
            registry.like(id, block)
        } else {
            registry.default_state(block)
        }
    }

    /// The speed what is `around` gives the block `standing`. `Err`: only this chunk, not loaded,
    /// would tell.
    fn speed(&self, around: Around<'_>, standing: &Standing) -> Result<u16, ChunkPos> {
        let index = around.registry.state_index(standing.state).map(usize::from);
        let turn = index.and_then(|index| self.turns.get(index));
        let turn = turn.copied().unwrap_or(CellTurn::IDENTITY);
        if !settle(&self.needs, false, around, &standing.cells, turn)? {
            return Ok(0);
        }
        let mut percents = Vec::with_capacity(self.speeds.len());
        for (test, percent) in &self.speeds {
            if test.said(around, &standing.cells, turn)? {
                percents.push(*percent);
            }
        }
        Ok(speed_of(percents))
    }
}

impl TimedRules {
    /// The rules of `content` on `registry`'s ids, in `world`. A type or a property the registry
    /// lacks never changes.
    #[must_use]
    pub fn new(content: &Timed, registry: &BlockRegistry, world: TimedWorld) -> Self {
        let mut all = Self {
            world,
            ..Self::default()
        };
        if content.types.is_empty() {
            return all;
        }
        let names = Names::new(&content.tags, registry);
        let mut index = std::collections::BTreeMap::new();
        for (name, rule) in &content.types {
            let Some(block) = registry.type_of(name) else {
                continue;
            };
            let rule = Rule::new(rule, block, &names);
            if let (Some(rule), Ok(at)) = (rule, u16::try_from(all.rules.len())) {
                all.looks.around = all.looks.around.max(rule.looks.around);
                all.looks.blocks.join(&rule.looks.blocks);
                all.looks.up = all.looks.up.max(rule.looks.up);
                index.insert(block, at);
                all.rules.push(rule);
            }
        }
        let of = |id: BlockId| {
            let at = *index.get(&registry.block_type(id)?)?;
            let rule = all.rules.get(usize::from(at))?;
            let first = registry.as_part(id, 0);
            if first.is_some_and(|first| first != registry.canonical(id)) {
                return None;
            }
            let stage = rule.stage(registry, id)?;
            rule.process.ends_stage(stage.into()).then_some((at, stage))
        };
        let of: Vec<Option<(u16, u16)>> = registry.ids().map(of).collect();
        if of.iter().any(Option::is_some) {
            all.of = of;
        }
        all
    }

    /// The world's clock when it was opened.
    pub(crate) fn opened(&self) -> u64 {
        self.world.opened
    }

    /// Whether no block changes with time.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// Whether the state `id` does not stay as it is.
    pub(crate) fn changes(&self, id: BlockId) -> bool {
        self.of.get(usize::from(id.0)).is_some_and(Option::is_some)
    }

    /// Whether `blocks` may hold such a state.
    pub(crate) fn may_change(&self, blocks: &ChunkStorage) -> bool {
        !self.is_empty() && blocks.may_hold(|id| self.changes(id))
    }

    /// The rule of the state `id`, and its stage.
    fn rule(&self, id: BlockId) -> Option<(&Rule, usize)> {
        let (rule, stage) = (*self.of.get(usize::from(id.0))?)?;
        Some((self.rules.get(usize::from(rule))?, stage.into()))
    }

    /// Where the block `held` is of is.
    pub(crate) fn progress(&self, registry: &BlockRegistry, held: Held) -> Option<Progress> {
        let (rule, stage) = self.rule(held.id)?;
        let stages = rule.property.and_then(|property| {
            let properties = registry.properties(registry.block_type(held.id)?);
            Some(properties.get(usize::from(property.0))?.values.len())
        });
        Some(Progress {
            stage,
            stages: stages.unwrap_or(1),
            turn: held.turn,
            speed: held.judged.then_some(held.record.speed),
            while_unloaded: rule.while_unloaded,
        })
    }

    /// Whether `a` and `b` are states of one type that change.
    fn alike(&self, a: BlockId, b: BlockId) -> bool {
        let rule = |id: BlockId| Some((*self.of.get(usize::from(id.0))?)?.0);
        rule(a).is_some_and(|a| Some(a) == rule(b))
    }

    /// Whether what `was` gives when it goes comes out of it as time makes it `is`: it says so, and that is
    /// another block.
    pub(crate) fn gives(&self, registry: &BlockRegistry, was: BlockId, is: BlockId) -> bool {
        self.rule(was).is_some_and(|(rule, _)| rule.gives)
            && registry.block_type(was) != registry.block_type(is)
    }

    /// Whether something around the state `id` changes how fast it goes.
    fn is_tested(&self, id: BlockId) -> bool {
        self.rule(id).is_some_and(|(rule, _)| rule.is_tested())
    }

    /// The state `id`, which comes at `at` at the tick `now`, as it begins; `None` when it stays as it
    /// is.
    fn begin(&self, at: BlockPos, id: BlockId, now: u64) -> Option<Held> {
        let (rule, stage) = self.rule(id)?;
        let judged = !rule.is_tested();
        let speed = if judged { FULL_SPEED } else { 0 };
        let seed = process_seed(self.world.seed, at, now);
        let record = rule.process.begin(stage, now, speed, seed);
        Some(self.to_come(
            Held {
                id,
                record,
                judged,
                turn: None,
            },
            now,
        ))
    }

    /// `held` with the tick its block is next to change: at once when it is not in the stage its time
    /// says.
    fn to_come(&self, held: Held, now: u64) -> Held {
        let turn = self.rule(held.id).and_then(|(rule, stage)| {
            match rule.process.reached(&held.record, now) {
                Reached::Stage(reached) if reached == stage => rule.process.next(&held.record, now),
                Reached::Stage(_) | Reached::Over => Some(now),
            }
        });
        Held { turn, ..held }
    }

    /// What `held`, at `at`, is at the tick `now`, and what is kept of it from then on: nothing once
    /// it stays as it is. The blocks it became on the way count from the very tick the one before was
    /// over.
    pub(crate) fn aged(
        &self,
        registry: &BlockRegistry,
        at: BlockPos,
        held: Held,
        now: u64,
    ) -> (BlockId, Option<Held>) {
        let mut held = held;
        for _ in 0..MAX_ENDS {
            let Some((rule, own)) = self.rule(held.id) else {
                return (held.id, None);
            };
            let next = match rule.process.reached(&held.record, now) {
                Reached::Stage(stage) if stage == own => {
                    return (held.id, Some(self.to_come(held, now)));
                }
                Reached::Stage(stage) => {
                    let id = rule.at_stage(registry, held.id, stage);
                    let kept = self
                        .changes(id)
                        .then(|| self.to_come(Held { id, ..held }, now));
                    return (id, kept);
                }
                Reached::Over => rule.after(registry, held.id),
            };
            // A type the registry lacks makes no rule ([`Rule::new`]).
            let Some(id) = next else {
                return (held.id, None);
            };
            let over = rule.process.over(&held.record).unwrap_or(now).min(now);
            match self.begin(at, id, over) {
                Some(next) => held = next,
                None => return (id, None),
            }
        }
        (held.id, self.begin(at, held.id, now))
    }

    /// What is kept of the cell `at` where `before` was, now that the state `id` of the same type stands
    /// there: the same while it is in the same stage, else the beginning of the one it is in, at the
    /// speed it had. `None` when it stays as it is.
    fn put(&self, at: BlockPos, before: Held, id: BlockId, now: u64) -> Option<Held> {
        let (rule, stage) = self.rule(id)?;
        if self.rule(before.id).is_some_and(|(_, was)| was == stage) {
            return Some(Held { id, ..before });
        }
        let seed = process_seed(self.world.seed, at, now);
        let record = rule.process.begin(stage, now, before.record.speed, seed);
        let put = Held {
            id,
            record,
            judged: before.judged,
            turn: None,
        };
        Some(self.to_come(put, now))
    }

    /// The speed what is `around` gives the block of the state `id` at `at`; `None` when a part of it is
    /// missing: it is on its way out. `Err`: only this chunk, not loaded, would tell.
    pub(crate) fn judge(
        &self,
        around: Around<'_>,
        at: BlockPos,
        id: BlockId,
    ) -> Result<Option<u16>, ChunkPos> {
        let Some((rule, _)) = self.rule(id) else {
            return Ok(None);
        };
        match standing(around.world, around.registry, id, at)? {
            Some(standing) => rule.speed(around, &standing).map(Some),
            None => Ok(None),
        }
    }

    /// What judging the speed of the state `id` weighs, 1 at least.
    pub(crate) fn cost(&self, id: BlockId) -> usize {
        self.rule(id).map_or(1, |(rule, _)| rule.cost)
    }

    /// Whether a block of `from` that becomes one of `to`, its cell's fluid as it was, may change what
    /// some test says of its surroundings.
    pub(crate) fn shows(&self, registry: &BlockRegistry, from: BlockId, to: BlockId) -> bool {
        // The other parts change with the first, and are not looked at here.
        if registry.is_part(from) {
            return true;
        }
        let looked_for = |id| {
            let block = registry.block_type(id);
            block.is_some_and(|block| self.looks.blocks.hold(block))
        };
        let stops_sky = |id| game_voxel::light::is_sky_blocker(registry, id);
        (self.looks.around.is_some() && (looked_for(from) || looked_for(to)))
            || (self.looks.up.is_some() && stops_sky(from) != stops_sky(to))
    }
}

#[cfg(test)]
mod tests;
