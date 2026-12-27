//! What keeps a fluid (ADR 0098): the content's `reservoir`, `draws` and `drains` components on the world's
//! ids ([`ReservoirRules`]), and which of these blocks have something to do, and when ([`updates`]). What
//! each holds is the world's (`world::BlockFluids`), and moving it a step of the frame
//! (`edit::frame::reservoirs`). Where it may go from one, for who asks, is read by [`circuit`].
//!
//! A block that found nothing to move, or no room for it, sleeps until something it depends on changes: what
//! it or one against it holds, a block or a fluid there, a chunk that comes. So one that has nothing to do
//! costs nothing (INV-30).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_content::blocks::{PourRule, ReservoirRule, Reservoirs};
use game_sim::VoxelWorld;
use game_voxel::fluid::FluidState;
use game_voxel::shape::CellTurn;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkStorage, Face, LocalPos};

use super::Bounded;
use super::scheduled::ticks;

pub(crate) mod circuit;
pub(crate) mod updates;

pub use updates::ReservoirUpdates;
pub(crate) use updates::Went;

/// What a source of a fluid comes to.
pub(crate) const SOURCE_AMOUNT: u32 = game_content::blocks::SOURCE_AMOUNT;
/// A source, among the states of a fluid.
pub(crate) const SOURCE: FluidState = FluidState {
    level: 0,
    falling: false,
};

/// Whether a block may make `source` in `cell`: no other fluid lies there, nor a source already, and the cell
/// takes one.
pub(crate) fn may_lie(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    cell: BlockPos,
    source: BlockId,
) -> bool {
    let (Some(lies), Some(there)) = (world.fluid(cell), world.cell(cell)) else {
        return false;
    };
    let another = lies != BlockId::AIR
        && (registry.block_type(lies) != registry.block_type(source)
            || registry.fluid(lies) == Some(SOURCE));
    !another && registry.fits_fluid(there, source)
}

/// Moves of fluid made per tick, those that find nothing to move included.
pub const DEFAULT_FLUID_MOVES_PER_TICK: usize = 256;
pub const MAX_FLUID_MOVES_PER_TICK: usize = 4_096;

/// What the blocks that keep a fluid may do in a tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReservoirLimits {
    /// Moves tried, and as many blocks looked at for the level they show (`fluid_moves_per_tick`).
    pub moves: usize,
    /// Ticks before a level that could not be shown is tried again (`revert_retry_ticks`).
    pub retry_ticks: u32,
}

impl Default for ReservoirLimits {
    fn default() -> Self {
        Self {
            moves: DEFAULT_FLUID_MOVES_PER_TICK,
            retry_ticks: super::DEFAULT_REVERT_RETRY_TICKS,
        }
    }
}

impl Bounded for ReservoirLimits {
    fn clamped(self) -> Self {
        Self {
            moves: self.moves.clamp(1, MAX_FLUID_MOVES_PER_TICK),
            retry_ticks: self.retry_ticks.clamp(1, super::MAX_REVERT_RETRY_TICKS),
        }
    }
}

/// One of the two things such a block does by itself.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Way {
    Draws,
    Drains,
}

impl Way {
    pub(crate) const ALL: [Self; 2] = [Self::Draws, Self::Drains];
}

/// What a state of a block does by itself: a `draws` or a `drains`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Pouring {
    /// The sides of the world where the other end is, the first first.
    pub(crate) sides: Vec<Face>,
    /// Whether it takes, or makes, the sources that lie in the world.
    pub(crate) sources: bool,
    /// The most it moves at once from one block to another.
    pub(crate) amount: u32,
    /// Ticks between two moves.
    every: u64,
}

impl Pouring {
    fn new(rule: &PourRule, turn: CellTurn) -> Self {
        Self {
            sides: rule
                .sides
                .iter()
                .map(|side| turn.face(side.face()))
                .collect(),
            sources: rule.sources,
            amount: rule.amount,
            every: ticks(rule.every_ms).into(),
        }
    }
}

/// Some sides of a reservoir, in the world's axes, and what passes by them.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Side {
    faces: Vec<Face>,
    put: bool,
    take: bool,
}

/// What a state of a block keeps, and does of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Reservoir {
    /// The most it holds, in thousandths of a source.
    pub(crate) holds: u32,
    /// The fluids it takes, by name; `None`: any.
    accepts: Option<Arc<BTreeSet<String>>>,
    /// Empty: every side lets both ways.
    sides: Vec<Side>,
    /// The step it shows.
    pub(crate) level: u8,
    /// The state it is when it shows each step, from 0 up; empty when it shows none.
    shows: Vec<BlockId>,
    draws: Option<Pouring>,
    drains: Option<Pouring>,
    /// Whether it empties itself in another of its states, and not in this one.
    stopped: bool,
}

impl Reservoir {
    fn new(
        rule: &ReservoirRule,
        state: usize,
        accepts: Option<&Arc<BTreeSet<String>>>,
        id_of: impl Fn(usize) -> Option<BlockId>,
    ) -> Option<Self> {
        let turn = *rule.turns.get(state)?;
        let sides = rule.sides.iter().map(|side| Side {
            faces: (side.from.iter())
                .map(|from| turn.face(from.face()))
                .collect(),
            put: side.put,
            take: side.take,
        });
        let (level, shows) = match &rule.shown {
            None => (0, Vec::new()),
            Some(steps) => {
                let shows = steps.shows.get(state)?.iter().map(|&at| id_of(at));
                (
                    steps.level.get(state).copied()?,
                    shows.collect::<Option<_>>()?,
                )
            }
        };
        let way = |rules: &[Option<PourRule>]| {
            let rule = rules.get(state)?.as_ref()?;
            Some(Pouring::new(rule, turn))
        };
        let drains = way(&rule.drains);
        Some(Self {
            holds: rule.holds,
            accepts: accepts.map(Arc::clone),
            sides: sides.collect(),
            level,
            shows,
            draws: way(&rule.draws),
            stopped: drains.is_none() && rule.drains.iter().any(Option::is_some),
            drains,
        })
    }

