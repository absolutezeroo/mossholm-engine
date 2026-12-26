//! Blocks that cover what is around them (ADR 0060): the content's `spreads` components on
//! the world's ids ([`SpreadRules`]). What is judged is the cell to take, never the cover: nearly every
//! cell of a ground is a cover with nothing to take, and costs nothing (INV-30). A cell is looked at:
//!
//! - when something its judgement reads changed near it, as the frame tells ([`super::marks`]);
//! - when its chunk loads, if that one was changed since it was generated ([`SpreadRules::scan`]):
//!   what waited there is found again, and what the generator left bare stays so until something
//!   changes near it;
//! - when the chunk that would tell comes.
//!
//! One that a cover may take is owed a change some time later ([`updates`]), then judged again: it
//! becomes the nearest cover still there (`edit::frame`). That is a change like any other, so the front
//! goes on by itself and ends where nothing is left to take: the content's covers never go round.
//! Nothing of it is stored, and the time a chunk is away does not count.

use std::collections::BTreeMap;

use super::{Bounded, MAX_REVERT_RETRY_TICKS};
use game_content::blocks::{ResponseTest, SpreadReach, Spreads};
use game_sim::TICK_HZ;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, Cell, ChunkPos, ChunkStorage, LocalPos,
    registry::BlockType, shape::CellTurn,
};

pub(crate) mod updates;

pub use updates::SpreadUpdates;

use super::around::{Around, Looks, Names, Said, Test, settle};
use super::falls::draw;
use super::marks::Changed;
use super::timed::alone;
use super::{RevertRules, TimedRules};

/// Default of `spread_changes_per_tick`.
pub const DEFAULT_SPREAD_CHANGES_PER_TICK: usize = 128;
/// Code ceiling of `spread_changes_per_tick`.
pub const MAX_SPREAD_CHANGES_PER_TICK: usize = 4096;
/// Default of `spread_changes_per_chunk_per_tick`.
pub const DEFAULT_SPREAD_CHANGES_PER_CHUNK_PER_TICK: usize = 16;
/// Default of `spread_checks_per_tick`.
pub const DEFAULT_SPREAD_CHECKS_PER_TICK: usize = 1024;
/// Code ceiling of `spread_checks_per_tick`.
pub const MAX_SPREAD_CHECKS_PER_TICK: usize = 16_384;
/// Default of `max_spreads_per_chunk`: four layers of a chunk.
pub const DEFAULT_MAX_SPREADS_PER_CHUNK: usize = 4096;
/// Code ceiling of `max_spreads_per_chunk`: a chunk's cells.
pub const MAX_SPREADS_PER_CHUNK: usize = 32_768;

/// Cells read that weigh as one cell judged.
const READS_PER_CHECK: usize = 64;

/// What the blocks that spread may do in one tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SpreadLimits {
    /// Cells taken.
    pub per_tick: usize,
    /// Of those, in one chunk.
    pub per_chunk: usize,
    /// Cells judged.
    pub checks: usize,
    /// The most cells of one chunk that wait to be taken.
    pub max_per_chunk: usize,
    /// Ticks before a change that could not be made is tried again.
    pub retry_ticks: u32,
}

impl Default for SpreadLimits {
    fn default() -> Self {
        Self {
            per_tick: DEFAULT_SPREAD_CHANGES_PER_TICK,
            per_chunk: DEFAULT_SPREAD_CHANGES_PER_CHUNK_PER_TICK,
            checks: DEFAULT_SPREAD_CHECKS_PER_TICK,
            max_per_chunk: DEFAULT_MAX_SPREADS_PER_CHUNK,
            retry_ticks: super::DEFAULT_REVERT_RETRY_TICKS,
        }
    }
}

impl Bounded for SpreadLimits {
    fn clamped(self) -> Self {
        Self {
            per_tick: self.per_tick.clamp(1, MAX_SPREAD_CHANGES_PER_TICK),
            per_chunk: self.per_chunk.clamp(1, MAX_SPREAD_CHANGES_PER_TICK),
            checks: self.checks.clamp(1, MAX_SPREAD_CHECKS_PER_TICK),
            max_per_chunk: self.max_per_chunk.clamp(1, MAX_SPREADS_PER_CHUNK),
            retry_ticks: self.retry_ticks.clamp(1, MAX_REVERT_RETRY_TICKS),
        }
    }
}

