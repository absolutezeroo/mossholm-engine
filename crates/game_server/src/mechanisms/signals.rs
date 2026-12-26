//! A signal between blocks (ADR 0075): the content's `signal` components on the world's ids
//! ([`SignalRules`]), what a carrier should show ([`SignalRules::agrees`]), how strong it is all along
//! a network ([`network`]) and what a block that reads one becomes ([`SignalRules::judge`]).
//!
//! A carrier shows the strongest of what the blocks beside it give and of what the carriers it meets
//! show, less what coming to it takes. That takes something at each step, so a carrier that shows more
//! than nothing always leads, through ever stronger ones, to a block that gives: no ring of them feeds
//! itself, and carriers that all agree with what is around them are all right. So a carrier is looked
//! at when something beside it changes, for the price of its neighbours, and only one that disagrees
//! has its network worked out, from the blocks that give and never from what was shown. The order in
//! which that is done changes nothing of the result.
//!
//! Nothing of a signal is stored but the states of its blocks: a chunk that comes has those of its
//! carriers and readers that may be wrong looked at ([`SignalRules::scan`]). A network that reaches a
//! chunk not loaded waits for it. Blocks at rest cost nothing (INV-30).

use super::{Bounded, MAX_REVERT_RETRY_TICKS};
use game_content::blocks::{LocalFace, SignalRule, Signals};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, Face, LocalPos, shape::CellTurn,
};

pub(crate) mod network;
pub(crate) mod updates;

pub use updates::SignalUpdates;

use super::around::{Around, Sides, Standing, across, standing};
use super::responses::{Judged, Run};
use super::scheduled::ticks;

/// Default of `signal_cells_per_tick`.
pub const DEFAULT_SIGNAL_CELLS_PER_TICK: usize = 8192;
/// Code ceiling of `signal_cells_per_tick`.
pub const MAX_SIGNAL_CELLS_PER_TICK: usize = 65_536;
/// Default of `signal_network_max_cells`.
pub const DEFAULT_SIGNAL_NETWORK_MAX_CELLS: usize = 4096;
/// Code ceiling of `signal_network_max_cells`.
pub const MAX_SIGNAL_NETWORK_MAX_CELLS: usize = 16_384;

/// The strengths a signal has, none included.
const STRENGTHS: usize = game_content::blocks::MAX_SIGNAL as usize + 1;

/// What signals may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SignalLimits {
    /// Carriers looked at per tick, each one written counting for several.
    pub per_tick: usize,
    /// The most carriers one change may have looked at together: past it nothing of it is done.
    pub network: usize,
    /// Ticks before a change that could not be made is tried again.
    pub retry_ticks: u32,
}

impl Default for SignalLimits {
    fn default() -> Self {
        Self {
            per_tick: DEFAULT_SIGNAL_CELLS_PER_TICK,
            network: DEFAULT_SIGNAL_NETWORK_MAX_CELLS,
            retry_ticks: super::DEFAULT_REVERT_RETRY_TICKS,
        }
    }
}

impl Bounded for SignalLimits {
    fn clamped(self) -> Self {
        Self {
            per_tick: self.per_tick.clamp(1, MAX_SIGNAL_CELLS_PER_TICK),
            network: self.network.clamp(1, MAX_SIGNAL_NETWORK_MAX_CELLS),
            retry_ticks: self.retry_ticks.clamp(1, MAX_REVERT_RETRY_TICKS),
        }
    }
}

/// What the blocks of a world do of a signal, on its ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SignalRules {
    /// By block id: its part, by index into `parts`. Empty when no block has one.
    of: Vec<Option<u16>>,
    parts: Vec<Part>,
    /// By block id: whether it fills its cell, so that nothing climbs through it.
    fills: Vec<bool>,
    /// Whether some carrier climbs.
    pub(crate) climbs: bool,
    /// How many steps the strongest signal goes at most.
    reach: usize,
}

