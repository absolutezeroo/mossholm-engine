//! Structures built block by block around a core (ADR 0094): the content's `matches` components and its
//! `world/structures/` on the world's ids ([`MatchRules`]), and which cores have to look again ([`updates`]).
//! Making the change is the frame's (`edit::frame`).
//!
//! A core looks as it is placed, as its chunk or one its structure reaches into comes, and as one of the
//! structure's cells changes. For each way the structure may stand it keeps how many of its cells, in
//! their order, are known to be right: a change past the first wrong one is not looked at, one that leaves a
//! cell right costs one test, and the rest is gone through from there. So a structure that stands, or that
//! nobody builds, costs nothing (INV-30).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_content::blocks::Matches;
use game_content::structures::{self, PackStructures, Structure, Wanted};
use game_sim::VoxelWorld;
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkStorage, LocalPos};

use super::Bounded;

pub(crate) mod updates;

pub use updates::MatchUpdates;
pub(crate) use updates::Verdict;

/// Cells of structures looked at per tick.
pub const DEFAULT_STRUCTURE_CELLS_PER_TICK: usize = 4_096;
pub const MAX_STRUCTURE_CELLS_PER_TICK: usize = 65_536;

/// What the cores may do in a tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MatchLimits {
    /// Cells looked at (`structure_cells_per_tick`).
    pub cells: usize,
    /// Ticks before a change that could not be made is tried again (`revert_retry_ticks`).
    pub retry_ticks: u32,
}

impl Default for MatchLimits {
    fn default() -> Self {
        Self {
            cells: DEFAULT_STRUCTURE_CELLS_PER_TICK,
            retry_ticks: super::DEFAULT_REVERT_RETRY_TICKS,
        }
    }
}

impl Bounded for MatchLimits {
    fn clamped(self) -> Self {
        Self {
            cells: self.cells.clamp(1, MAX_STRUCTURE_CELLS_PER_TICK),
            retry_ticks: self.retry_ticks.clamp(1, super::MAX_REVERT_RETRY_TICKS),
        }
    }
}

/// The first and the last cell of a box.
pub(crate) type CellBox = (BlockPos, BlockPos);

/// The cores of a world, on its ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MatchRules {
    /// By block id: its place in `cores`. Empty when no block is a core.
    of: Vec<Option<u16>>,
    cores: Vec<Core>,
}

/// A state of a core.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Core {
    pub(crate) plan: Arc<Plan>,
    /// Whether it says that the structure is there.
    pub(crate) shown: bool,
    /// What it is when it says that it is not, and when it says that it is.
    pub(crate) shows: [BlockId; 2],
}

/// A structure on a world's ids.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Plan {
    /// `pack:name`.
    pub(crate) name: String,
    pub(crate) alone: bool,
    wants: Vec<Want>,
    pub(crate) forms: Vec<Form>,
    /// The first and the last cell of all its forms, from the core.
    cells: [[i16; 3]; 2],
}

/// What some cells of a structure want.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Want {
    pub(crate) letter: char,
    /// As the file names it.
    pub(crate) named: Vec<String>,
    pub(crate) holds: Holds,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Holds {
    Nothing,
    /// One of these blocks, sorted.
    Blocks(Vec<BlockId>),
    /// One of these fluids, sorted; `None`: any.
    Fluid(Option<Vec<BlockId>>),
}

/// One way a structure may stand.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Form {
    pub(crate) quarters: u8,
    pub(crate) mirrored: bool,
    /// Each cell from the core and its place in the plan's wants, in the order they are looked at.
    pub(crate) cells: Vec<([i16; 3], u16)>,
    /// The first and the last of them along each axis.
    bounds: [[i16; 3]; 2],
    /// For each cell of the bounds, its place in `cells`.
    places: Vec<Option<u16>>,
}

/// The first and the last cell along each axis of those that hold `cells`.
fn bounds_of(cells: impl Iterator<Item = [i16; 3]>) -> [[i16; 3]; 2] {
    cells.fold([[0; 3]; 2], |[low, high], cell| {
        let along = |axis: usize, of: [i16; 3]| of.get(axis).copied().unwrap_or(0);
        [
            [0, 1, 2].map(|axis| along(axis, low).min(along(axis, cell))),
            [0, 1, 2].map(|axis| along(axis, high).max(along(axis, cell))),
        ]
    })
}

/// The cell `[x, y, z]` away from `pos`.
pub(crate) fn away(pos: BlockPos, [x, y, z]: [i16; 3]) -> BlockPos {
    BlockPos::new(
        pos.x.saturating_add(x.into()),
        pos.y.saturating_add(y.into()),
        pos.z.saturating_add(z.into()),
    )
}

/// How far `cell` is from the core at `pos`, the other way of [`away`]; `None`: farther than any goes.
pub(crate) fn between(pos: BlockPos, cell: BlockPos) -> Option<[i16; 3]> {
    let along = |cell: i32, core: i32| i16::try_from(cell.saturating_sub(core)).ok();
    Some([
        along(cell.x, pos.x)?,
        along(cell.y, pos.y)?,
        along(cell.z, pos.z)?,
    ])
}

