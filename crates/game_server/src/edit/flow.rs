//! How fluids flow (ADR 0047, step W7): the content's `fluid` spread and `floodable` data on the
//! world's ids ([`FlowRules`]), and what one cell of fluid does when its turn comes
//! ([`FlowRules::step`]). Pure: it reads the world and lists writes; the frame applies them
//! ([`frame`]) and [`Schedule`] says when a cell's turn comes.
//!
//! The rules are Minecraft's. A cell first takes the level its neighbours imply: under the same
//! fluid it falls, beside it it is `drop_off` levels thinner than its fullest neighbour, between
//! enough sources it may become one, and fed by nothing it goes. A cell that is as implied then
//! spreads: down if it can, else sideways, towards the nearest way down within `slope_search`
//! cells, or everywhere when there is none. A reaction with another fluid or a
//! block acts before anything else, once the contact has lasted its delay; until then the fluid
//! flows on.
//!
//! A cell in an unloaded chunk is unknown: nothing flows into it, and nothing thins because of
//! it. The scan of a border when its other side loads ([`FlowRules::border`]) wakes the cells
//! that waited.

use std::collections::{BTreeMap, VecDeque};

use game_content::{
    Flooding, FluidReaction, FluidRenewal, FluidRule, FluidSide, FluidSourceState, FluidTurns,
};
use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, BlockType, CHUNK_SIZE, Cell, ChunkPos, ChunkStorage, Face,
    FaceSupport, FluidState, LocalPos, MAX_FLUID_LEVEL,
};

/// The four sides a fluid spreads to.
pub(super) const SIDES: [Face; 4] = [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ];

mod frame;
mod schedule;

pub(crate) use frame::FlowContext;
pub use frame::{
    DEFAULT_FLUID_BORDERS_PER_TICK, DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
    DEFAULT_FLUID_UPDATES_PER_TICK, FlowBudget, FlowUpdates, MAX_FLUID_BORDERS_PER_TICK,
    MAX_FLUID_UPDATES_PER_TICK,
};
pub use schedule::Schedule;

/// The content's fluids on the world's ids.
#[derive(Debug, Default, Clone)]
pub struct FlowRules {
    /// Each id's fluid, by index into `fluids`; `None` for a block.
    of: Vec<Option<u16>>,
    fluids: Vec<Fluid>,
    /// Which fluids wash each id away.
    floods: Vec<Floods>,
}

/// Which fluids wash a block away.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Floods {
    None,
    Every,
    /// These, by index.
    These(Vec<u16>),
}

#[derive(Debug, Clone)]
struct Fluid {
    delay: u32,
    drain_delay: u32,
    drop_off: u8,
    slope_search: u8,
    renewable: Option<FluidRenewal>,
    /// The state of each level, then the falling one.
    levels: [BlockId; 8],
    falling: BlockId,
    reactions: Vec<Reaction>,
}

#[derive(Debug, Clone)]
struct Reaction {
    with: Other,
    side: FluidSide,
    state: FluidSourceState,
    turns: FluidTurns,
    /// Each with its weight; never empty.
    gives: Vec<(Given, u32)>,
    /// Ticks the contact lasts first; 0: none.
    delay: u32,
}

/// What a reaction needs beside the fluid.
#[derive(Debug, Clone, Copy)]
enum Other {
    Fluid(u16, FluidSourceState),
    Block(BlockType),
}

#[derive(Debug, Clone, Copy)]
enum Given {
    Block(BlockId),
    /// A source.
    Fluid(BlockId),
}

/// A reaction a fluid's cell owes: which of its fluid's, and the ticks the contact is to last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Contact {
    pub reaction: u16,
    pub delay: u32,
}

/// When a fluid's cell has its turn, in ticks from now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wake {
    pub turn: u32,
    /// The reaction it owes meanwhile.
    pub contact: Option<Contact>,
}

/// A reaction that applies, and the cell it turns.
struct Due<'a> {
    index: u16,
    reaction: &'a Reaction,
    target: BlockPos,
}

impl Due<'_> {
    fn contact(&self) -> Contact {
        Contact {
            reaction: self.index,
            delay: self.reaction.delay,
        }
    }

    /// What it writes, drawn by `roll`.
    fn write(&self, roll: u64) -> Option<Write> {
        let gives = &self.reaction.gives;
        let total: u64 = gives.iter().map(|&(_, weight)| u64::from(weight)).sum();
        let mut left = roll.checked_rem(total)?;
        let given = gives.iter().find_map(|&(given, weight)| {
            let weight = u64::from(weight);
            if left < weight {
                return Some(given);
            }
            left -= weight;
            None
        })?;
        let in_a_block = self.reaction.turns == FluidTurns::Other
            && matches!(self.reaction.with, Other::Block(_));
        Some(match given {
            Given::Block(block) => Write::Block(self.target, block),
            Given::Fluid(fluid) if in_a_block => Write::Turn(self.target, fluid),
            Given::Fluid(fluid) => Write::Fluid(self.target, fluid),
        })
    }
}

