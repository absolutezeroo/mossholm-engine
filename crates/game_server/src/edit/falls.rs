//! Blocks that come down when nothing is left under them (step K12, ADR 0045, amendment of
//! 2026-12-22): the content's `falls` components on the world's ids ([`FallRules`]), and the
//! pure [`FallRules::judge`] of one of them: does it stay, and if not, where does the run of the
//! same block above it land. The frame applies a plan as one set of changes ([`frame`]): no block
//! is ever in the air, so a stop, an unload or a budget cannot lose or double one.
//!
//! A block is judged by events only (INV-30): it was placed, what was under it changed, its
//! chunk loads ([`FallRules::scan`]), or its turn came ([`FallUpdates::turns`]: the time it hangs
//! first, a fall longer than one goes, a player standing where it would come). What stops it is
//! what it cannot pass: any block neither air nor `replaceable`, the bottom of the world, a fluid
//! it floats on. How well that block holds it is judged when it lands, never where it stands: a
//! block placed on a post stays there. A cell not loaded stops it until it loads, a player until
//! they leave.
//!
//! A type with a `span` (step K18) stays over nothing while its sides hold it: a cell at most
//! `span` steps away, through blocks that span too, stands on something or shows the full side of
//! a block that never falls ([`Fall::beside`]). So a change also has the blocks it may have held
//! judged ([`FallRules::leaning`]), and a roof wider than its blocks span caves in from there, each
//! layer less wide than the one under it. Of a run, only the blocks nothing else holds come down.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::sync::Arc;

use game_content::{BadLanding, FallRule, InFluid};
use game_protocol::FallenColumn;
use game_sim::TICK_HZ;
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, BlockType, Cell, ChunkPos, ChunkStorage, Face,
    FaceSupport, LocalPos, SupportScan,
};

use super::flow::{SIDES, Schedule};
use super::scheduled::ticks;

mod frame;

pub(crate) use frame::{Bodies, Fallen, Falls};

/// Default of `fall_max_column_cells`.
pub const DEFAULT_FALL_MAX_COLUMN_CELLS: usize = 64;
/// Code ceiling of `fall_max_column_cells`.
pub const MAX_FALL_COLUMN_CELLS: usize = 256;
/// Default of `fall_max_distance`.
pub const DEFAULT_FALL_MAX_DISTANCE: u16 = 64;
/// Code ceiling of `fall_max_distance`: the content's own bound.
pub const MAX_FALL_DISTANCE: u16 = game_content::MAX_FALL_DISTANCE;
/// Default of `fall_retry_ticks`: a third of a second.
pub const DEFAULT_FALL_RETRY_TICKS: u32 = TICK_HZ / 3;
/// Code ceiling of `fall_retry_ticks`: a minute.
pub const MAX_FALL_RETRY_TICKS: u32 = 60 * TICK_HZ;

/// What one fall may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FallLimits {
    /// Blocks that come down together, the lowest first: those above follow on their own.
    pub column: usize,
    /// Cells they come down at once, when their type has no bound of its own: past them they go
    /// on at the next tick.
    pub distance: u16,
    /// Ticks before a fall a player is in the way of is tried again.
    pub retry_ticks: u32,
}

impl Default for FallLimits {
    fn default() -> Self {
        Self {
            column: DEFAULT_FALL_MAX_COLUMN_CELLS,
            distance: DEFAULT_FALL_MAX_DISTANCE,
            retry_ticks: DEFAULT_FALL_RETRY_TICKS,
        }
    }
}

/// The server's falls: the content's rules, the turns to come, and counters since the start.
#[derive(Default, Debug)]
pub struct FallUpdates {
    pub rules: Arc<FallRules>,
    /// Blocks judged again at a later tick, counted from the server's start. In memory only: the
    /// scan of a chunk's next load finds what still hangs, but for a block that spans.
    pub turns: Schedule,
    /// The lowest block of each run stopped on its way down, by chunk: it goes on whatever is
    /// beside it, and its landing is still to come. In memory only.
    stopped: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// Falls made.
    pub made: u64,
    /// Blocks they brought down.
    pub cells: u64,
    /// Of those, broken where they landed.
    pub broken: u64,
    /// Falls put off for a player in the way.
    pub put_off: u64,
    /// Falls put off for want of room among the modified chunks.
    pub refused: u64,
}