    /// What it does that way.
    pub(crate) fn way(&self, way: Way) -> Option<&Pouring> {
        match way {
            Way::Draws => self.draws.as_ref(),
            Way::Drains => self.drains.as_ref(),
        }
    }

    /// Whether another block may put a fluid in by the side `face`, or else take what it holds there.
    pub(crate) fn lets(&self, face: Face, put: bool) -> bool {
        self.sides.is_empty()
            || self
                .sides
                .iter()
                .any(|side| side.faces.contains(&face) && if put { side.put } else { side.take })
    }

    /// How much more of `fluid` goes in one that holds `held`: a fluid by name, and how much.
    pub(crate) fn room(&self, held: Option<(&str, u32)>, fluid: &str) -> u32 {
        let takes = (self.accepts.as_ref()).is_none_or(|names| names.contains(fluid));
        match held {
            _ if !takes => 0,
            None => self.holds,
            Some((other, _)) if other != fluid => 0,
            Some((_, amount)) => self.holds.saturating_sub(amount),
        }
    }

    /// The step it shows when it holds `amount`, and what it is then: 0 when empty, the last when full, and
    /// between them neither, but where there is no other. `None` for one that shows nothing.
    pub(crate) fn showing(&self, amount: u32) -> Option<(u8, BlockId)> {
        let last = self.shows.len().checked_sub(1)?;
        let step = if amount == 0 {
            0
        } else if amount >= self.holds {
            last
        } else {
            let between = u64::try_from(last.saturating_sub(1)).ok()?;
            let step = u64::from(amount).saturating_mul(between) / u64::from(self.holds.max(1));
            1 + usize::try_from(step).ok()?
        };
        let step = step.min(last);
        Some((u8::try_from(step).ok()?, *self.shows.get(step)?))
    }

    /// Whether it does something by itself: move a fluid, or show what it holds.
    fn is_active(&self) -> bool {
        !self.shows.is_empty() || Way::ALL.into_iter().any(|way| self.way(way).is_some())
    }
}

/// What keeps a fluid in a world, on its ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ReservoirRules {
    /// By block id: its place in `reservoirs`. Empty when no block keeps any.
    of: Vec<Option<u16>>,
    reservoirs: Vec<Reservoir>,
    /// The source of each fluid, by the name of its block.
    sources: BTreeMap<String, BlockId>,
}

impl ReservoirRules {
    /// What the blocks of `content` keep, on `registry`'s ids. A type or a state the registry lacks keeps
    /// nothing.
    #[must_use]
    pub fn new(content: &Reservoirs, registry: &BlockRegistry) -> Self {
        let mut all = Self::default();
        let mut of = vec![None; registry.len()];
        for (name, rule) in content {
            let Some(block) = registry.type_of(name) else {
                continue;
            };
            let own: Vec<BlockId> = registry
                .ids()
                .filter(|&id| registry.block_type(id) == Some(block))
                .collect();
            // By state index: an id of its own for each, in whichever order the world has them.
            let mut states: Vec<Option<BlockId>> = vec![None; own.len()];
            for &id in &own {
                let index = registry.state_index(id).map(usize::from);
                if let Some(slot) = index.and_then(|index| states.get_mut(index)) {
                    slot.get_or_insert(id);
                }
            }
            let accepts = rule.accepts.clone().map(Arc::new);
            for id in own {
                let reservoir = registry.state_index(id).and_then(|state| {
                    let id_of = |state: usize| states.get(state).copied().flatten();
                    Reservoir::new(rule, state.into(), accepts.as_ref(), id_of)
                });
                // As many as blocks at most, which are numbered so.
                if let (Some(reservoir), Ok(at), Some(slot)) = (
                    reservoir,
                    u16::try_from(all.reservoirs.len()),
                    of.get_mut(usize::from(id.0)),
                ) {
                    *slot = Some(at);
                    all.reservoirs.push(reservoir);
                }
            }
        }
        if all.reservoirs.is_empty() {
            return all;
        }
        all.of = of;
        for id in registry.ids() {
            let kind = registry.block_type(id);
            let name = kind.and_then(|kind| registry.type_name(kind));
            if registry.fluid(id) == Some(SOURCE)
                && let Some(name) = name
            {
                all.sources.entry(name.to_owned()).or_insert(id);
            }
        }
        all
    }

    /// Whether no block keeps a fluid.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reservoirs.is_empty()
    }

    /// What `block` keeps, and does of it.
    pub(crate) fn reservoir(&self, block: BlockId) -> Option<&Reservoir> {
        let at = self.of.get(usize::from(block.0)).copied().flatten()?;
        self.reservoirs.get(usize::from(at))
    }

    /// The source of the fluid `name`; `None` for one the content has no more.
    pub(crate) fn source(&self, name: &str) -> Option<BlockId> {
        self.sources.get(name).copied()
    }

    fn active(&self, block: BlockId) -> Option<&Reservoir> {
        self.reservoir(block).filter(|own| own.is_active())
    }

    /// The cells of a chunk that comes whose blocks move a fluid or show what they hold.
    pub(crate) fn scan(&self, blocks: &ChunkStorage) -> Vec<LocalPos> {
        let active = |id: BlockId| self.active(id).is_some();
        if self.is_empty() || !blocks.may_hold(active) {
            return Vec::new();
        }
        LocalPos::all()
            .filter(|&at| active(blocks.get(at)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
