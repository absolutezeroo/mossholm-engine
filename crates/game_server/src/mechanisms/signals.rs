//! A signal between blocks (ADR 0075): the content's `signal` components on the world's ids
//! ([`SignalRules`]), what a carrier should show ([`SignalRules::agrees`]), how strong it is all along
//! a network ([`network`]) and what a block that reads one, or compares two, becomes
//! ([`SignalRules::judge`]).
//!
//! A carrier shows the strongest of what the blocks beside it give and of what the carriers it meets
//! show, less what coming to it takes. That takes something at each step, so a carrier that shows more
//! than nothing always leads, through ever stronger ones, to a block that gives: no ring of them feeds
//! itself, and carriers that all agree with what is around them are all right. So a carrier is looked
//! at when something beside it changes, for the price of its neighbours, and only one that disagrees
//! has its network worked out, from the blocks that give and never from what was shown. The order in
//! which that is done changes nothing of the result.
//!
//! A block that conducts lets through what is given into it by a `through` side, to all that is around
//! it, and once: nothing goes from one such block into the next. A carrier hears there what gives, never
//! another carrier, or a network would go through walls. What a carrier that `points` gives follows how
//! it is drawn, and which carriers meet over an edge ([`SignalTable`]).
//!
//! Nothing of a signal is stored but the states of its blocks: a chunk that comes has those of its
//! carriers and readers that may be wrong looked at ([`SignalRules::scan`]). A network that reaches a
//! chunk not loaded waits for it. Blocks at rest cost nothing (INV-30).

use std::collections::BTreeSet;
use std::ops::Range;

use super::{Bounded, MAX_REVERT_RETRY_TICKS};
use game_content::blocks::{Hears, LocalFace, MAX_SIGNAL, Shown, SignalRule, Signals};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, Face, LocalPos,
    registry::{BlockType, SignalTable},
    shape::CellTurn,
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
const STRENGTHS: usize = MAX_SIGNAL as usize + 1;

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
    /// Which blocks join, and which conduct. Empty when no block has a part.
    table: SignalTable,
    /// Whether some carrier climbs.
    pub(crate) climbs: bool,
    /// Whether some carrier that climbs lies on something else than the ground.
    pub(crate) leans: bool,
    /// Whether some carrier points.
    pub(crate) points: bool,
    /// Whether something gives through a block.
    through: bool,
    /// How many steps the strongest signal goes at most.
    reach: usize,
}

/// What a state does of a signal. Sides are the world's, by bit ([`Face`]'s order).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Part {
    /// How many cells its block has.
    cells: usize,
    /// How strong it gives one across each side; 0: it does not.
    gives: [u8; 6],
    /// How strong it gives one through the block across each side.
    through: [u8; 6],
    pub(crate) carries: Option<Carrier>,
    /// What it reads, each to be judged on its own: its [`Way`] is its place here.
    pub(crate) reads: Vec<Reader>,
    pub(crate) compares: Option<Comparer>,
    /// Whether what a signal makes of it is told outside of the world ([`SignalRules::telling`]).
    tells: bool,
}

/// Which of its answers a block has to judge: a place in [`Part::reads`], or [`COMPARES`].
pub(crate) type Way = u8;
/// The one of a block that compares.
pub(crate) const COMPARES: Way = Way::MAX;
/// Those of a block that reads.
pub(crate) const WAYS: Range<Way> = 0..game_content::blocks::MAX_SIGNAL_READS as Way;
const _: () = assert!(game_content::blocks::MAX_SIGNAL_READS < COMPARES as usize);

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Carrier {
    sides: u8,
    loss: u8,
    pub(crate) climbs: bool,
    pub(crate) points: bool,
    /// The side it lies on.
    pub(crate) lies: Face,
    /// How strong it shows it.
    level: u8,
    /// What it is when it shows each strength.
    shows: [BlockId; STRENGTHS],
}

impl Carrier {
    pub(crate) fn has_signal(&self) -> bool {
        self.level > 0
    }
}

/// Some sides of a block that hears signals.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Ears {
    /// The block's own sides, and how it is turned.
    own: Sides,
    turn: CellTurn,
    /// The world's.
    sides: u8,
    hears: Heard,
}