impl Form {
    fn new(form: &structures::Form) -> Self {
        let cells = form.cells.clone();
        let bounds = bounds_of(cells.iter().map(|&(cell, _)| cell));
        let mut one = Self {
            quarters: form.quarters,
            mirrored: form.mirrored,
            cells,
            bounds,
            places: Vec::new(),
        };
        let [low, high] = one.bounds;
        let sides = high.iter().zip(low).map(|(high, low)| high - low + 1);
        let size: usize = sides
            .map(|side| usize::try_from(side).unwrap_or(0))
            .product();
        one.places = vec![None; size];
        // 4,096 cells at most.
        for (place, &(cell, _)) in (0_u16..).zip(&one.cells) {
            let at = Self::slot(one.bounds, cell);
            if let Some(slot) = at.and_then(|at| one.places.get_mut(at)) {
                *slot = Some(place);
            }
        }
        one
    }

    /// Where the cell is in `places`; `None`: out of the bounds.
    fn slot([low, high]: [[i16; 3]; 2], cell: [i16; 3]) -> Option<usize> {
        let mut slot = 0_usize;
        for ((low, high), at) in low.into_iter().zip(high).zip(cell) {
            if !(low..=high).contains(&at) {
                return None;
            }
            let side = usize::try_from(high - low + 1).ok()?;
            slot = slot * side + usize::try_from(at - low).ok()?;
        }
        Some(slot)
    }

    /// The place in its order of the cell so far from the core; `None`: it asks nothing of that one.
    pub(crate) fn place(&self, cell: [i16; 3]) -> Option<u16> {
        self.places
            .get(Self::slot(self.bounds, cell)?)
            .copied()
            .flatten()
    }

    /// Its first and last cell, around a core at `pos`.
    pub(crate) fn cells_at(&self, pos: BlockPos) -> CellBox {
        let [low, high] = self.bounds;
        (away(pos, low), away(pos, high))
    }
}

impl Plan {
    fn new(
        name: &str,
        structure: &Structure,
        registry: &BlockRegistry,
        states: &BTreeMap<BlockType, Vec<BlockId>>,
    ) -> Self {
        let ids = |names: &BTreeSet<String>, is: &dyn Fn(BlockId) -> bool| {
            let types = names.iter().filter_map(|name| registry.type_of(name));
            let mut ids: Vec<BlockId> = types
                .filter_map(|block| states.get(&block))
                .flatten()
                .copied()
                .filter(|&id| is(id))
                .collect();
            ids.sort_unstable();
            ids
        };
        let wants = structure.wants.iter().map(|want| Want {
            letter: want.letter,
            named: want.named.clone(),
            holds: match &want.wanted {
                Wanted::Empty => Holds::Nothing,
                Wanted::Filled(names) if names.is_empty() => Holds::Fluid(None),
                Wanted::Filled(names) => Holds::Fluid(Some(ids(names, &|_| true))),
                Wanted::Block { names, when } => {
                    let is = |id: BlockId| {
                        when.iter().all(|(property, values)| {
                            let value = registry.block_type(id).and_then(|block| {
                                let property = registry.property_id(block, property)?;
                                registry.value_name(id, property)
                            });
                            value.is_some_and(|value| values.contains(value))
                        })
                    };
                    Holds::Blocks(ids(names, &is))
                }
            },
        });
        let forms: Vec<Form> = structure.forms.iter().map(Form::new).collect();
        Self {
            name: name.to_owned(),
            alone: structure.alone,
            wants: wants.collect(),
            cells: bounds_of(forms.iter().flat_map(|form| form.bounds)),
            forms,
        }
    }

    /// The first and the last cell of its forms, around a core at `pos`.
    pub(crate) fn cells_at(&self, pos: BlockPos) -> CellBox {
        let [low, high] = self.cells;
        (away(pos, low), away(pos, high))
    }

    pub(crate) fn want(&self, want: u16) -> Option<&Want> {
        self.wants.get(usize::from(want))
    }

    /// Whether the cell `pos` holds what `want` asks; `None`: its chunk is not loaded.
    pub(crate) fn is_right(&self, world: &VoxelWorld, want: u16, pos: BlockPos) -> Option<bool> {
        if !pos.is_in_world() {
            return Some(false);
        }
        let Some(want) = self.want(want) else {
            return Some(false);
        };
        Some(match &want.holds {
            Holds::Nothing => {
                let cell = world.cell(pos)?;
                let is_empty = cell.parts().all(|part| part == BlockId::AIR);
                is_empty && world.fluid(pos)? == BlockId::AIR
            }
            Holds::Blocks(ids) => {
                let mut parts = world.cell(pos)?.parts();
                parts.any(|part| ids.binary_search(&part).is_ok())
            }
            Holds::Fluid(ids) => {
                let fluid = world.fluid(pos)?;
                fluid != BlockId::AIR
                    && ids
                        .as_ref()
                        .is_none_or(|ids| ids.binary_search(&fluid).is_ok())
            }
        })
    }