/// The rules of every block that spreads, on a world's ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SpreadRules {
    /// By block id: which of `targets` it is, for a state some cover takes. Empty when none is.
    of: Vec<Option<u16>>,
    /// By block id: whether it is a cover.
    covers: Vec<bool>,
    targets: Vec<Target>,
    rules: Vec<Rule>,
    /// What judging a cell reads, from that cell.
    pub(crate) looks: Looks,
    /// How far from a cell a cover may be, along any axis.
    reach: u8,
}

/// A type some cover takes.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Target {
    /// The rules of its covers.
    rules: Vec<usize>,
    /// The cells judging one of it reads, at most.
    reads: usize,
}

/// A cover's rule.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Rule {
    cover: BlockType,
    /// Where a cover of a cell may be, from that cell, the nearest first, each with the square of how
    /// far it is.
    from: Vec<([i32; 3], u32)>,
    at_least: usize,
    /// How long a cell takes, in ticks, and how much shorter or longer that may be, in a hundredth.
    after: u32,
    jitter: u8,
    /// How each state of the cover is turned.
    turns: Vec<CellTurn>,
    /// What the cover needs, and the cell to take.
    needs: Vec<Test>,
    target_needs: Vec<Test>,
    keeps: bool,
}

/// What a cell that may be taken becomes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Taken {
    /// What stands there.
    pub(crate) here: BlockId,
    pub(crate) to: BlockId,
    /// In how many ticks, when that begins now.
    pub(crate) after: u32,
}

/// What a cover's rule finds around a cell, each distance squared.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Seen {
    /// How far its nearest cover is, when there are as many as it asks for.
    near: Option<u32>,
    /// This chunk, not loaded, may hold one no nearer than that, which would make them enough or be the
    /// nearest.
    unknown: Option<(u32, ChunkPos)>,
}

/// Where the covers of a cell may be, those of `reach` seen from the other end.
fn seen_from(reach: SpreadReach) -> Vec<([i32; 3], u32)> {
    let across = -i32::from(reach.within)..=i32::from(reach.within);
    let mut from: Vec<([i32; 3], u32)> = (-i32::from(reach.up)..=i32::from(reach.down))
        .flat_map(|y| across.clone().map(move |z| (y, z)))
        .flat_map(|(y, z)| across.clone().map(move |x| [x, y, z]))
        .map(|at| {
            (
                at,
                at.iter()
                    .map(|axis| axis.unsigned_abs().pow(2))
                    .sum::<u32>(),
            )
        })
        .filter(|&(_, far)| far > 0)
        .collect();
    // Stable: at one distance, the lowest first, then by z and x.
    from.sort_by_key(|&(_, far)| far);
    from
}

/// `after_ms` in ticks, one at least. The content's bound, a day, fits.
fn ticks(after_ms: u64) -> u32 {
    let ticks = after_ms.saturating_mul(TICK_HZ.into()).div_ceil(1000);
    u32::try_from(ticks).unwrap_or(u32::MAX).max(1)
}

impl Rule {
    fn new(
        content: &game_content::blocks::SpreadRule,
        cover: BlockType,
        names: &Names<'_>,
    ) -> Self {
        // None draws: the content's loader refuses `chance` here.
        let mut draws = 0;
        let mut tests = |tests: &[ResponseTest]| -> Vec<Test> {
            let tests = tests.iter();
            tests
                .map(|test| Test::new(test, names, &mut draws))
                .collect()
        };
        Self {
            cover,
            from: seen_from(content.reach),
            at_least: content.at_least.into(),
            after: ticks(content.after_ms),
            jitter: content.jitter,
            turns: content.turns.clone(),
            needs: tests(&content.needs),
            target_needs: tests(&content.target_needs),
            keeps: content.keeps,
        }
    }

    /// What `here` becomes.
    fn makes(&self, registry: &BlockRegistry, here: BlockId) -> Option<BlockId> {
        if self.keeps {
            registry.like(here, self.cover)
        } else {
            registry.default_state(self.cover)
        }
    }

    /// How long the cell `at` takes when it begins at `now`.
    fn lasts(&self, at: BlockPos, now: u32) -> u32 {
        let (after, jitter) = (u64::from(self.after), u64::from(self.jitter));
        let least = after * 100_u64.saturating_sub(jitter) / 100;
        let more = after * 2 * jitter * u64::from(draw(at, now)) / (100 * 999);
        u32::try_from(least + more).unwrap_or(u32::MAX).max(1)
    }