impl FallUpdates {
    /// The blocks whose turn has come at `now`, at most `most`, chunk after chunk from the one
    /// after the last served.
    pub(super) fn due(&mut self, now: u32, most: usize) -> Vec<BlockPos> {
        let mut due = Vec::new();
        for chunk in self.turns.chunks() {
            if due.len() >= most {
                break;
            }
            self.turns.served(chunk);
            while due.len() < most
                && let Some(pos) = self.turns.next(chunk, now)
            {
                due.push(pos);
            }
        }
        due
    }

    /// Where the block at `pos` is in its fall; `hung`: it hung its time already.
    fn stage(&self, pos: BlockPos, hung: bool) -> Stage {
        let stopped = self.stopped.get(&pos.chunk());
        if stopped.is_some_and(|stopped| stopped.contains(&pos)) {
            Stage::Falling
        } else if hung {
            Stage::Hung
        } else {
            Stage::Stood
        }
    }

    /// The run whose lowest block is at `pos` stopped there on its way down.
    fn stop(&mut self, pos: BlockPos) {
        self.stopped.entry(pos.chunk()).or_default().insert(pos);
    }

    /// The block at `pos` is no longer one stopped on its way down.
    fn resume(&mut self, pos: BlockPos) {
        if let Some(stopped) = self.stopped.get_mut(&pos.chunk()) {
            stopped.remove(&pos);
            if stopped.is_empty() {
                self.stopped.remove(&pos.chunk());
            }
        }
    }

    /// `chunk` left the world: so does all that was to come in it.
    pub(crate) fn unloaded(&mut self, chunk: ChunkPos) {
        self.turns.unloaded(chunk);
        self.stopped.remove(&chunk);
    }

    /// A player is where the block at `pos` would come: tried again at `retry`.
    fn put_off(&mut self, pos: BlockPos, retry: u32) {
        self.put_off = self.put_off.saturating_add(1);
        self.turns.add(pos, retry);
    }
}

/// The content's `falls` components on the world's ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct FallRules {
    /// Each id's rule, by index into `rules`; empty when nothing falls.
    of: Vec<Option<u16>>,
    rules: Vec<Fall>,
    /// The widest `span` among them.
    span: u8,
}

/// One type's `falls` component.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Fall {
    area: FaceSupport,
    /// Ticks it hangs first.
    delay: u32,
    max_distance: Option<u16>,
    bad_landing: Landing,
    floats: bool,
    /// What it is where it lands in a fluid.
    wet: Option<BlockId>,
    /// What it is once landed.
    becomes: Option<BlockId>,
    /// Steps sideways to what may hold it over nothing; 0: nothing does.
    span: u8,
    /// Times out of a thousand it comes down when nothing holds it.
    chance: u16,
}

/// What becomes of a block that lands on something that cannot hold it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Landing {
    Breaks,
    Rests,
    Becomes(BlockId),
}

/// What is in a cell a block would come down to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Under {
    Open,
    /// It goes no further. The cell it lands on; `None` for what holds all of it: the bottom of
    /// the world, a fluid it floats on.
    Stops(Option<Cell>),
    /// The chunk there is not loaded.
    Unknown(ChunkPos),
    /// A player is there.
    Body,
}

/// What the cells beside a block over nothing do for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Beside {
    Holds,
    Nothing,
    /// Nothing known holds it, and a cell that may is in this chunk, not loaded.
    Unknown(ChunkPos),
}

/// Where a block asked about is in its fall.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    /// It stood until now, as far as is known.
    Stood,
    /// It hung its time.
    Hung,
    /// It was stopped on its way down.
    Falling,
}

/// What becomes of a block asked about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Judged {
    /// It stays: not one that falls, or something is under it.
    Stays,
    /// What is under it is in this chunk, not loaded.
    Unknown(ChunkPos),
    /// It would come down on a player.
    Body,
    /// It hangs this many ticks first.
    Hangs(u32),
    Falls(Plan),
}

/// One fall: the run of the same block from the one asked about up, as it lands.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Plan {
    /// Every cell it leaves or lands in, and the block that cell then holds.
    pub writes: BTreeMap<BlockPos, BlockId>,
    /// What clients are told, from the lowest.
    pub columns: Vec<FallenColumn>,
    pub cells: usize,
    /// Of those, the ones that broke.
    pub broken: usize,
    /// The cell over the run: what it holds stands on nothing now.
    pub over: BlockPos,
    /// The lowest block where it stopped short, and what it is judged again after.
    pub again: Option<(BlockPos, Again)>,
}