/// What comes to a side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Heard {
    /// What gives, what carries, and what comes through a block that conducts.
    Any,
    /// What gives through.
    Through,
    /// That and what carries.
    Beside,
}

impl Ears {
    fn new(sides: &[LocalFace], turn: CellTurn, hears: Heard) -> Self {
        Self {
            own: Sides::of(sides),
            turn,
            sides: bits(sides, turn),
            hears,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Reader {
    ears: Ears,
    /// Whether it answers in this state.
    answers: bool,
    at_least: u8,
    /// Ticks before it answers; 0: it does at the next.
    pub(crate) after: u32,
    /// Whether it answers one that did not last as long.
    pub(crate) stretches: bool,
    /// Whether it is the first part of its block, or all of it.
    first: bool,
    /// Whether it remembers a signal, and what it becomes when that is no longer so.
    pub(crate) remembers: bool,
    turns_to: BlockId,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Comparer {
    ears: Ears,
    against: Ears,
    /// Whether it does in this state.
    subtracts: bool,
    pub(crate) after: u32,
    /// What it shows, and what it is when it shows each strength.
    level: u8,
    shows: [BlockId; STRENGTHS],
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
        let mut least = MAX_SIGNAL;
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
                    all.points |= carrier.points;
                    all.leans |= carrier.climbs && carrier.lies != Face::NegY;
                }
                all.through |= part.through.iter().any(|&level| level > 0);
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
        all.reach = usize::from((MAX_SIGNAL - 1) / least);
        all.table = registry.signal_table().clone();
        all
    }

    /// The same, where what a signal makes of the blocks of these types is told ([`Self::heard`]).
    #[must_use]
    pub fn telling<'a>(
        mut self,
        types: impl IntoIterator<Item = &'a String>,
        registry: &BlockRegistry,
    ) -> Self {
        let types: BTreeSet<BlockType> = (types.into_iter())
            .filter_map(|name| registry.type_of(name))
            .collect();
        for (id, at) in registry.ids().zip(&self.of) {
            let tells = (registry.block_type(id)).is_some_and(|block| types.contains(&block));
            if let Some(part) = at.and_then(|at| self.parts.get_mut(usize::from(at))) {
                part.tells = tells;
            }
        }
        self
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

    /// Whether `block` carries a signal, reads one or compares two.
    pub(crate) fn takes(&self, block: BlockId) -> bool {
        let part = self.part(block);
        part.is_some_and(|part| part.carries.is_some() || part.answers())
    }

    /// Whether something reaches past the blocks beside what gives it.
    pub(crate) fn goes_through(&self) -> bool {
        self.through || self.points
    }

    /// The carrier `cell` holds. Two blocks in one cell carry nothing.
    pub(crate) fn carrier(&self, cell: Cell) -> Option<&Carrier> {
        let cell = Some(cell).filter(|cell| !cell.is_mixed())?;
        self.part(cell.first)?.carries.as_ref()
    }

    fn part_of(&self, cell: Cell) -> Option<&Part> {
        self.part(Some(cell).filter(|cell| !cell.is_mixed())?.first)
    }

    /// How strong a signal `cell` gives across `side`, one of its own.
    fn given(&self, cell: Cell, side: Face) -> u8 {
        let part = self.part_of(cell);
        part.and_then(|part| part.gives.get(side as usize).copied())
            .unwrap_or(0)
    }

    /// How strong a signal `cell` gives through the block across `side`, one of its own.
    fn given_through(&self, cell: Cell, side: Face) -> u8 {
        let part = self.part_of(cell);
        part.and_then(|part| part.through.get(side as usize).copied())
            .unwrap_or(0)
    }

    /// Whether what `cell` holds conducts: a signal goes through it, and nothing climbs through it.
    pub(crate) fn conducts(&self, cell: Option<Cell>) -> bool {
        self.table.conducts(cell)
    }

    /// The strongest signal given through the block at `at`, by those around it.
    fn led_into(&self, at: BlockPos, read: impl Fn(BlockPos) -> Read) -> Result<u8, ChunkPos> {
        let mut strongest = 0;
        if self.through {
            for side in Face::ALL {
                if let Some(cell) = read(side.neighbor(at))? {
                    strongest = strongest.max(self.given_through(cell, side.opposite()));
                }
            }
        }
        Ok(strongest)
    }

    /// How strong a signal the carrier `cell` holds, at `at`, gives across `to`, one of its own sides;
    /// 0 for no carrier. `into`: through the block there, which only one that points does.
    fn carried(
        &self,
        (cell, at): (Cell, BlockPos),
        to: Face,
        into: bool,
        read: impl Fn(BlockPos) -> Read,
    ) -> Result<u8, ChunkPos> {
        let carrier = self.carrier(cell);
        let carrier = carrier.filter(|one| one.level > 0 && one.sides & bit(to) != 0);
        let Some(carrier) = carrier else {
            return Ok(0);
        };
        let goes = match to {
            _ if !carrier.points => !into,
            _ if to == carrier.lies => true,
            _ if to == carrier.lies.opposite() => false,
            _ => {
                let links = self.table.links(cell.first, around(at, &read))?;
                links.goes(carrier.lies, to)
            }
        };
        Ok(if goes { carrier.level } else { 0 })
    }

    /// The strongest signal the blocks beside `block`, which is the carrier `carrier`, at `at`, give it;
    /// the carriers it meets go to `met`. `Err`: this chunk, not loaded, would tell.
    fn look(
        &self,
        (block, carrier): (BlockId, &Carrier),
        at: BlockPos,
        met: &mut Met,
        read: impl Fn(BlockPos) -> Read,
    ) -> Result<u8, ChunkPos> {
        met.0.clear();
        let mut fed = 0;
        let above = read(carrier.lies.opposite().neighbor(at))?;
        for side in Face::ALL {
            if carrier.sides & bit(side) == 0 {
                continue;
            }
            let to = side.neighbor(at);
            let beside = read(to)?;
            if let Some(cell) = beside {
                fed = fed.max(self.given(cell, side.opposite()));
            }
            if self.conducts(beside) {
                fed = fed.max(self.led_into(to, &read)?);
            }
            let cells = [above, beside];
            self.table
                .joined(block, side, cells, around(at, &read), |one| {
                    let carries = self
                        .part(one.block)
                        .is_some_and(|part| part.carries.is_some());
                    // Read there: within the range of a position.
                    if carries && let Some(to) = offset(at, one.at) {
                        met.0.push((to, one.block));
                    }
                })?;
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
        let fed = self.look((here.first, carrier), at, met, read)?;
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
                if part.compares.is_some() || part.reads.iter().any(|reader| reader.first) {
                    return true;
                }
                part.carries.is_some()
                    && self.agrees(here, chunk.block(at), &mut met, read) != Ok(Some(true))
            })
            .collect()
    }

    /// The strongest signal that comes to a block, which has `cells`, by what `ears` hears. `Err`: this
    /// chunk, not loaded, may bring a stronger one than `enough`, which is enough to tell.
    fn coming(
        &self,
        world: &VoxelWorld,
        cells: &[BlockPos],
        ears: Ears,
        enough: u8,
    ) -> Result<u8, ChunkPos> {
        let read = |at| cell_in(world, at);
        let mut unknown = None;
        let mut strongest = 0;
        for (beside, side) in across(cells, ears.own, ears.turn) {
            let from = (beside, side.opposite());
            match self.comes_from(from, ears.hears, enough, read) {
                Ok(level) => strongest = level.max(strongest),
                Err(chunk) => unknown = unknown.or(Some(chunk)),
            }
            if strongest >= enough {
                return Ok(strongest);
            }
        }
        unknown.map_or(Ok(strongest), Err)
    }

    /// The strongest signal that comes from the block at `at` across `to`, one of its own sides, or
    /// through it: `enough` or more needs no other.
    fn comes_from(
        &self,
        (at, to): (BlockPos, Face),
        hears: Heard,
        enough: u8,
        read: impl Fn(BlockPos) -> Read,
    ) -> Result<u8, ChunkPos> {
        let Some(cell) = read(at)? else {
            return Ok(0);
        };
        if hears == Heard::Through {
            return Ok(self.given_through(cell, to));
        }
        let carried = self.carried((cell, at), to, false, &read)?;
        if hears == Heard::Beside {
            return Ok(carried.max(self.given_through(cell, to)));
        }
        let mut strongest = carried.max(self.given(cell, to));
        if strongest < enough && self.goes_through() && self.conducts(Some(cell)) {
            strongest = strongest.max(self.led_into(at, &read)?);
            for side in Face::ALL {
                if !self.points || strongest >= enough {
                    break;
                }
                let from = side.neighbor(at);
                if let Some(cell) = read(from)? {
                    let into = side.opposite();
                    let carried = self.carried((cell, from), into, true, &read)?;
                    strongest = strongest.max(carried);
                }
            }
        }
        Ok(strongest)
    }

    /// What the block at `pos` makes, by `way`, of what comes to it now; `None`: it answers nothing
    /// that way. `Err`: this chunk, not loaded, would tell.
    pub(crate) fn answer(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        pos: BlockPos,
        way: Way,
    ) -> Result<Option<Answer>, ChunkPos> {
        let here = world.cell(pos).filter(|cell| !cell.is_mixed());
        let Some(here) = here else {
            return Ok(None);
        };
        let Some(block) = standing(world, registry, here.first, pos)? else {
            return Ok(None);
        };
        let Standing { at, state, cells } = block;
        let Some(part) = self.part(state) else {
            return Ok(None);
        };
        let answer = |to: BlockId, right: bool| Answer {
            at,
            state,
            to: (!right).then_some(to),
        };
        if way == COMPARES {
            let Some(comparer) = &part.compares else {
                return Ok(None);
            };
            let (_, level) = self.compared(world, &cells, comparer)?;
            let to = comparer.shows.get(usize::from(level)).copied();
            return Ok(to.map(|to| answer(to, level == comparer.level)));
        }
        let reader = part.reads.get(usize::from(way));
        let Some(reader) = reader.filter(|reader| reader.answers) else {
            return Ok(None);
        };
        let comes = self.coming(world, &cells, reader.ears, reader.at_least)?;
        let right = (comes >= reader.at_least) == reader.remembers;
        Ok(Some(answer(reader.turns_to, right)))
    }

    /// What comes to a block that compares, which has `cells`, and how strong what it shows of it is.
    fn compared(
        &self,
        world: &VoxelWorld,
        cells: &[BlockPos],
        comparer: &Comparer,
    ) -> Result<(u8, u8), ChunkPos> {
        let heard = |ears| self.coming(world, cells, ears, MAX_SIGNAL);
        let (comes, against) = (heard(comparer.ears)?, heard(comparer.against)?);
        let level = match comes.checked_sub(against) {
            None => 0,
            Some(left) if comparer.subtracts => left,
            Some(_) => comes,
        };
        Ok((comes, level))
    }

    /// The signal that the block at `pos`, about to change, answers by `way`; `lasted` when it was judged
    /// on what comes to it now, and not on a signal that may be gone. `None` for a block nothing is told
    /// of. A side whose chunk is not loaded may bring a stronger one than it says.
    pub(crate) fn heard(
        &self,
        around: Around<'_>,
        pos: BlockPos,
        (way, lasted): (Way, bool),
    ) -> Option<HeardSignal> {
        let Around {
            world, registry, ..
        } = around;
        let here = world.cell(pos).filter(|cell| !cell.is_mixed())?;
        let Standing { state, cells, .. } = standing(world, registry, here.first, pos).ok()??;
        let part = self.part(state).filter(|part| part.tells)?;
        if way == COMPARES {
            let comparer = part.compares.as_ref()?;
            let (strength, level) = self.compared(world, &cells, comparer).ok()?;
            let came = level > 0;
            return Some(HeardSignal { strength, came });
        }
        let reader = part.reads.get(usize::from(way))?;
        let strongest = |enough| self.coming(world, &cells, reader.ears, enough);
        let strength = strongest(MAX_SIGNAL).or_else(|_| strongest(reader.at_least));
        let strength = strength.unwrap_or(0);
        Some(HeardSignal {
            strength,
            came: !lasted || strength >= reader.at_least,
        })
    }

    /// What comes to the block at `pos` by `way`, for whoever asks why it answers or does not; `None`:
    /// it hears nothing that way, or a chunk not loaded would tell. As dear as judging it, and its
    /// carriers followed one by one: only for a block somebody watches.
    pub(crate) fn comes(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        pos: BlockPos,
        way: Way,
    ) -> Option<Comes> {
        let here = world.cell(pos).filter(|cell| !cell.is_mixed())?;
        let Standing { state, cells, .. } = standing(world, registry, here.first, pos).ok()??;
        let part = self.part(state)?;
        let heard = |ears: Ears| {
            let level = self.coming(world, &cells, ears, MAX_SIGNAL).ok()?;
            let mut sides = across(&cells, ears.own, ears.turn);
            let from = match level {
                0 => None,
                _ => sides.find_map(|(at, side)| {
                    self.giver(world, (at, side.opposite()), ears.hears, level)
                }),
            };
            Some((level, from))
        };
        if way == COMPARES {
            let comparer = part.compares.as_ref()?;
            let (level, from) = heard(comparer.ears)?;
            let (against, _) = heard(comparer.against)?;
            return Some(Comes {
                level,
                from,
                asks: Asks::MoreThan(against),
            });
        }
        let reader = part.reads.get(usize::from(way))?;
        let (level, from) = heard(reader.ears)?;
        Some(Comes {
            level,
            from,
            asks: Asks::AtLeast(reader.at_least),
        })
    }

    /// The block that gives the signal, as strong as `level`, which comes from the one at `at` across
    /// `to`, one of its own sides, or through it ([`Self::comes_from`]).
    fn giver(
        &self,
        world: &VoxelWorld,
        (at, to): (BlockPos, Face),
        hears: Heard,
        level: u8,
    ) -> Option<BlockPos> {
        let read = |at| cell_in(world, at);
        let cell = world.cell(at)?;
        let own = match hears {
            Heard::Any => self.given(cell, to),
            Heard::Through | Heard::Beside => self.given_through(cell, to),
        };
        if own == level {
            return Some(at);
        }
        if hears == Heard::Through {
            return None;
        }
        if self.carried((cell, at), to, false, read) == Ok(level) {
            return self.fed_by(world, at);
        }
        if hears == Heard::Beside || !self.conducts(Some(cell)) {
            return None;
        }
        self.gives_into(world, at, level).or_else(|| {
            Face::ALL.into_iter().find_map(|side| {
                let from = side.neighbor(at);
                let carrier = (world.cell(from)?, from);
                let comes = self.carried(carrier, side.opposite(), true, read);
                (comes == Ok(level))
                    .then(|| self.fed_by(world, from))
                    .flatten()
            })
        })
    }

    /// The block that gives a signal as strong as `level` through the one at `at`.
    fn gives_into(&self, world: &VoxelWorld, at: BlockPos, level: u8) -> Option<BlockPos> {
        Face::ALL.into_iter().find_map(|side| {
            let from = side.neighbor(at);
            let given = self.given_through(world.cell(from)?, side.opposite());
            (given == level).then_some(from)
        })
    }

    /// The block that gives its signal to the carrier at `at`, through the ever stronger ones that lead
    /// there. `None`: no carrier, one without a signal, or one that does not show what is around it yet.
    pub(crate) fn fed_by(&self, world: &VoxelWorld, at: BlockPos) -> Option<BlockPos> {
        let read = |at| cell_in(world, at);
        let mut met = Met::default();
        let mut at = at;
        // Each is stronger than the one before, or the content would have a signal go for ever.
        for _ in 0..STRENGTHS {
            let cell = world.cell(at)?;
            let carrier = self.carrier(cell).filter(|one| one.has_signal())?;
            let level = carrier.level;
            let fed = self.look((cell.first, carrier), at, &mut met, read);
            if fed.ok()? == level {
                let mut sides = Face::ALL.into_iter();
                return sides.find_map(|side| {
                    if carrier.sides & bit(side) == 0 {
                        return None;
                    }
                    let beside = side.neighbor(at);
                    let cell = world.cell(beside)?;
                    if self.given(cell, side.opposite()) == level {
                        return Some(beside);
                    }
                    self.conducts(Some(cell))
                        .then(|| self.gives_into(world, beside, level))
                        .flatten()
                });
            }
            at = met.0.iter().find_map(|&(to, id)| {
                let other = self.part(id)?.carries.as_ref()?;
                (other.level.saturating_sub(carrier.loss) == level).then_some(to)
            })?;
        }
        None
    }

    /// What it costs of the tick's budget to judge what comes to `block` by `way`: one a side,
    /// where a block that conducts has it read some sixty cells (what is around it, and where the wires
    /// among those go).
    pub(crate) fn cost(&self, block: BlockId, way: Way) -> usize {
        let sides = |ears: Ears| ears.sides.count_ones() as usize;
        let part = self.part(block);
        let sides = part.map_or(0, |part| match &part.compares {
            Some(comparer) if way == COMPARES => sides(comparer.ears) + sides(comparer.against),
            _ => (part.reads.get(usize::from(way))).map_or(0, |reader| sides(reader.ears)),
        });
        (sides * part.map_or(1, |part| part.cells)).max(1)
    }

    /// What the block at `pos` does, by `way`, of what comes to it now.
    pub(crate) fn judge(&self, around: Around<'_>, pos: BlockPos, way: Way) -> Judged {
        match self.answer(around.world, around.registry, pos, way) {
            Err(chunk) => Judged::Waits(chunk),
            Ok(Some(answer)) if answer.to.is_some() => answer.run(),
            Ok(_) => Judged::Nothing,
        }
    }

    /// What the block at `pos` does of a signal that came to it by `way`, whether it is still there: it
    /// has it for as long as one that lasted.
    pub(crate) fn judge_pulse(&self, around: Around<'_>, pos: BlockPos, way: Way) -> Judged {
        let here = around.world.cell(pos).filter(|cell| !cell.is_mixed());
        let block = match here.map(|here| standing(around.world, around.registry, here.first, pos))
        {
            Some(Ok(Some(block))) => block,
            Some(Err(chunk)) => return Judged::Waits(chunk),
            _ => return Judged::Nothing,
        };
        let reader = self.part(block.state);
        let reader = reader.and_then(|part| part.reads.get(usize::from(way)));
        match reader.filter(|reader| reader.answers && !reader.remembers) {
            None => Judged::Nothing,
            Some(reader) => Answer {
                at: block.at,
                state: block.state,
                to: Some(reader.turns_to),
            }
            .run(),
        }
    }
}

/// What `read` tells of the cells so many blocks from `at`: one out of the range of a position is out of
/// the world.
fn around<R: Fn(BlockPos) -> Read>(
    at: BlockPos,
    read: &R,
) -> impl Fn([i32; 3]) -> Read + use<'_, R> {
    move |by| offset(at, by).map_or(Ok(None), read)
}