    /// Whether `one` of its forms, around a core at `pos`, has a block or a fluid in a cell where
    /// `other`, around a core at `at`, has one too.
    fn shares(
        &self,
        (one, pos): (&Form, BlockPos),
        (other, form, at): (&Self, &Form, BlockPos),
    ) -> bool {
        let is_built = |plan: &Self, want: u16| {
            let want = plan.want(want);
            want.is_some_and(|want| want.holds != Holds::Nothing)
        };
        let mut cells = one.cells.iter().filter(|&&(_, want)| is_built(self, want));
        cells.any(|&(cell, _)| {
            let place = between(at, away(pos, cell)).and_then(|cell| form.place(cell));
            let want = place.and_then(|place| form.cells.get(usize::from(place)));
            want.is_some_and(|&(_, want)| is_built(other, want))
        })
    }
}

impl MatchRules {
    /// The cores of `content` on `registry`'s ids. A type the registry lacks is none, and one whose
    /// structure is not in `structures` neither: the packs were refused before.
    #[must_use]
    pub fn new(content: &Matches, structures: &PackStructures, registry: &BlockRegistry) -> Self {
        let mut all = Self::default();
        if content.is_empty() {
            return all;
        }
        let mut states: BTreeMap<BlockType, Vec<BlockId>> = BTreeMap::new();
        for id in registry.ids() {
            if let Some(block) = registry.block_type(id) {
                states.entry(block).or_default().push(id);
            }
        }
        let mut plans: BTreeMap<&str, Arc<Plan>> = BTreeMap::new();
        let mut of = vec![None; registry.len()];
        for (name, rule) in content {
            let (Some(block), Some(structure)) =
                (registry.type_of(name), structures.get(&rule.structure))
            else {
                continue;
            };
            let Some(property) = registry.property_id(block, &rule.property) else {
                continue;
            };
            let plan = plans.entry(&rule.structure).or_insert_with(|| {
                Arc::new(Plan::new(&rule.structure, structure, registry, &states))
            });
            for &id in states.get(&block).into_iter().flatten() {
                // A `bool`: `false`, then `true`.
                let shows = [0, 1].map(|value| registry.with_property(id, property, value));
                // As many as blocks at most, which are numbered so.
                if let (Some(shown), [Some(not), Some(there)], Ok(at), Some(slot)) = (
                    registry.value(id, property),
                    shows,
                    u16::try_from(all.cores.len()),
                    of.get_mut(usize::from(id.0)),
                ) {
                    *slot = Some(at);
                    all.cores.push(Core {
                        plan: Arc::clone(plan),
                        shown: shown == 1,
                        shows: [not, there],
                    });
                }
            }
        }
        if !all.cores.is_empty() {
            all.of = of;
        }
        all
    }

    /// Whether no block is a core.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cores.is_empty()
    }

    pub(crate) fn core(&self, block: BlockId) -> Option<&Core> {
        let at = self.of.get(usize::from(block.0)).copied().flatten()?;
        self.cores.get(usize::from(at))
    }

    /// The cells of the structure that stands around the core at `pos`, the core first, then from the lowest
    /// layer up: those of `letter` or all, those after `after`, `most` at most. `None`: there is no core, its
    /// block does not say so, or a cell is wrong or not loaded as the world is now.
    pub(crate) fn cells_standing(
        &self,
        world: &VoxelWorld,
        pos: BlockPos,
        (letter, after): (Option<&str>, Option<BlockPos>),
        most: usize,
    ) -> Option<Vec<BlockPos>> {
        if self.is_empty() || !pos.is_in_world() {
            return None;
        }
        let cell = world.cell(pos)?;
        let core = self.core(cell.first).filter(|core| core.shown)?;
        let plan = &core.plan;
        let is_right = |&(cell, want): &([i16; 3], u16)| {
            plan.is_right(world, want, away(pos, cell)) == Some(true)
        };
        let form = plan
            .forms
            .iter()
            .find(|form| form.cells.iter().all(is_right))?;
        // A letter is one character: any other text names none.
        let is_asked = |want: u16| {
            letter.is_none_or(|letter| {
                let own = plan.want(want).map(|want| want.letter);
                own.is_some_and(|own| letter.chars().eq([own]))
            })
        };
        let mut cells = (form.cells.iter())
            .filter(|&&(_, want)| is_asked(want))
            .map(|&(cell, _)| away(pos, cell));
        if let Some(after) = after {
            // Past it; past the end if it is none of them.
            cells.find(|&cell| cell == after);
        }
        Some(cells.take(most).collect())
    }

    /// The cells of a chunk that comes whose blocks are cores.
    pub(crate) fn scan(&self, blocks: &ChunkStorage) -> Vec<LocalPos> {
        let is_core = |id: BlockId| self.core(id).is_some();
        if self.is_empty() || !blocks.may_hold(is_core) {
            return Vec::new();
        }
        LocalPos::all()
            .filter(|&at| is_core(blocks.get(at)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