/// Why a fall stopped before its end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Again {
    /// It came down as far as one fall goes.
    Distance,
    Body,
    Unknown(ChunkPos),
}

/// The cell `cells` under `pos`.
fn below(pos: BlockPos, cells: u16) -> BlockPos {
    BlockPos::new(pos.x, pos.y.saturating_sub(i32::from(cells)), pos.z)
}

/// Goes sideways from `starts`, the nearest cells first, at most `steps` away: `enter` is given a
/// cell and the side it is come to from, and says whether to go on through it, or to stop there.
/// A cell gone through is given once, another from each side, a start never.
fn spread(
    starts: Vec<BlockPos>,
    steps: u8,
    mut enter: impl FnMut(BlockPos, Face) -> ControlFlow<(), bool>,
) {
    let mut through: BTreeSet<BlockPos> = starts.iter().copied().collect();
    let mut edge = starts;
    for _ in 0..steps {
        let mut next = Vec::new();
        for (from, side) in edge.iter().flat_map(|&from| SIDES.map(|side| (from, side))) {
            let at = side.neighbor(from);
            if through.contains(&at) {
                continue;
            }
            match enter(at, side) {
                ControlFlow::Break(()) => return,
                ControlFlow::Continue(true) => {
                    through.insert(at);
                    next.push(at);
                }
                ControlFlow::Continue(false) => {}
            }
        }
        edge = next;
    }
}

/// A draw out of a thousand for the block at `pos` at `now`: the same for the same two.
fn draw(pos: BlockPos, now: u32) -> u16 {
    let mut hash = now;
    for value in [pos.x, pos.y, pos.z] {
        hash = (hash ^ value as u32).wrapping_mul(0x9E37_79B1);
        hash ^= hash >> 15;
    }
    // Under a thousand: the cast is lossless.
    (hash % 1000) as u16
}

impl Fall {
    /// What is at `at`, for a block of this rule coming from above.
    fn under(
        &self,
        rules: &FallRules,
        registry: &BlockRegistry,
        at: BlockPos,
        read: &impl Fn(BlockPos) -> Option<(Cell, BlockId)>,
        stands_in: &impl Fn(BlockPos) -> bool,
    ) -> Under {
        if !at.is_in_world() {
            return Under::Stops(None);
        }
        let Some((cell, fluid)) = read(at) else {
            return Under::Unknown(at.chunk());
        };
        if !rules.passable(registry, cell) {
            return Under::Stops(Some(cell));
        }
        if self.floats && fluid != BlockId::AIR {
            return Under::Stops(None);
        }
        if stands_in(at) {
            return Under::Body;
        }
        Under::Open
    }