    /// Whether the cell `at` holds one of its covers, with what that one needs.
    fn is_cover(&self, around: Around<'_>, at: BlockPos) -> Said {
        let Some(cell) = around.world.cell(at) else {
            return Err(at.chunk());
        };
        let registry = around.registry;
        if cell.is_mixed() || registry.block_type(cell.first) != Some(self.cover) {
            return Ok(false);
        }
        let index = registry.state_index(cell.first).map(usize::from);
        let turn = index.and_then(|index| self.turns.get(index));
        let turn = turn.copied().unwrap_or(CellTurn::IDENTITY);
        settle(&self.needs, false, around, &[at], turn)
    }

    /// Its covers around the cell `at`, when that one has what it needs.
    fn seen(&self, around: Around<'_>, at: BlockPos) -> Seen {
        let of = |near, unknown| Seen { near, unknown };
        // Its own first: most of what lies near a cover is not to be taken, and says so at once.
        match settle(&self.target_needs, false, around, &[at], CellTurn::IDENTITY) {
            Ok(true) => {}
            Ok(false) => return of(None, None),
            Err(chunk) => return of(None, Some((0, chunk))),
        }
        let (mut found, mut unknown) = (0, 0);
        let (mut nearest, mut missing) = (None, None);
        for &([x, y, z], far) in &self.from {
            let cover = at.x.checked_add(x).zip(at.y.checked_add(y));
            let cover = cover.zip(at.z.checked_add(z));
            let cover = cover.map(|((x, y), z)| BlockPos::new(x, y, z));
            let Some(cover) = cover.filter(|cover| cover.is_in_world()) else {
                continue;
            };
            match self.is_cover(around, cover) {
                Ok(true) => {
                    found += 1;
                    nearest = nearest.or(Some(far));
                    if found >= self.at_least {
                        return of(nearest, missing);
                    }
                }
                Ok(false) => {}
                Err(chunk) => {
                    unknown += 1;
                    missing = missing.or(Some((far, chunk)));
                }
            }
        }
        let missing = missing.filter(|_| found + unknown >= self.at_least);
        let nearer =
            |(far, chunk): (u32, ChunkPos)| (nearest.map_or(far, |near| near.min(far)), chunk);
        of(None, missing.map(nearer))
    }
}

impl SpreadRules {
    /// The rules of `content` on `registry`'s ids. A state that `timed` or `reverts` changes by itself
    /// is not taken: it is to be something else already. A type the registry lacks spreads nowhere.
    #[must_use]
    pub fn new(
        content: &Spreads,
        registry: &BlockRegistry,
        timed: &TimedRules,
        reverts: &RevertRules,
    ) -> Self {
        let mut all = Self::default();
        if content.types.is_empty() {
            return all;
        }
        let names = Names::new(&content.tags, registry);
        let mut targets: BTreeMap<BlockType, Target> = BTreeMap::new();
        for (name, rule) in &content.types {
            let Some(cover) = registry.type_of(name) else {
                continue;
            };
            for block in rule.onto.iter().filter_map(|name| registry.type_of(name)) {
                let target = targets.entry(block).or_default();
                target.rules.push(all.rules.len());
                target.reads += rule.reads();
            }
            let SpreadReach { within, up, down } = rule.reach;
            let far = within.max(up).max(down);
            let rule = Rule::new(rule, cover, &names);
            all.add_looks(&rule, far);
            all.reach = all.reach.max(far);
            all.rules.push(rule);
        }
        let mut index = BTreeMap::new();
        for (block, target) in targets {
            // As many types as blocks at most, which are numbered so.
            if let Ok(at) = u16::try_from(all.targets.len()) {
                index.insert(block, at);
                all.targets.push(target);
            }
        }
        let of = |id: BlockId| {
            let target = *index.get(&registry.block_type(id)?)?;
            let changes = timed.changes(id) || reverts.of(id).is_some();
            (!changes).then_some(target)
        };
        let of: Vec<Option<u16>> = registry.ids().map(of).collect();
        if of.iter().any(Option::is_some) {
            let is_cover = |id: BlockId| {
                let block = registry.block_type(id);
                all.rules.iter().any(|rule| Some(rule.cover) == block)
            };
            all.covers = registry.ids().map(is_cover).collect();
            all.of = of;
        }
        all
    }