/// One change a step makes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Write {
    /// The cell holds this fluid (air: none), its block as it was.
    Fluid(BlockPos, BlockId),
    /// Its block is washed away, and it holds this fluid unless what the block leaves in its place
    /// (ADR 0033, amendment of 2026-12-23) keeps it out.
    Wash(BlockPos, BlockId),
    /// Its block turns into this fluid, leaving nothing.
    Turn(BlockPos, BlockId),
    /// This block takes the cell, and its fluid goes.
    Block(BlockPos, BlockId),
}

impl Write {
    #[must_use]
    pub fn pos(self) -> BlockPos {
        let (Self::Fluid(pos, _) | Self::Wash(pos, _) | Self::Turn(pos, _) | Self::Block(pos, _)) =
            self;
        pos
    }
}

fn ticks(ms: u32) -> u32 {
    (ms.saturating_mul(TICK_HZ) / 1000).max(1)
}

/// `reaction` on `registry`'s ids; `None` when it lacks the other or all it gives.
fn resolve(
    reaction: &FluidReaction,
    registry: &BlockRegistry,
    fluid: impl Fn(&String) -> Option<u16>,
) -> Option<Reaction> {
    let with = match fluid(&reaction.with) {
        Some(index) => Other::Fluid(index, reaction.with_state),
        None => Other::Block(registry.type_of(&reaction.with)?),
    };
    let gives: Vec<(Given, u32)> = reaction
        .gives
        .0
        .iter()
        .filter_map(|outcome| {
            let block = registry.default_state(registry.type_of(&outcome.name)?)?;
            // A fluid's default state is its source.
            let given = match fluid(&outcome.name) {
                Some(_) => Given::Fluid(block),
                None => Given::Block(block),
            };
            Some((given, outcome.weight))
        })
        .collect();
    (!gives.is_empty()).then(|| Reaction {
        with,
        side: reaction.side,
        state: reaction.state,
        turns: reaction.turns,
        gives,
        delay: match reaction.delay_ms {
            0 => 0,
            ms => ticks(ms),
        },
    })
}

/// What a cell's neighbours say it holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Implied {
    fluid: BlockId,
    /// A neighbour that could feed it is not loaded.
    unsure: bool,
}

impl FlowRules {
    /// The fluids and floodable blocks of `content` on `registry`'s ids. A name the registry
    /// lacks does nothing (the content's loader checked them).
    #[must_use]
    pub fn new(
        fluids: &BTreeMap<String, FluidRule>,
        floodable: &BTreeMap<String, Flooding>,
        registry: &BlockRegistry,
    ) -> Self {
        let index: BTreeMap<BlockType, u16> = fluids
            .keys()
            .filter_map(|name| registry.type_of(name))
            .zip(0..)
            .collect();
        let of: Vec<Option<u16>> = registry
            .ids()
            .map(|id| {
                registry.fluid(id)?;
                index.get(&registry.block_type(id)?).copied()
            })
            .collect();
        let named = |name: &String| index.get(&registry.type_of(name)?).copied();
        let rules = fluids
            .iter()
            .filter_map(|(name, rule)| Some((registry.type_of(name)?, rule)))
            .map(|(block, rule)| {
                let mut levels = [BlockId::AIR; 8];
                let mut falling = BlockId::AIR;
                for id in registry.ids() {
                    if registry.block_type(id) != Some(block) {
                        continue;
                    }
                    match registry.fluid(id) {
                        Some(FluidState {
                            level,
                            falling: false,
                        }) => {
                            if let Some(slot) = levels.get_mut(usize::from(level)) {
                                *slot = registry.canonical(id);
                            }
                        }
                        // Never level 0, a source's.
                        Some(FluidState { level: 1, .. }) => falling = registry.canonical(id),
                        _ => {}
                    }
                }
                Fluid {
                    delay: ticks(rule.spread.delay_ms),
                    drain_delay: ticks(rule.spread.drain_delay_ms),
                    drop_off: rule.spread.drop_off,
                    slope_search: rule.spread.slope_search,
                    renewable: rule.spread.renewable,
                    levels,
                    falling,
                    reactions: rule
                        .reactions
                        .iter()
                        .filter_map(|reaction| resolve(reaction, registry, named))
                        .collect(),
                }
            })
            .collect();
        let floods = registry
            .ids()
            .map(|id| {
                let flooding = registry
                    .block_type(id)
                    .and_then(|block| registry.type_name(block))
                    .and_then(|name| floodable.get(name));
                match flooding {
                    None => Floods::None,
                    Some(Flooding { by: None }) => Floods::Every,
                    Some(Flooding { by: Some(by) }) => {
                        Floods::These(by.iter().filter_map(named).collect())
                    }
                }
            })
            .collect();
        Self {
            of,
            fluids: rules,
            floods,
        }
    }

