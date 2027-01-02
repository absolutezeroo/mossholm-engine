//! What one cell of fluid sees around it, and what it owes: a reaction, the level its neighbours
//! imply, where it spreads.

use std::cell;
use std::collections::VecDeque;
use std::sync::Arc;

use game_content::blocks::{FluidSide, FluidSourceState, FluidTurns};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, Face,
    fluid::{FluidState, MAX_FLUID_LEVEL},
    shape::FaceSupport,
};

use super::{Due, Floods, FlowRules, Fluid, Other, Reaction, SIDES, Wake, Write};

/// What a cell's neighbours say it holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Implied {
    pub(crate) fluid: BlockId,
    /// A neighbour that could feed it is not loaded.
    pub(crate) unsure: bool,
}

/// What judging a border's cell takes from the tick's budget, beside reading it: about the
/// cells a turn reads around it to know where the fluid goes.
pub(crate) const JUDGED: usize = 32;

/// A loaded chunk's layers.
#[derive(Clone, Copy)]
struct Held<'a> {
    blocks: &'a ChunkStorage,
    seconds: Option<&'a ChunkStorage>,
    fluids: Option<&'a ChunkStorage>,
}

/// A chunk looked for, and what the world holds of it: nothing when it is not loaded.
type Looked<'a> = (ChunkPos, Option<Held<'a>>);

/// The world as a step reads it. Outside it everything is closed.
///
/// A search for the way down reads hundreds of cells of a few chunks, and finding a chunk among
/// the thousands of a world takes far longer than reading a cell of it: the chunks found are kept.
pub(crate) struct View<'a> {
    world: &'a VoxelWorld,
    registry: &'a BlockRegistry,
    rules: &'a FlowRules,
    /// The last chunk looked for of each parity, so that none of the eight around a corner puts
    /// another out. In `cell::Cell`s: whoever reads the world through a view shares it.
    kept: [cell::Cell<Option<Looked<'a>>>; 8],
}

impl<'a> View<'a> {
    pub(crate) fn new(
        world: &'a VoxelWorld,
        registry: &'a BlockRegistry,
        rules: &'a FlowRules,
    ) -> Self {
        Self {
            world,
            registry,
            rules,
            kept: Default::default(),
        }
    }