    /// What the cells beside `pos` do for a block of this rule there, over nothing (module doc).
    fn beside(
        &self,
        rules: &FallRules,
        registry: &BlockRegistry,
        pos: BlockPos,
        read: &impl Fn(BlockPos) -> Option<(Cell, BlockId)>,
    ) -> Beside {
        let mut found = Beside::Nothing;
        let wait = |found: &mut Beside, chunk| {
            // One is enough to wait for: the block is judged again when it loads.
            if *found == Beside::Nothing {
                *found = Beside::Unknown(chunk);
            }
        };
        spread(vec![pos], self.span, |at, side| {
            let holds = if at.is_in_world() {
                let Some((cell, _)) = read(at) else {
                    wait(&mut found, at.chunk());
                    return ControlFlow::Continue(false);
                };
                match rules.rule(cell) {
                    Some(other) if other.span > 0 => {
                        match other.under(rules, registry, below(at, 1), read, &|_| false) {
                            Under::Stops(_) => true,
                            Under::Unknown(chunk) => {
                                wait(&mut found, chunk);
                                return ControlFlow::Continue(true);
                            }
                            Under::Open | Under::Body => return ControlFlow::Continue(true),
                        }
                    }
                    // Loose: it holds nothing by its side.
                    Some(_) => false,
                    None => {
                        !rules.passable(registry, cell)
                            && registry
                                .cell_support_offered(cell, side.opposite())
                                .covers(FaceSupport::Full)
                    }
                }
            } else {
                // The edge of the world, as its bottom.
                true
            };
            if holds {
                found = Beside::Holds;
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(false)
        });
        found
    }

    /// `run` as it lands at `end`; `bounded`: it stopped there for having come down as far as
    /// its own rule lets it, when nothing else stopped it.
    fn land(
        &self,
        registry: &BlockRegistry,
        run: Run<'_>,
        end: Under,
        bounded: bool,
        read: impl Fn(BlockPos) -> Option<(Cell, BlockId)>,
    ) -> Plan {
        let mut to = below(run.pos, run.distance);
        let again = match end {
            Under::Stops(_) => None,
            Under::Open => (!bounded).then_some(Again::Distance),
            Under::Unknown(chunk) => Some(Again::Unknown(chunk)),
            Under::Body => Some(Again::Body),
        };
        let mut plan = Plan {
            writes: BTreeMap::new(),
            columns: Vec::new(),
            cells: run.blocks.len(),
            broken: 0,
            over: run.pos,
            again: again.map(|again| (to, again)),
        };
        // `None`: held whatever its underside asks.
        let mut on = match end {
            Under::Stops(on) => on,
            Under::Open | Under::Unknown(_) | Under::Body => None,
        };
        let mut stood = false;
        for &block in run.blocks {
            let from = plan.over;
            let holds = on.is_none_or(|cell| {
                registry
                    .cell_support_offered(cell, Face::PosY)
                    .covers(self.area)
            });
            let landed = if again.is_some() {
                // Stopped short: not down yet.
                Some(block)
            } else if end == Under::Open {
                None
            } else if holds {
                let wet = self
                    .wet
                    .filter(|_| read(to).is_some_and(|(_, fluid)| fluid != BlockId::AIR));
                Some(wet.or(self.becomes).unwrap_or(block))
            } else {
                match self.bad_landing {
                    Landing::Breaks => None,
                    Landing::Rests => Some(block),
                    Landing::Becomes(other) => Some(other),
                }
            };
            // Those that end alike come down as one, from the lowest of them.
            match plan.columns.last_mut() {
                Some(column) if stood == landed.is_some() => {
                    column.height = column.height.saturating_add(1);
                }
                _ => plan.columns.push(FallenColumn {
                    bottom: from,
                    height: 1,
                    distance: u16::try_from(from.y.saturating_sub(to.y)).unwrap_or(u16::MAX),
                }),
            }
            stood = landed.is_some();
            // Left, unless a block above it lands there.
            plan.writes.insert(from, BlockId::AIR);
            match landed {
                Some(state) => {
                    plan.writes.insert(to, state);
                    on = Some(Cell::single(state));
                    to = Face::PosY.neighbor(to);
                }
                None => plan.broken += 1,
            }
            plan.over = Face::PosY.neighbor(from);
        }
        if run.distance == 0 {
            // Landed where it was stopped: nothing to show coming down.
            plan.columns.clear();
        }
        plan
    }
}

/// The run of one block that comes down: from the one at `pos` up.
#[derive(Clone, Copy, Debug)]
struct Run<'a> {
    pos: BlockPos,
    distance: u16,
    blocks: &'a [BlockId],
}

/// What `layer` holds at `at`: air without a layer.
fn held(layer: Option<&ChunkStorage>, at: LocalPos) -> BlockId {
    layer.map_or(BlockId::AIR, |layer| layer.get(at))
}

impl FallRules {
    /// Whether a block that falls goes through what `cell` holds: nothing, or something
    /// replaceable, unless that falls too (a pile of such blocks would crush itself).
    fn passable(&self, registry: &BlockRegistry, cell: Cell) -> bool {
        !cell.is_mixed()
            && (cell.first == BlockId::AIR
                || registry.is(cell.first, BlockFlags::REPLACEABLE) && !self.falls(cell))
    }

