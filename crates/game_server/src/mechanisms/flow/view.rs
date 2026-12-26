//! What one cell of fluid sees around it, and what it owes: a reaction, the level its neighbours
//! imply, where it spreads.

use std::collections::VecDeque;

use game_content::blocks::{FluidSide, FluidSourceState, FluidTurns};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, Face,
    fluid::{FluidState, MAX_FLUID_LEVEL},
    shape::FaceSupport,
};

use super::{Due, Floods, FlowRules, Fluid, Other, Reaction, SIDES, Write};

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

/// The world as a step reads it. Outside it everything is closed.
pub(crate) struct View<'a> {
    pub(crate) world: &'a VoxelWorld,
    pub(crate) registry: &'a BlockRegistry,
    pub(crate) rules: &'a FlowRules,
}

impl View<'_> {
    /// The fluid at `pos`; `None` for none, outside the world and in an unloaded chunk.
    pub(crate) fn fluid(&self, pos: BlockPos) -> Option<BlockId> {
        let fluid = pos.is_in_world().then(|| self.world.fluid(pos)).flatten()?;
        (fluid != BlockId::AIR).then_some(fluid)
    }

    fn cell(&self, pos: BlockPos) -> Option<Cell> {
        pos.is_in_world().then(|| self.world.cell(pos)).flatten()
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
                let other = self.world.fluid(beside);
                (other == Some(fluid) || (face == Face::PosY && other == Some(BlockId::AIR)))
                    && (!minds_blocks
                        || self.world.cell(beside) == Some(Cell::single(BlockId::AIR)))
            })
    }

    /// Whether two chunks are the sources of one fluid through and through, without a block, as
    /// the depths of a sea: what one holds never hangs on the other.
    pub(crate) fn same_depths(&self, chunk: ChunkPos, other: ChunkPos) -> bool {
        let filled_with = |chunk| {
            let empty = self.world.second_layer(chunk).is_none()
                && self.world.chunk(chunk) == Some(&ChunkStorage::Uniform(BlockId::AIR));
            match self.world.fluid_layer(chunk).map(std::sync::Arc::as_ref) {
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
        if !beside.is_in_world() || !open(self.cell(pos)?, face) {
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
    pub(crate) fn reaction<'r>(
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
    pub(crate) fn implied(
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
        let known = |pos: BlockPos| !pos.is_in_world() || self.world.chunk(pos.chunk()).is_some();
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
    pub(crate) fn spread(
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
        let level = if state.falling { 0 } else { state.level };
        if level.saturating_add(rule.drop_off) > MAX_FLUID_LEVEL {
            return writes;
        }
        let mut nearest = u8::MAX;
        let mut towards: Vec<(BlockPos, Option<Entry>)> = Vec::new();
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