    /// `chunk`'s layers; `None` when it is not loaded.
    fn held(&self, chunk: ChunkPos) -> Option<Held<'a>> {
        let odd = |along: i32| usize::from(along & 1 == 1);
        let parity = odd(chunk.x) + 2 * odd(chunk.y) + 4 * odd(chunk.z);
        let kept = self.kept.get(parity)?;
        if let Some((_, held)) = kept.get().filter(|&(looked, _)| looked == chunk) {
            return held;
        }
        let held = self.world.chunk(chunk).map(|blocks| Held {
            blocks,
            seconds: self.world.second_layer(chunk).map(Arc::as_ref),
            fluids: self.world.fluid_layer(chunk).map(Arc::as_ref),
        });
        kept.set(Some((chunk, held)));
        held
    }

    /// The fluid at `pos`, air for none; `None` outside the world and in an unloaded chunk.
    fn known_fluid(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.is_in_world().then(|| pos.split())?;
        let fluids = self.held(chunk)?.fluids;
        Some(fluids.map_or(BlockId::AIR, |layer| layer.get(local)))
    }

    /// The fluid at `pos`; `None` for none, outside the world and in an unloaded chunk.
    pub(crate) fn fluid(&self, pos: BlockPos) -> Option<BlockId> {
        self.known_fluid(pos).filter(|&fluid| fluid != BlockId::AIR)
    }

    fn cell(&self, pos: BlockPos) -> Option<Cell> {
        let (chunk, local) = pos.is_in_world().then(|| pos.split())?;
        let held = self.held(chunk)?;
        Some(Cell {
            first: held.blocks.get(local),
            second: held.seconds.map_or(BlockId::AIR, |layer| layer.get(local)),
        })
    }

    /// When the fluid at `pos` has its turn, after a change there or beside it; `None` when the
    /// cell holds no fluid, or one that lies as it should with nowhere to go: a turn would do
    /// nothing, and whatever gives it something to do is a change beside it, which asks again.
    pub(crate) fn wake(&self, pos: BlockPos) -> Option<Wake> {
        let fluid = self.fluid(pos)?;
        let (index, rule) = self.rules.rule(fluid)?;
        let contact = self.reaction(pos, fluid, rule).map(|due| due.contact());
        if contact.is_some_and(|contact| contact.delay == 0) {
            return Some(Wake { turn: 1, contact });
        }
        let implied = self.implied(pos, index, rule, fluid).fluid;
        if contact.is_none()
            && implied == self.registry.canonical(fluid)
            && self.has_nowhere_to_go(pos, fluid, index, rule)
        {
            return None;
        }
        let thins = self.depth(implied) < self.depth(fluid);
        let turn = if thins { rule.drain_delay } else { rule.delay };
        Some(Wake { turn, contact })
    }

    /// Whether the settled fluid at `pos` plainly spreads nowhere ([`Self::spread`]), without a
    /// search for the way down: no cell under it nor beside it is one it may enter. `false` where
    /// a cell that counts is not known.
    fn has_nowhere_to_go(&self, pos: BlockPos, fluid: BlockId, index: u16, rule: &Fluid) -> bool {
        let Some(state) = self.registry.fluid(fluid) else {
            return true;
        };
        let below = Face::NegY.neighbor(pos);
        match self.passes(pos, Face::NegY) {
            None => return false,
            Some(true) if self.enters(below, index).is_some() => return false,
            Some(true) if !state.is_source() && self.same(below, index).is_some() => return true,
            Some(_) => {}
        }
        !rule.goes_beside(state)
            || SIDES.iter().all(|&face| match self.passes(pos, face) {
                None => false,
                Some(false) => true,
                Some(true) => self.enters(face.neighbor(pos), index).is_none(),
            })
    }

    /// Whether `fluid` at `pos` plainly has nothing to do, as most of a sea: a source among its
    /// like, with at most air above; no block among them when it reacts with some.
    pub(crate) fn lies_still(&self, pos: BlockPos, fluid: BlockId) -> bool {
        let minds_blocks = self.rules.rule(fluid).is_some_and(|(_, rule)| {
            let with_block = |reaction: &Reaction| matches!(reaction.with, Other::Block(_));
            rule.reactions.iter().any(with_block)
        });
        self.registry
            .fluid(fluid)
            .is_some_and(FluidState::is_source)
            && Face::ALL.into_iter().all(|face| {
                let beside = face.neighbor(pos);
                let other = self.known_fluid(beside);
                (other == Some(fluid) || (face == Face::PosY && other == Some(BlockId::AIR)))
                    && (!minds_blocks || self.cell(beside) == Some(Cell::single(BlockId::AIR)))
            })
    }

    /// Whether two chunks are the sources of one fluid through and through, without a block, as
    /// the depths of a sea: what one holds never hangs on the other.
    pub(crate) fn same_depths(&self, chunk: ChunkPos, other: ChunkPos) -> bool {
        let filled_with = |chunk| {
            let empty = self.world.second_layer(chunk).is_none()
                && self.world.chunk(chunk) == Some(&ChunkStorage::Uniform(BlockId::AIR));
            match self.world.fluid_layer(chunk).map(Arc::as_ref) {
                Some(&ChunkStorage::Uniform(fluid)) if empty => Some(fluid),
                _ => None,
            }
        };
        filled_with(chunk).is_some_and(|fluid| {
            filled_with(other) == Some(fluid)
                && self
                    .registry
                    .fluid(fluid)
                    .is_some_and(FluidState::is_source)
        })
    }

    /// `fluid`'s state as the rules write it.
    pub(crate) fn canonical(&self, fluid: BlockId) -> BlockId {
        self.registry.canonical(fluid)
    }

    /// How full a cell of `fluid` is, 0 (none) to 9 (a source): to compare two states.
    pub(crate) fn depth(&self, fluid: BlockId) -> u8 {
        match self.registry.fluid(fluid) {
            None => 0,
            Some(state) if state.falling => 8,
            Some(FluidState { level: 0, .. }) => 9,
            Some(state) => MAX_FLUID_LEVEL + 1 - state.level.min(MAX_FLUID_LEVEL),
        }
    }

    /// The state of the fluid `index` at `pos`, if it holds it.
    fn same(&self, pos: BlockPos, index: u16) -> Option<FluidState> {
        let fluid = self.fluid(pos)?;
        (self.rules.index(fluid) == Some(index))
            .then(|| self.registry.fluid(fluid))
            .flatten()
    }

    /// Whether a fluid goes from the known cell `pos` across `face`: neither side's face is
    /// whole. `None` when the cell across is in a chunk that is not loaded: nobody knows.
    fn passes(&self, pos: BlockPos, face: Face) -> Option<bool> {
        let open = |cell: Cell, face: Face| {
            self.registry.cell_support_offered(cell, face) != FaceSupport::Full
        };
        let beside = face.neighbor(pos);
        if !self.world.holds(beside) || !open(self.cell(pos)?, face) {
            return Some(false);
        }
        Some(open(self.cell(beside)?, face.opposite()))
    }

    /// Whether the fluid `index` may enter the dry cell at `pos`, washing its block away or not;
    /// a cell holding any fluid is never entered.
    fn enters(&self, pos: BlockPos, index: u16) -> Option<Entry> {
        let cell = self.cell(pos)?;
        if self.fluid(pos).is_some() {
            return None;
        }
        // Any state of the fluid: the pair rule reads its type.
        let fluid = self.rules.fluids.get(usize::from(index))?.falling;
        if self.registry.fits_fluid(cell, fluid) {
            return Some(Entry::Shares);
        }
        cell.parts()
            .all(|part| match self.rules.floods.get(usize::from(part.0)) {
                Some(Floods::Every) => true,
                Some(Floods::These(by)) => by.contains(&index),
                Some(Floods::None) | None => false,
            })
            .then_some(Entry::Washes)
    }

    /// The reaction the fluid at `pos` owes a neighbour, if any: the first of its rows.
    pub(super) fn reaction<'r>(
        &self,
        pos: BlockPos,
        fluid: BlockId,
        rule: &'r Fluid,
    ) -> Option<Due<'r>> {
        if rule.reactions.is_empty() {
            return None;
        }
        let is = |state: FluidState, wanted: FluidSourceState| match wanted {
            FluidSourceState::Any => true,
            FluidSourceState::Source => state.is_source(),
            FluidSourceState::Flowing => !state.is_source(),
        };
        let own = self.registry.fluid(fluid)?;
        let cell = self.cell(pos)?;
        let empty = Cell::single(BlockId::AIR);
        (0..).zip(&rule.reactions).find_map(|(index, reaction)| {
            if !is(own, reaction.state) || (reaction.turns == FluidTurns::Own && cell != empty) {
                return None;
            }
            let faces: &[Face] = match reaction.side {
                FluidSide::Beside => &SIDES,
                FluidSide::Above => &[Face::PosY],
                FluidSide::Below => &[Face::NegY],
                FluidSide::Any => &Face::ALL,
            };
            let touched = faces.iter().find_map(|&face| {
                let beside = face.neighbor(pos);
                let other = self.cell(beside)?;
                let whole = match reaction.with {
                    Other::Fluid(index, state) => {
                        let touches = self.same(beside, index).is_some_and(|held| is(held, state))
                            && self.passes(pos, face) == Some(true);
                        touches.then_some(other == empty)?
                    }
                    // It touches a block through its own cell's open side.
                    Other::Block(block) => {
                        let is_it = |part| self.registry.block_type(part) == Some(block);
                        let open =
                            self.registry.cell_support_offered(cell, face) != FaceSupport::Full;
                        (open && other.parts().any(is_it))
                            .then(|| other == Cell::single(other.first))?
                    }
                };
                (whole || reaction.turns == FluidTurns::Own).then_some(beside)
            })?;
            let target = match reaction.turns {
                FluidTurns::Own => pos,
                FluidTurns::Other => touched,
            };
            Some(Due {
                index,
                reaction,
                target,
            })
        })
    }

    /// What the neighbours of `pos` say it holds of the fluid `index`; `held` is its state now
    /// (air for a cell it is about to enter). A source stays.
    pub(super) fn implied(
        &self,
        pos: BlockPos,
        index: u16,
        rule: &Fluid,
        held: BlockId,
    ) -> Implied {
        if self.registry.fluid(held).is_some_and(FluidState::is_source) {
            return Implied {
                fluid: self.registry.canonical(held),
                unsure: false,
            };
        }
        let known = |pos: BlockPos| !pos.is_in_world() || self.held(pos.chunk()).is_some();
        let mut unsure = false;
        let mut sources = 0;
        // The thinnest a cell can be is `MAX_FLUID_LEVEL`.
        let mut fullest: Option<u8> = None;
        for face in SIDES {
            let beside = face.neighbor(pos);
            unsure |= !known(beside);
            let Some(state) = self
                .same(beside, index)
                .filter(|_| self.passes(pos, face) == Some(true))
            else {
                continue;
            };
            sources += u8::from(state.is_source());
            let level = if state.falling { 0 } else { state.level };
            fullest = Some(fullest.map_or(level, |other| other.min(level)));
        }
        let (above, below) = (Face::PosY.neighbor(pos), Face::NegY.neighbor(pos));
        let renews = rule.renewable.is_some_and(|renewal| {
            sources >= renewal.sources
                && (!renewal.needs_support
                    || self.same(below, index).is_some_and(FluidState::is_source)
                    || self.cell(below).is_some_and(|cell| {
                        self.registry.cell_support_offered(cell, Face::PosY) == FaceSupport::Full
                    }))
        });
        unsure |= !known(above);
        let source = rule.levels.first().copied().unwrap_or(BlockId::AIR);
        let fluid = if renews {
            source
        } else if self.same(above, index).is_some() && self.passes(pos, Face::PosY) == Some(true) {
            rule.falling
        } else {
            fullest
                .and_then(|level| level.checked_add(rule.drop_off))
                .and_then(|level| rule.levels.get(usize::from(level)))
                .copied()
                .unwrap_or(BlockId::AIR)
        };
        Implied { fluid, unsure }
    }

    /// Where the settled fluid at `pos` goes next. Where the answer hangs on a cell of a chunk
    /// that is not loaded it waits: once written, a fluid that is fed stays, so a guess would
    /// be for good.
    pub(super) fn spread(
        &self,
        pos: BlockPos,
        fluid: BlockId,
        index: u16,
        rule: &Fluid,
    ) -> Vec<Write> {
        let Some(state) = self.registry.fluid(fluid) else {
            return Vec::new();
        };
        let mut writes = Vec::new();
        let below = Face::NegY.neighbor(pos);
        let Some(falls) = self.passes(pos, Face::NegY) else {
            return writes;
        };
        if falls && let Some(entry) = self.enters(below, index) {
            writes.push(entry.write(below, rule.falling));
            let sources = SIDES
                .iter()
                .filter(|face| {
                    self.same(face.neighbor(pos), index)
                        .is_some_and(FluidState::is_source)
                })
                .count();
            // In the middle of a body of fluid, it goes sideways too.
            if sources < 3 {
                return writes;
            }
        } else if !state.is_source() && falls && self.same(below, index).is_some() {
            return writes;
        }
        if !rule.goes_beside(state) {
            return writes;
        }
        // The sides it is open to, each with how it would enter it unless it is there already.
        let mut open: Vec<(BlockPos, Option<Entry>)> = Vec::new();
        for face in SIDES {
            let beside = face.neighbor(pos);
            match self.passes(pos, face) {
                Some(true) => {}
                Some(false) => continue,
                None => return writes,
            }
            let entry = match self.same(beside, index) {
                Some(state) if state.is_source() => continue,
                Some(_) => None,
                None => match self.enters(beside, index) {
                    Some(entry) => Some(entry),
                    None => continue,
                },
            };
            open.push((beside, entry));
        }
        // With no cell to enter, whichever way is down changes nothing.
        if open.iter().all(|(_, entry)| entry.is_none()) {
            return writes;
        }
        let mut nearest = u8::MAX;
        let mut towards: Vec<(BlockPos, Option<Entry>)> = Vec::new();
        for (beside, entry) in open {
            let Some(distance) = self.way_down(beside, pos, index, rule.slope_search) else {
                return writes;
            };
            if distance < nearest {
                nearest = distance;
                towards.clear();
            }
            if distance == nearest {
                towards.push((beside, entry));
            }
        }
        for (beside, entry) in towards {
            if let Some(entry) = entry {
                let implied = self.implied(beside, index, rule, BlockId::AIR);
                // `pos` feeds it, so it is never nothing.
                if implied.fluid != BlockId::AIR {
                    writes.push(entry.write(beside, implied.fluid));
                }
            }
        }
        writes
    }

    /// Whether the fluid `index` in `pos` would fall out of it; `None` as [`Self::passes`].
    fn drops_from(&self, pos: BlockPos, index: u16) -> Option<bool> {
        let below = Face::NegY.neighbor(pos);
        Some(
            self.passes(pos, Face::NegY)?
                && (self.same(below, index).is_some() || self.enters(below, index).is_some()),
        )
    }

    /// How many cells from `start` (0: under it) the nearest way down is, going around `from`,
    /// within `search` cells; `u8::MAX` when there is none, `None` when a cell of a chunk that
    /// is not loaded may hold a nearer one.
    fn way_down(&self, start: BlockPos, from: BlockPos, index: u16, search: u8) -> Option<u8> {
        if search == 0 {
            return Some(u8::MAX);
        }
        // A few dozen cells at most: faster read through than hashed or sorted.
        let mut seen = vec![from, start];
        let mut next = VecDeque::from([(start, 0_u8)]);
        while let Some((pos, distance)) = next.pop_front() {
            if self.drops_from(pos, index)? {
                return Some(distance);
            }
            if distance + 1 >= search {
                continue;
            }
            for face in SIDES {
                let beside = face.neighbor(pos);
                if seen.contains(&beside) || !self.passes(pos, face)? {
                    continue;
                }
                let open = match self.same(beside, index) {
                    Some(state) => !state.is_source(),
                    None => self.enters(beside, index).is_some(),
                };
                if open {
                    seen.push(beside);
                    next.push_back((beside, distance + 1));
                }
            }
        }
        Some(u8::MAX)
    }
}

impl Fluid {
    /// Whether a cell in this `state` is full enough to feed one beside it.
    fn goes_beside(&self, state: FluidState) -> bool {
        let level = if state.falling { 0 } else { state.level };
        level.saturating_add(self.drop_off) <= MAX_FLUID_LEVEL
    }
}

/// How a fluid enters a dry cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Entry {
    /// The cell is air, or its block shares it.
    Shares,
    /// Its block goes.
    Washes,
}

impl Entry {
    fn write(self, pos: BlockPos, fluid: BlockId) -> Write {
        match self {
            Self::Shares => Write::Fluid(pos, fluid),
            Self::Washes => Write::Wash(pos, fluid),
        }
    }
}