    /// The rules of `content` (each type's `falls`, by type name) on `registry`'s ids. A type the
    /// registry lacks has none; a block it lacks is not turned into: the one that falls rests.
    #[must_use]
    pub fn new(content: &BTreeMap<String, FallRule>, registry: &BlockRegistry) -> Self {
        let named = |name: &String| registry.default_state(registry.type_of(name)?);
        let mut index: BTreeMap<BlockType, u16> = BTreeMap::new();
        let mut rules = Vec::new();
        for (name, rule) in content {
            let (Some(block), Ok(at)) = (registry.type_of(name), u16::try_from(rules.len())) else {
                continue;
            };
            index.insert(block, at);
            rules.push(Fall {
                area: rule.area,
                delay: if rule.delay_ms == 0 {
                    0
                } else {
                    ticks(rule.delay_ms)
                },
                max_distance: rule.max_distance,
                bad_landing: match &rule.bad_landing {
                    BadLanding::Breaks => Landing::Breaks,
                    BadLanding::Rests => Landing::Rests,
                    BadLanding::Becomes(name) => {
                        named(name).map_or(Landing::Rests, Landing::Becomes)
                    }
                },
                floats: rule.in_fluid == InFluid::Floats,
                wet: match &rule.in_fluid {
                    InFluid::Becomes(name) => named(name),
                    InFluid::Sinks | InFluid::Floats => None,
                },
                becomes: rule.becomes.as_ref().and_then(named),
                span: rule.span,
                chance: rule.chance,
            });
        }
        if rules.is_empty() {
            return Self::default();
        }
        Self {
            of: registry
                .ids()
                .map(|id| index.get(&registry.block_type(id)?).copied())
                .collect(),
            span: rules.iter().map(|rule| rule.span).max().unwrap_or(0),
            rules,
        }
    }

    /// Whether nothing falls.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The rule of the block `cell` holds, by index: a block that falls is alone in its cell.
    fn index(&self, cell: Cell) -> Option<u16> {
        let index = self.of.get(usize::from(cell.first.0)).copied().flatten()?;
        (!cell.is_mixed()).then_some(index)
    }

    /// The rule of the block `cell` holds.
    fn rule(&self, cell: Cell) -> Option<&Fall> {
        self.rules.get(usize::from(self.index(cell)?))
    }

    /// What judging the block of `cell` counts for among the tick's checks, and each block it
    /// brings down: one, and one more for every 32 cells its span has it look at.
    pub(crate) fn weight(&self, cell: Cell) -> usize {
        let span = self.rule(cell).map_or(0, |rule| usize::from(rule.span));
        1 + (2 * span * (span + 1) + 1) / 32
    }

    /// Whether the block of `cell`, at `pos`, comes down at `now` if nothing holds it: its
    /// `chance`.
    pub(crate) fn yields(&self, cell: Cell, pos: BlockPos, now: u32) -> bool {
        self.rule(cell)
            .is_some_and(|rule| draw(pos, now) < rule.chance)
    }

    /// The blocks over nothing that what was at `changed` may have held by their side: itself,
    /// or as what the block over it stood on. Those at `changed` or right over are the caller's to
    /// judge. Each cell is read a few times whatever the number of changes; a few cells per change
    /// where no block near it spans.
    pub(crate) fn leaning(
        &self,
        registry: &BlockRegistry,
        changed: &[BlockPos],
        read: impl Fn(BlockPos) -> Option<(Cell, BlockId)>,
    ) -> Vec<BlockPos> {
        let mut leaning = Vec::new();
        if self.span == 0 {
            return leaning;
        }
        let spans = |at: BlockPos| {
            read(at)
                .and_then(|(cell, _)| self.rule(cell))
                .filter(|rule| rule.span > 0)
        };
        let over = changed.iter().map(|&pos| Face::PosY.neighbor(pos));
        let over = over.filter(|&at| spans(at).is_some());
        let starts = changed.iter().copied().chain(over).collect();
        spread(starts, self.span, |at, _| {
            let Some(rule) = spans(at) else {
                return ControlFlow::Continue(false);
            };
            let under = rule.under(self, registry, below(at, 1), &read, &|_| false);
            if !matches!(under, Under::Stops(_)) {
                leaning.push(at);
            }
            ControlFlow::Continue(true)
        });
        leaning
    }

    /// Whether `cell` holds a block that falls.
    #[must_use]
    pub fn falls(&self, cell: Cell) -> bool {
        self.index(cell).is_some()
    }