    /// Adds what judging a cell by `rule` reads, its covers being `far` from it at most.
    fn add_looks(&mut self, rule: &Rule, far: u8) {
        let (mut cover, mut target) = (Looks::default(), Looks::default());
        for test in &rule.needs {
            test.looks(0, &mut cover);
        }
        for test in &rule.target_needs {
            test.looks(0, &mut target);
        }
        let around = far.saturating_add(cover.around.unwrap_or(0));
        let looks = &mut self.looks;
        looks.around = looks.around.max(target.around).max(Some(around));
        let above_cover = cover.up.map(|up| up.saturating_add(far));
        looks.up = looks.up.max(target.up).max(above_cover);
    }

    /// Whether no block is ever taken.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// The type of the state `id`, when some cover takes it.
    fn target(&self, id: BlockId) -> Option<&Target> {
        let at = (*self.of.get(usize::from(id.0))?)?;
        self.targets.get(usize::from(at))
    }

    /// Whether some cover takes the state `id`.
    fn takes(&self, id: BlockId) -> bool {
        self.target(id).is_some()
    }

    fn is_cover(&self, id: BlockId) -> bool {
        self.covers.get(usize::from(id.0)).copied().unwrap_or(false)
    }

    /// What judging a cell that holds `here` weighs, 1 at least.
    pub(crate) fn cost(&self, here: Option<BlockId>) -> usize {
        let target = here.and_then(|here| self.target(here));
        1 + target.map_or(0, |target| target.reads) / READS_PER_CHECK
    }

    /// What takes the cell `at` at `now`, the nearest of its covers; `None` when none does. `Err`: only
    /// this chunk, not loaded, would tell whether one does, or which.
    pub(crate) fn judge(
        &self,
        around: Around<'_>,
        at: BlockPos,
    ) -> Result<Option<Taken>, ChunkPos> {
        let registry = around.registry;
        let here = alone(around.world, at);
        let Some((here, target)) = here.and_then(|here| Some((here, self.target(here)?))) else {
            return Ok(None);
        };
        let fluid = around.world.fluid(at);
        let holds_fluid = fluid.is_some_and(|fluid| fluid != BlockId::AIR);
        // Each with the rule it comes from: at one distance, the first of them.
        let mut nearest: Option<((u32, usize), Taken)> = None;
        let mut unknown: Vec<((u32, usize), ChunkPos)> = Vec::new();
        for &index in &target.rules {
            let Some(rule) = self.rules.get(index) else {
                continue;
            };
            // One that would push the fluid out of the cell leaves it.
            let to = rule.makes(registry, here);
            let to = to.filter(|&to| !holds_fluid || registry.holds_fluid(Cell::single(to)));
            let Some(to) = to else {
                continue;
            };
            let seen = rule.seen(around, at);
            if let Some(far) = seen.near
                && nearest.is_none_or(|(nearest, _)| (far, index) < nearest)
            {
                let after = rule.lasts(at, around.now);
                nearest = Some(((far, index), Taken { here, to, after }));
            }
            unknown.extend(seen.unknown.map(|(far, chunk)| ((far, index), chunk)));
        }
        // A cover of another type that may be nearer would take it instead; of the same, no matter.
        let first = unknown.into_iter().find(|&((far, index), _)| {
            nearest.is_none_or(|(nearest, _)| index != nearest.1 && (far, index) < nearest)
        });
        match first {
            Some((_, chunk)) => Err(chunk),
            None => Ok(nearest.map(|(_, taken)| taken)),
        }
    }

    /// The cells of a chunk that comes back that may wait to be taken: those near a cover of its own
    /// (some a little farther than it reaches), and near enough to its edge for one beside it.
    pub(crate) fn scan(&self, blocks: &ChunkStorage) -> Vec<LocalPos> {
        if self.is_empty() || !blocks.may_hold(|id| self.takes(id)) {
            return Vec::new();
        }
        let mut near = Changed::default();
        if blocks.may_hold(|id| self.is_cover(id)) {
            for at in LocalPos::all().filter(|&at| self.is_cover(blocks.get(at))) {
                near.around(at, self.reach);
            }
        }
        let inside = u16::from(self.reach)..CHUNK_SIZE as u16 - u16::from(self.reach);
        let is_inside = |at: LocalPos| {
            [at.x(), at.y(), at.z()]
                .iter()
                .all(|at| inside.contains(at))
        };
        LocalPos::all()
            .filter(|&at| self.takes(blocks.get(at)))
            .filter(|&at| !is_inside(at) || near.marks(at)[0])
            .collect()
    }
}

#[cfg(test)]
mod tests;