    /// Whether the content has no fluid: nothing ever flows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fluids.is_empty()
    }

    /// How far from a cell the fluid may be whose way down goes through it.
    fn reach(&self) -> i32 {
        let reach = self.fluids.iter().map(|fluid| fluid.slope_search).max();
        reach.unwrap_or(0).into()
    }

    fn index(&self, fluid: BlockId) -> Option<u16> {
        self.of.get(usize::from(fluid.0)).copied().flatten()
    }

    fn rule(&self, fluid: BlockId) -> Option<(u16, &Fluid)> {
        let index = self.index(fluid)?;
        Some((index, self.fluids.get(usize::from(index))?))
    }

    /// When the fluid at `pos` has its turn, after a change there or beside it. `None` when the
    /// cell holds no fluid.
    #[must_use]
    pub fn wake(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        pos: BlockPos,
    ) -> Option<Wake> {
        let view = View {
            world,
            registry,
            rules: self,
        };
        let fluid = view.fluid(pos)?;
        let (index, rule) = self.rule(fluid)?;
        let contact = view.reaction(pos, fluid, rule).map(|due| due.contact());
        if contact.is_some_and(|contact| contact.delay == 0) {
            return Some(Wake { turn: 1, contact });
        }
        let implied = view.implied(pos, index, rule, fluid).fluid;
        let thins = view.depth(implied) < view.depth(fluid);
        let turn = if thins { rule.drain_delay } else { rule.delay };
        Some(Wake { turn, contact })
    }

    /// What the fluid at `pos` does in its turn; nothing when it is settled, or there is none.
    /// At most five writes; it reads at most the cells its slope search reaches.
    ///
    /// `ripe` is told the reaction the cell owes, if any, and answers a number to draw what it
    /// gives when it is to act now; else the fluid flows on.
    #[must_use]
    pub fn step(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        pos: BlockPos,
        ripe: impl FnOnce(Option<Contact>) -> Option<u64>,
    ) -> Vec<Write> {
        let view = View {
            world,
            registry,
            rules: self,
        };
        let Some((fluid, (index, rule))) = view
            .fluid(pos)
            .and_then(|fluid| Some((fluid, self.rule(fluid)?)))
        else {
            ripe(None);
            return Vec::new();
        };
        let due = view.reaction(pos, fluid, rule);
        let roll = ripe(due.as_ref().map(Due::contact));
        if let Some(write) = due.zip(roll).and_then(|(due, roll)| due.write(roll)) {
            return vec![write];
        }
        let implied = view.implied(pos, index, rule, fluid);
        if implied.fluid != registry.canonical(fluid) {
            // A chunk not loaded may be feeding it: it waits rather than thins.
            let waits = implied.unsure && view.depth(implied.fluid) < view.depth(fluid);
            // Changed, it has a new turn before it spreads.
            return if waits {
                Vec::new()
            } else {
                vec![Write::Fluid(pos, implied.fluid)]
            };
        }
        view.spread(pos, fluid, index, rule)
    }

    /// Whether the fluid at `pos` has anything to do, now or once a contact has lasted.
    fn owes(&self, world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> bool {
        !self
            .step(world, registry, pos, |contact| contact.map(|_| 0))
            .is_empty()
    }

    /// The fluid cells of `chunk` that would do something with what the chunk itself holds (the
    /// flow a stop or an unload interrupted); a cell whose answer hangs on another
    /// chunk is left to [`Self::meeting`]. Off the tick.
    #[must_use]
    pub fn scan(
        &self,
        registry: &BlockRegistry,
        chunk: ChunkPos,
        layers: Layers<'_>,
    ) -> Vec<LocalPos> {
        let Some(fluids) = layers.fluids.filter(|_| !self.is_empty()) else {
            return Vec::new();
        };
        let mut world = VoxelWorld::default();
        match layers.parts {
            Some(parts) => {
                world.insert_chunk_with_parts(chunk, layers.blocks.clone(), parts.clone())
            }
            None => world.insert_chunk(chunk, layers.blocks.clone()),
        };
        world.insert_fluid_layer(chunk, fluids.clone());
        let view = View {
            world: &world,
            registry,
            rules: self,
        };
        LocalPos::all()
            .filter(|&at| {
                let fluid = fluids.get(at);
                self.index(fluid).is_some()
                    && !view.lies_still(chunk.block(at), fluid)
                    && self.owes(&world, registry, chunk.block(at))
            })
            .collect()
    }

    /// The fluid cells along the border of two loaded chunks that would do something and whose
    /// answer may hang on the chunk across it (`offset`: the second's, one of the 26 around the
    /// first): asked when the second of them loads, since each waited for the other. In each
    /// chunk, at most a layer as thick as the farthest slope search.
    ///
    /// It goes on from the `from`-th cell of the two layers (0: the start) while `left` lasts: a
    /// cell read takes one from it, and `JUDGED` more when it is not plainly still.
    #[must_use]
    pub fn meeting(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        [chunk, other]: [ChunkPos; 2],
        offset: [i32; 3],
        from: usize,
        left: &mut usize,
    ) -> Meeting {
        let mut met = Meeting::default();
        let view = View {
            world,
            registry,
            rules: self,
        };
        if self.is_empty() || view.same_depths(chunk, other) {
            return met;
        }
        let layer = |side: i32, thick: i32| match side {
            0 => 0..CHUNK_SIZE,
            1.. => CHUNK_SIZE - thick..CHUNK_SIZE,
            _ => 0..thick,
        };
        let reach = self.reach().max(1);
        // Cells of the layers up to the one looked at, itself included.
        let mut up_to = 0;
        for (side, [dx, dy, dz]) in [(chunk, offset), (other, offset.map(|along| -along))] {
            let (xs, ys, zs) = (layer(dx, reach), layer(dy, 1), layer(dz, reach));
            let start = up_to;
            up_to += xs.len() * ys.len() * zs.len();
            // A cell looks around it and under those, and above itself only.
            let looks_there = dy <= 0 || (dx, dz) == (0, 0);
            if from >= up_to || !looks_there || world.fluid_layer(side).is_none() {
                continue;
            }
            let origin = side.block(LocalPos::default());
            let cells = ys
                .flat_map(|y| zs.clone().map(move |z| (y, z)))
                .flat_map(|(y, z)| xs.clone().map(move |x| (x, y, z)))
                .map(|(x, y, z)| BlockPos::new(origin.x + x, origin.y + y, origin.z + z));
            for (index, pos) in (start..).zip(cells).skip(from.saturating_sub(start)) {
                if *left == 0 {
                    met.stopped_at = Some(index);
                    return met;
                }
                *left -= 1;
                let still = view
                    .fluid(pos)
                    .is_none_or(|fluid| view.lies_still(pos, fluid));
                if still {
                    continue;
                }
                *left = left.saturating_sub(JUDGED);
                if self.owes(world, registry, pos) {
                    met.owing.push(pos);
                }
            }
        }
        met
    }
}

