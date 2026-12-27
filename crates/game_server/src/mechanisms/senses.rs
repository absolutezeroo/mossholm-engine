//! Blocks that count what is in a box around them: the content's `senses` components on the world's ids
//! ([`SenseRules`]), and which of these blocks have to count again ([`updates`]). Making the change is the
//! frame's (`edit::frame`), as is reading who and what is there: this module names neither the players'
//! entities nor the stacks.
//!
//! A block counts when somebody comes into its box or leaves it, when a stack there comes, goes, moves from
//! a cell to another or is another number of items, when it is written and when its chunk comes. Nothing else
//! has it look, so one around which nothing moves costs nothing (INV-30).

use std::collections::BTreeSet;
use std::sync::Arc;

use game_content::blocks::{Counted, SenseRule, Senses};
use game_voxel::{Aabb, BlockId, BlockPos, BlockRegistry, ChunkStorage, LocalPos};

use super::scheduled::ticks;

pub(crate) mod updates;

pub use updates::SenseUpdates;
pub(crate) use updates::Wait;

/// What the blocks of a world count, on its ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SenseRules {
    /// By block id: its place in `sensors`. Empty when no block counts.
    of: Vec<Option<u16>>,
    sensors: Vec<Sensor>,
}

/// What a state of a block counts, and what it is once it did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Sensor {
    pub(crate) counts: Counted,
    /// The items that count, by name; `None`: all.
    pub(crate) takes: Option<Arc<BTreeSet<String>>>,
    /// The first and the last cell of its box, from its own.
    cells: [[i16; 3]; 2],
    each: u32,
    /// Ticks a lower count has to last before it shows; 0: none.
    pub(crate) keeps: u32,
    /// The step this state shows.
    pub(crate) level: u8,
    /// What it is when it shows each step.
    shows: Vec<BlockId>,
}

impl Sensor {
    /// What the state `state` of `rule`'s type counts, `id_of` saying what each of its states is on the world.
    fn new(
        rule: &SenseRule,
        state: usize,
        takes: Option<&Arc<BTreeSet<String>>>,
        id_of: impl Fn(usize) -> Option<BlockId>,
    ) -> Option<Self> {
        // Turned about the middle of the block's own cell, one unit wide.
        let [low, past] = rule.turns.get(state)?.spread(rule.cells, 1);
        Some(Self {
            counts: rule.counts,
            takes: takes.map(Arc::clone),
            cells: [low, past.map(|past| past - 1)],
            each: u32::from(rule.each).max(1),
            keeps: match rule.keeps_ms {
                0 => 0,
                keeps_ms => ticks(keeps_ms),
            },
            level: rule.level.get(state).copied()?,
            shows: rule
                .shows
                .get(state)?
                .iter()
                .map(|&at| id_of(at))
                .collect::<Option<_>>()?,
        })
    }

    /// The first and the last cell of its box, for one at `pos`.
    pub(crate) fn cells(&self, pos: BlockPos) -> (BlockPos, BlockPos) {
        let [low, high] = self.cells.map(|[x, y, z]| {
            BlockPos::new(
                pos.x.saturating_add(x.into()),
                pos.y.saturating_add(y.into()),
                pos.z.saturating_add(z.into()),
            )
        });
        (low, high)
    }

    /// Whether it counts the same things in the same cells as `other`.
    fn watches_as(&self, other: &Self) -> bool {
        (self.counts, self.cells) == (other.counts, other.cells) && self.takes == other.takes
    }

    /// Whether `body` is in the box of one at `pos`.
    pub(crate) fn holds(&self, pos: BlockPos, body: Aabb) -> bool {
        let (low, high) = self.cells(pos);
        let cells = Aabb {
            min: Aabb::block(low).min,
            max: Aabb::block(high).max,
        };
        cells.overlaps(body)
    }

    /// The step it shows for `count`, and what it is then.
    pub(crate) fn showing(&self, count: u32) -> Option<(u8, BlockId)> {
        let last = self.shows.len().checked_sub(1)?;
        let step = usize::try_from(count / self.each).unwrap_or(last).min(last);
        Some((u8::try_from(step).ok()?, *self.shows.get(step)?))
    }
}

impl SenseRules {
    /// What the blocks of `content` count on `registry`'s ids. A type or a state the registry lacks counts
    /// nothing.
    #[must_use]
    pub fn new(content: &Senses, registry: &BlockRegistry) -> Self {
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
            let takes = rule.takes.clone().map(Arc::new);
            for id in own {
                let sensor = registry.state_index(id).and_then(|state| {
                    let id_of = |state: usize| states.get(state).copied().flatten();
                    Sensor::new(rule, state.into(), takes.as_ref(), id_of)
                });
                // As many as blocks at most, which are numbered so.
                if let (Some(sensor), Ok(at), Some(slot)) = (
                    sensor,
                    u16::try_from(all.sensors.len()),
                    of.get_mut(usize::from(id.0)),
                ) {
                    *slot = Some(at);
                    all.sensors.push(sensor);
                }
            }
        }
        if !all.sensors.is_empty() {
            all.of = of;
        }
        all
    }

    /// Whether no block counts anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sensors.is_empty()
    }

    pub(crate) fn sensor(&self, block: BlockId) -> Option<&Sensor> {
        let at = self.of.get(usize::from(block.0)).copied().flatten()?;
        self.sensors.get(usize::from(at))
    }

    /// The cells of a chunk that comes whose blocks count.
    pub(crate) fn scan(&self, blocks: &ChunkStorage) -> Vec<LocalPos> {
        let counts = |id: BlockId| self.sensor(id).is_some();
        if self.is_empty() || !blocks.may_hold(counts) {
            return Vec::new();
        }
        LocalPos::all()
            .filter(|&at| counts(blocks.get(at)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