/// The cell `by` blocks from `at`; `None` past the range of a position.
fn offset(at: BlockPos, [x, y, z]: [i32; 3]) -> Option<BlockPos> {
    Some(BlockPos::new(
        at.x.checked_add(x)?,
        at.y.checked_add(y)?,
        at.z.checked_add(z)?,
    ))
}

/// What comes to a block that hears signals, and from where.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Comes {
    pub level: u8,
    /// The block that gives it, however far; `None`: nothing comes, or it is not known.
    pub from: Option<BlockPos>,
    pub asks: Asks,
}

/// The signal a block answers, as it is told outside of the world.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct HeardSignal {
    /// How strong what comes to the block is as it answers: 0 for one gone since, which it answers all
    /// the same.
    pub strength: u8,
    /// Whether a signal came, for the block, or went.
    pub came: bool,
}

/// What a block asks of the signal that comes to it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Asks {
    AtLeast(u8),
    /// It weighs it against this one.
    MoreThan(u8),
}

/// What a block makes of what comes to it.
pub(crate) struct Answer {
    /// Its first cell, and its state.
    at: BlockPos,
    state: BlockId,
    /// What it becomes; `None`: it is right as it is.
    pub(crate) to: Option<BlockId>,
}

impl Answer {
    fn run(self) -> Judged {
        Judged::Runs(Run {
            at: self.at,
            from: self.state,
            to: self.to,
            tells: Vec::new(),
            particles: Vec::new(),
            sounds: Vec::new(),
            drops: Vec::new(),
            struck: Vec::new(),
        })
    }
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
        let mut through = [0; 6];
        for given in &rule.gives {
            let level = given.level.get(state).copied().unwrap_or(0);
            let give = |to: &mut [u8; 6], sides: Sides| {
                for side in sides.turned(turn) {
                    if let Some(slot) = to.get_mut(side as usize) {
                        *slot = level.max(*slot);
                    }
                }
            };
            give(&mut gives, Sides::of(&given.sides));
            // None named: none.
            if !given.through.is_empty() {
                give(&mut through, Sides::of(&given.through));
            }
        }
        let shown = |shown: &Shown| {
            let mut shows = [id; STRENGTHS];
            for (slot, &state) in shows.iter_mut().zip(shown.shows.get(state)?) {
                *slot = id_of(state)?;
            }
            Some((shown.level.get(state).copied()?, shows))
        };
        let after = |after_ms: u32| match after_ms {
            0 => 0,
            after_ms => ticks(after_ms),
        };
        let carries = rule.carries.as_ref().and_then(|carries| {
            let (level, shows) = shown(&carries.shown)?;
            Some(Carrier {
                sides: bits(&carries.sides, turn),
                loss: carries.loss,
                climbs: carries.climbs,
                points: carries.points,
                lies: turn.face(carries.lies.face()),
                level,
                shows,
            })
        });
        let first = registry.as_part(id, 0);
        let first = first.is_none_or(|first| first == registry.canonical(id));
        let reads = rule.reads.iter().map(|reads| {
            let hears = match reads.hears {
                Hears::Any => Heard::Any,
                Hears::Through => Heard::Through,
            };
            Some(Reader {
                ears: Ears::new(&reads.sides, turn, hears),
                answers: reads.answers.get(state).copied()?,
                at_least: reads.at_least,
                after: after(reads.after_ms.get(state).copied()?),
                stretches: reads.stretches,
                first,
                remembers: reads.remembers.get(state).copied()?,
                turns_to: id_of(reads.turns_to.get(state).copied()?)?,
            })
        });
        // All or none: the place of each says which it is.
        let reads: Option<Vec<Reader>> = reads.collect();
        let compares = rule.compares.as_ref().and_then(|compares| {
            let (level, shows) = shown(&compares.shown)?;
            Some(Comparer {
                ears: Ears::new(&compares.sides, turn, Heard::Any),
                against: Ears::new(&compares.against, turn, Heard::Beside),
                subtracts: compares.subtracts.get(state).copied().unwrap_or(false),
                after: after(compares.after_ms),
                level,
                shows,
            })
        });
        let own = registry.block_type(id);
        let cells = own.and_then(|own| registry.type_multi_cell(own));
        let cells = cells.map_or(1, |own| own.cells.iter().collect::<BTreeSet<_>>().len());
        Some(Self {
            cells,
            gives,
            through,
            carries,
            reads: reads.unwrap_or_default(),
            compares,
            tells: false,
        })
    }

    /// Whether it changes as signals come and go.
    pub(crate) fn answers(&self) -> bool {
        !self.reads.is_empty() || self.compares.is_some()
    }

    /// The ways it has to judge again when something changed across `side`, or itself changed.
    pub(crate) fn ways(&self, side: Option<Face>) -> impl Iterator<Item = Waits> {
        let hears = move |ears: Ears| side.is_none_or(|side| ears.sides & bit(side) != 0);
        let reads = (0..).zip(&self.reads);
        let reads = reads.filter(move |(_, reader)| reader.answers && hears(reader.ears));
        let reads = reads.map(|(way, reader)| Waits {
            way,
            after: reader.after,
            // One it has already is the one that has to go.
            stretches: reader.stretches && !reader.remembers,
        });
        let compares = self.compares.iter();
        let compares = compares.filter(move |one| hears(one.ears) || hears(one.against));
        reads.chain(compares.map(|one| Waits {
            way: COMPARES,
            after: one.after,
            stretches: false,
        }))
    }
}

/// An answer to give, and when.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Waits {
    pub(crate) way: Way,
    /// In so many ticks; 0: at the next.
    pub(crate) after: u32,
    /// Whether a signal that comes is answered, gone since or not.
    pub(crate) stretches: bool,
}

#[cfg(test)]
mod tests;