/// What judging a border's cell takes from the tick's budget, beside reading it: about the
/// cells a turn reads around it to know where the fluid goes.
const JUDGED: usize = 32;

/// What reading a border found ([`FlowRules::meeting`]).
#[derive(Debug, Default)]
pub struct Meeting {
    /// The cells that have something to do.
    pub owing: Vec<BlockPos>,
    /// The cell to go on from when the budget ended first; `None`: read to its end.
    pub stopped_at: Option<usize>,
}

/// A chunk's layers, for [`FlowRules::scan`].
#[derive(Clone, Copy, Debug)]
pub struct Layers<'a> {
    pub blocks: &'a ChunkStorage,
    pub parts: Option<&'a ChunkStorage>,
    pub fluids: Option<&'a ChunkStorage>,
}

/// The world as a step reads it. Outside it everything is closed.
struct View<'a> {
    world: &'a VoxelWorld,
    registry: &'a BlockRegistry,
    rules: &'a FlowRules,
}

impl View<'_> {
    /// The fluid at `pos`; `None` for none, outside the world and in an unloaded chunk.
    fn fluid(&self, pos: BlockPos) -> Option<BlockId> {
        let fluid = pos.is_in_world().then(|| self.world.fluid(pos)).flatten()?;
        (fluid != BlockId::AIR).then_some(fluid)
    }

    fn cell(&self, pos: BlockPos) -> Option<Cell> {
        pos.is_in_world().then(|| self.world.cell(pos)).flatten()
    }

    /// Whether `fluid` at `pos` plainly has nothing to do, as most of a sea: a source among its
    /// like, with at most air above; no block among them when it reacts with some.
    fn lies_still(&self, pos: BlockPos, fluid: BlockId) -> bool {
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
    fn same_depths(&self, chunk: ChunkPos, other: ChunkPos) -> bool {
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
    fn depth(&self, fluid: BlockId) -> u8 {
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
    fn reaction<'r>(&self, pos: BlockPos, fluid: BlockId, rule: &'r Fluid) -> Option<Due<'r>> {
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
    fn implied(&self, pos: BlockPos, index: u16, rule: &Fluid, held: BlockId) -> Implied {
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
    fn spread(&self, pos: BlockPos, fluid: BlockId, index: u16, rule: &Fluid) -> Vec<Write> {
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

#[cfg(test)]
mod tests;