    /// What becomes of the block at `pos` (module doc), `stage` being where it is in its fall: one
    /// stopped on its way down is held by nothing beside it, and lands where it is when something
    /// is under it by now. `read`: a cell and its fluid, `None` when not loaded; `stands_in`: a player is in that
    /// cell. Cells read: at most the run's, those it goes down and two more; two where it stays;
    /// for one that spans, those within its span twice, and again for each block of its run.
    pub(crate) fn judge(
        &self,
        registry: &BlockRegistry,
        pos: BlockPos,
        limits: FallLimits,
        stage: Stage,
        read: impl Fn(BlockPos) -> Option<(Cell, BlockId)>,
        stands_in: impl Fn(BlockPos) -> bool,
    ) -> Judged {
        let rule = read(pos).and_then(|(cell, _)| self.index(cell));
        let Some((rule, fall)) =
            rule.and_then(|rule| Some((rule, self.rules.get(usize::from(rule))?)))
        else {
            return Judged::Stays;
        };
        if fall.span > 0
            && stage != Stage::Falling
            && !matches!(
                fall.under(self, registry, below(pos, 1), &read, &stands_in),
                Under::Stops(_)
            )
        {
            match fall.beside(self, registry, pos, &read) {
                Beside::Holds => return Judged::Stays,
                Beside::Unknown(chunk) => return Judged::Unknown(chunk),
                Beside::Nothing => {}
            }
        }
        // Its own bound is part of its rule, never cut short: at most the content's ceiling.
        let most = fall.max_distance.unwrap_or(limits.distance).max(1);
        let mut distance: u16 = 0;
        let end = loop {
            let at = below(pos, distance.saturating_add(1));
            match fall.under(self, registry, at, &read, &stands_in) {
                Under::Open if distance == 0 && stage == Stage::Stood && fall.delay > 0 => {
                    return Judged::Hangs(fall.delay);
                }
                Under::Open if distance < most => distance += 1,
                end => break end,
            }
        };
        if distance == 0 {
            match end {
                // Stopped over what was not known, or over what was put there since.
                Under::Stops(_) if stage == Stage::Falling => {}
                Under::Open | Under::Stops(_) => return Judged::Stays,
                Under::Unknown(chunk) => return Judged::Unknown(chunk),
                Under::Body => return Judged::Body,
            }
        }
        // The cells above, while they hold the same block (each in its own state), and nothing
        // beside them holds it.
        let run: Vec<BlockId> = (pos.y..)
            .take(limits.column.max(1))
            .map_while(|y| {
                let at = BlockPos::new(pos.x, y, pos.z);
                let (cell, _) = read(at)?;
                (self.index(cell) == Some(rule)
                    && (y == pos.y
                        || fall.span == 0
                        || stage == Stage::Falling
                        || fall.beside(self, registry, at, &read) == Beside::Nothing))
                    .then_some(cell.first)
            })
            .collect();
        let run = Run {
            pos,
            distance,
            blocks: &run,
        };
        Judged::Falls(fall.land(registry, run, end, fall.max_distance.is_some(), read))
    }

    /// Adds to `scan` the blocks of a saved chunk that nothing holds up (the time they were to
    /// hang, the budget or a stop kept them there) and, on its lowest layer, those the chunk
    /// below may. Only of a chunk edited since it was generated: what generation left hanging
    /// stays until something near it changes, and so does a block that spans, whatever was left to
    /// judge of it: a chunk's natural roofs would all be judged for one edit made far from them.
    /// Off the tick; a chunk whose
    /// palette holds no such block costs no cell read.
    pub(crate) fn scan(
        &self,
        registry: &BlockRegistry,
        blocks: &ChunkStorage,
        parts: Option<&ChunkStorage>,
        fluids: Option<&ChunkStorage>,
        scan: &mut SupportScan,
    ) {
        let loose = |cell: Cell| self.rule(cell).filter(|rule| rule.span == 0);
        if self.is_empty() || !blocks.may_hold(|id| loose(Cell::single(id)).is_some()) {
            return;
        }
        let cell = |at: LocalPos| Cell {
            first: blocks.get(at),
            second: held(parts, at),
        };
        let origin = ChunkPos::new(0, 0, 0);
        for at in LocalPos::all() {
            let Some(fall) = loose(cell(at)) else {
                continue;
            };
            let (chunk, under) = Face::NegY.neighbor(origin.block(at)).split();
            if chunk != origin {
                if let Some(border) = scan.borders.get_mut(Face::NegY as usize) {
                    border.push(at);
                }
            } else if self.passable(registry, cell(under))
                && !(fall.floats && held(fluids, under) != BlockId::AIR)
            {
                scan.unsupported.push(at);
            }
        }
    }
}

#[cfg(test)]
mod tests;