/// What a state does of a signal. Sides are the world's, by bit ([`Face`]'s order).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Part {
    /// How strong it gives one across each side; 0: it does not.
    gives: [u8; 6],
    pub(crate) carries: Option<Carrier>,
    pub(crate) reads: Option<Reader>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Carrier {
    sides: u8,
    loss: u8,
    pub(crate) climbs: bool,
    /// How strong it shows it.
    level: u8,
    /// What it is when it shows each strength.
    shows: [BlockId; STRENGTHS],
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Reader {
    /// The block's own sides, and how it is turned.
    own: Sides,
    turn: CellTurn,
    pub(crate) sides: u8,
    at_least: u8,
    /// Ticks before it answers; 0: it does at the next.
    pub(crate) after: u32,
    /// Whether it is the first part of its block, or all of it.
    first: bool,
    /// Whether it remembers a signal, and what it becomes when that is no longer so.
    pub(crate) remembers: bool,
    turns_to: BlockId,
}

/// What is around a cell: none past the edge of the world, `Err` for a chunk not loaded.
type Read = Result<Option<Cell>, ChunkPos>;

/// What `world` holds at `at`.
pub(crate) fn cell_in(world: &VoxelWorld, at: BlockPos) -> Read {
    match world.cell(at) {
        None if at.is_in_world() => Err(at.chunk()),
        cell => Ok(cell),
    }
}

/// The carriers one meets, each with its cell: six across its faces, and eight over the edges.
#[derive(Default, Debug)]
pub(crate) struct Met(Vec<(BlockPos, BlockId)>);

pub(crate) const fn bit(side: Face) -> u8 {
    1 << side as u8
}

fn bits(sides: &[LocalFace], turn: CellTurn) -> u8 {
    Sides::of(sides)
        .turned(turn)
        .fold(0, |bits, side| bits | bit(side))
}

impl SignalRules {
    /// What the blocks of `content` do on `registry`'s ids. A type or a state the registry lacks does
    /// nothing of a signal.
    #[must_use]
    pub fn new(content: &Signals, registry: &BlockRegistry) -> Self {
        let mut all = Self::default();
        let mut least = game_content::blocks::MAX_SIGNAL;
        let mut of = vec![None; registry.len()];
        for (name, rule) in &content.types {
            let Some(block) = registry.type_of(name) else {
                continue;
            };
            let own: Vec<BlockId> = registry
                .ids()
                .filter(|&id| registry.block_type(id) == Some(block))
                .collect();
            // By state index: an id of its own for each, in whichever order the world has them.
            let mut states = vec![None; own.len()];
            for &id in &own {
                let index = registry.state_index(id).map(usize::from);
                if let Some(slot) = index.and_then(|index| states.get_mut(index)) {
                    // The first is the one written: another is what a world has of an older content.
                    slot.get_or_insert(id);
                }
            }
            for id in own {
                let Some(state) = registry.state_index(id).map(usize::from) else {
                    continue;
                };
                let Some(part) = Part::new(rule, state, &states, registry, id) else {
                    continue;
                };
                if let Some(carrier) = &part.carries {
                    least = least.min(carrier.loss.max(1));
                    all.climbs |= carrier.climbs;
                }
                // As many as blocks at most, which are numbered so.
                if let (Ok(at), Some(slot)) = (
                    u16::try_from(all.parts.len()),
                    of.get_mut(usize::from(id.0)),
                ) {
                    *slot = Some(at);
                    all.parts.push(part);
                }
            }
        }
        if all.parts.is_empty() {
            return Self::default();
        }
        all.of = of;
        // The last step that leaves something of the strongest signal there may be.
        all.reach = usize::from((game_content::blocks::MAX_SIGNAL - 1) / least);
        let fills = registry.ids().map(|id| registry.collision(id).is_full());
        all.fills = if all.climbs {
            fills.collect()
        } else {
            Vec::new()
        };
        all
    }

    /// Whether no block does anything of a signal.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub(crate) fn part(&self, block: BlockId) -> Option<&Part> {
        let at = self.of.get(usize::from(block.0)).copied().flatten()?;
        self.parts.get(usize::from(at))
    }

    /// Whether `block` carries a signal or reads one.
    pub(crate) fn takes(&self, block: BlockId) -> bool {
        let part = self.part(block);
        part.is_some_and(|part| part.carries.is_some() || part.reads.is_some())
    }

    /// The carrier `cell` holds. Two blocks in one cell carry nothing.
    pub(crate) fn carrier(&self, cell: Cell) -> Option<&Carrier> {
        let cell = Some(cell).filter(|cell| !cell.is_mixed())?;
        self.part(cell.first)?.carries.as_ref()
    }

    /// How strong a signal `cell` gives across `side`, one of its own.
    fn given(&self, cell: Cell, side: Face) -> u8 {
        let part = Some(cell).filter(|cell| !cell.is_mixed());
        let part = part.and_then(|cell| self.part(cell.first));
        part.and_then(|part| part.gives.get(side as usize).copied())
            .unwrap_or(0)
    }

    /// Whether nothing climbs through what `cell` holds.
    fn blocks_climb(&self, cell: Option<Cell>) -> bool {
        // Two halves fill the cell they share.
        cell.is_some_and(|cell| {
            let fills = self.fills.get(usize::from(cell.first.0));
            cell.is_mixed() || fills.copied().unwrap_or(false)
        })
    }

    /// The strongest signal the blocks beside `carrier`, at `at`, give it; the carriers it meets go to
    /// `met`. `Err`: this chunk, not loaded, would tell.
    fn look(
        &self,
        carrier: &Carrier,
        at: BlockPos,
        met: &mut Met,
        read: impl Fn(BlockPos) -> Read,
    ) -> Result<u8, ChunkPos> {
        met.0.clear();
        let mut fed = 0;
        let mut meets = |to: BlockPos, cell: Option<Cell>, side: Face, climbs: bool| {
            if let Some(cell) = cell
                && let Some(other) = self.carrier(cell)
                && other.sides & bit(side.opposite()) != 0
                && (other.climbs || !climbs)
            {
                met.0.push((to, cell.first));
            }
        };
        let over = Face::PosY.neighbor(at);
        let under = Face::NegY.neighbor(at);
        let climbs_up = carrier.climbs && !self.blocks_climb(read(over)?);
        for side in Face::ALL {
            if carrier.sides & bit(side) == 0 {
                continue;
            }
            let beside = side.neighbor(at);
            let cell = read(beside)?;
            if let Some(cell) = cell {
                fed = fed.max(self.given(cell, side.opposite()));
            }
            meets(beside, cell, side, false);
            if !carrier.climbs || matches!(side, Face::PosY | Face::NegY) {
                continue;
            }
            if climbs_up {
                let up = side.neighbor(over);
                meets(up, read(up)?, side, true);
            }
            if !self.blocks_climb(cell) {
                let down = side.neighbor(under);
                meets(down, read(down)?, side, true);
            }
        }
        Ok(fed)
    }

    /// Whether the carrier `here`, at `at`, shows what is around it; `None`: no carrier. `Err`: this
    /// chunk, not loaded, would tell.
    pub(crate) fn agrees(
        &self,
        here: Cell,
        at: BlockPos,
        met: &mut Met,
        read: impl Fn(BlockPos) -> Read,
    ) -> Result<Option<bool>, ChunkPos> {
        let Some(carrier) = self.carrier(here) else {
            return Ok(None);
        };
        let fed = self.look(carrier, at, met, read)?;
        let shown = met.0.iter().filter_map(|&(_, id)| {
            let other = self.part(id)?.carries.as_ref()?;
            Some(other.level.saturating_sub(carrier.loss))
        });
        Ok(Some(shown.fold(fed, u8::max) == carrier.level))
    }

    /// The cells of the chunk `chunk` that may be wrong as it comes: its carriers that disagree with
    /// what is around them or need another chunk to tell, and its readers, a block of several cells by
    /// its first. Off the tick; a chunk whose palette holds none costs no cell read.
    #[must_use]
    pub fn scan(
        &self,
        chunk: ChunkPos,
        blocks: &ChunkStorage,
        parts: Option<&ChunkStorage>,
    ) -> Vec<LocalPos> {
        if self.is_empty() || !blocks.may_hold(|id| self.takes(id)) {
            return Vec::new();
        }
        let cell = |at: LocalPos| Cell {
            first: blocks.get(at),
            second: parts.map_or(BlockId::AIR, |parts| parts.get(at)),
        };
        let read = |at: BlockPos| {
            let (its, local) = at.split();
            if its == chunk {
                Ok(Some(cell(local)))
            } else if at.is_in_world() {
                Err(its)
            } else {
                Ok(None)
            }
        };
        let mut met = Met::default();
        LocalPos::all()
            .filter(|&at| {
                let here = cell(at);
                if here.is_mixed() {
                    return false;
                }
                let Some(part) = self.part(here.first) else {
                    return false;
                };
                if part.reads.as_ref().is_some_and(|reader| reader.first) {
                    return true;
                }
                part.carries.is_some()
                    && self.agrees(here, chunk.block(at), &mut met, read) != Ok(Some(true))
            })
            .collect()
    }

    /// What comes to the block that reads a signal at `pos`; `None`: none does there. `Err`: this chunk,
    /// not loaded, would tell.
    pub(crate) fn coming(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        pos: BlockPos,
    ) -> Result<Option<Coming<'_>>, ChunkPos> {
        let here = world.cell(pos).filter(|cell| !cell.is_mixed());
        let Some(here) = here else {
            return Ok(None);
        };
        let Some(block) = standing(world, registry, here.first, pos)? else {
            return Ok(None);
        };
        let Standing { at, state, cells } = block;
        let reader = self.part(state).and_then(|part| part.reads.as_ref());
        let Some(reader) = reader else {
            return Ok(None);
        };
        let mut unknown = None;
        let mut comes = false;
        for (beside, side) in across(&cells, reader.own, reader.turn) {
            let cell = match cell_in(world, beside) {
                Ok(Some(cell)) => cell,
                Ok(None) => continue,
                Err(chunk) => {
                    unknown = unknown.or(Some(chunk));
                    continue;
                }
            };
            let to = side.opposite();
            let carried = self.carrier(cell).filter(|one| one.sides & bit(to) != 0);
            let carried = carried.map_or(0, |one| one.level);
            comes |= self.given(cell, to).max(carried) >= reader.at_least;
        }
        match unknown {
            Some(chunk) if !comes => Err(chunk),
            _ => Ok(Some(Coming {
                at,
                state,
                reader,
                comes,
            })),
        }
    }

    /// What the block that reads a signal at `pos` makes of what comes to it now.
    pub(crate) fn judge(&self, around: Around<'_>, pos: BlockPos) -> Judged {
        match self.coming(around.world, around.registry, pos) {
            Err(chunk) => Judged::Waits(chunk),
            Ok(Some(coming)) if coming.comes != coming.reader.remembers => Judged::Runs(Run {
                at: coming.at,
                from: coming.state,
                to: Some(coming.reader.turns_to),
                tells: Vec::new(),
            }),
            Ok(_) => Judged::Nothing,
        }
    }
}

