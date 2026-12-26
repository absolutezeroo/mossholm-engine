//! How fluids flow (ADR 0047): the content's `fluid` spread and `floodable` data on the
//! world's ids ([`FlowRules`]), and what one cell of fluid does when its turn comes
//! ([`FlowRules::step`]). Pure: it reads the world and lists writes; the frame applies them
//! (`edit::frame`) and [`Schedule`] says when a cell's turn comes.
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

use std::collections::BTreeMap;

use game_content::blocks::{
    Flooding, FluidContact, FluidReaction, FluidRenewal, FluidRule, FluidSide, FluidSourceState,
    FluidTurns,
};
use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkStorage, Face, LocalPos,
    fluid::FluidState, registry::BlockType,
};

/// The four sides a fluid spreads to.
pub(crate) const SIDES: [Face; 4] = [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ];

pub(crate) mod schedule;
pub(crate) mod updates;
mod view;

pub use schedule::Schedule;
pub use updates::{
    DEFAULT_FLUID_BORDERS_PER_TICK, DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
    DEFAULT_FLUID_UPDATES_PER_TICK, DEFAULT_MAX_WAITING_FLUID_BORDERS, FlowBudget, FlowUpdates,
    MAX_FLUID_BORDERS_PER_TICK, MAX_FLUID_UPDATES_PER_TICK, MAX_WAITING_FLUID_BORDERS,
};

use view::{JUDGED, View};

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
    /// What it does to a body in it.
    contact: FluidContact,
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

impl FlowRules {
    /// What the fluid `id` does to a body in it; nothing for a block.
    #[must_use]
    pub fn contact(&self, id: BlockId) -> Option<&FluidContact> {
        let fluid = (*self.of.get(usize::from(id.0))?)?;
        Some(&self.fluids.get(usize::from(fluid))?.contact)
    }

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
                    contact: rule.contact.clone(),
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
    pub(crate) fn reach(&self) -> i32 {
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

#[cfg(test)]
mod tests;