/// What comes to a block that reads a signal.
pub(crate) struct Coming<'a> {
    /// Its first cell, and its state.
    at: BlockPos,
    state: BlockId,
    pub(crate) reader: &'a Reader,
    /// Whether a signal strong enough does.
    pub(crate) comes: bool,
}

impl Part {
    /// What the state `state` of `rule`'s type does, `id` on the world, whose states are `states`.
    fn new(
        rule: &SignalRule,
        state: usize,
        states: &[Option<BlockId>],
        registry: &BlockRegistry,
        id: BlockId,
    ) -> Option<Self> {
        let turn = rule.turns.get(state).copied()?;
        let id_of = |state: usize| states.get(state).copied().flatten();
        let mut gives = [0; 6];
        for given in &rule.gives {
            if !given.states.get(state).copied().unwrap_or(false) {
                continue;
            }
            for side in Sides::of(&given.sides).turned(turn) {
                if let Some(slot) = gives.get_mut(side as usize) {
                    *slot = given.level.max(*slot);
                }
            }
        }
        let carries = rule.carries.as_ref().and_then(|carries| {
            let mut shows = [id; STRENGTHS];
            for (slot, &state) in shows.iter_mut().zip(carries.shows.get(state)?) {
                *slot = id_of(state)?;
            }
            Some(Carrier {
                sides: bits(&carries.sides, turn),
                loss: carries.loss,
                climbs: carries.climbs,
                level: carries.level.get(state).copied()?,
                shows,
            })
        });
        let reads = rule.reads.as_ref().and_then(|reads| {
            let first = registry.as_part(id, 0);
            Some(Reader {
                own: Sides::of(&reads.sides),
                turn,
                sides: bits(&reads.sides, turn),
                at_least: reads.at_least,
                after: match reads.after_ms {
                    0 => 0,
                    after_ms => ticks(after_ms),
                },
                first: first.is_none_or(|first| first == registry.canonical(id)),
                remembers: reads.remembers.get(state).copied()?,
                turns_to: id_of(reads.turns_to.get(state).copied()?)?,
            })
        });
        Some(Self {
            gives,
            carries,
            reads,
        })
    }
}

#[cfg(test)]
mod tests;
