//! Blocks that count what is in a box around them: the content's `senses` components on the world's ids
//! ([`SenseRules`]), and which of these blocks have to count again ([`updates`]). Making the change is the
//! frame's (`edit::frame`), as is reading who and what is there: this module names neither the players'
//! entities nor the stacks. What containers hold is counted by who keeps them, and told
//! ([`SenseUpdates::tallied`]).
//!
//! A block counts when somebody comes into its box or leaves it, when a stack there comes, goes, moves from
//! a cell to another or is another number of items, when a container there changes or a fluid does, when it is
//! written and when its chunk comes. Nothing else
//! has it look, so one around which nothing moves costs nothing (INV-30).

use std::collections::BTreeSet;
use std::sync::Arc;

use game_content::blocks::{Counted, SenseRule, Senses};
use game_sim::TICK_HZ;
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, ChunkStorage, Face, LocalPos, SUB_BLOCK_UNITS,
    SubBlockPos,
};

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
    /// The items or the fluids that count, by name; `None`: all.
    pub(crate) takes: Option<Arc<BTreeSet<String>>>,
    /// The first and the last cell of its box, from its own.
    cells: [[i16; 3]; 2],
    each: u32,
    /// Ticks a lower count has to last before it shows; 0: none.
    pub(crate) keeps: u32,
    /// The sides of the world a player has to have come by into the box; empty: any.
    came_by: Vec<Face>,
    /// Thousandths of a block per second a player has to move faster than.
    faster_than: Option<u32>,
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
        let turn = *rule.turns.get(state)?;
        let [low, past] = turn.spread(rule.cells, 1);
        Some(Self {
            counts: rule.counts,
            takes: takes.map(Arc::clone),
            cells: [low, past.map(|past| past - 1)],
            each: u32::from(rule.each).max(1),
            keeps: match rule.keeps_ms {
                0 => 0,
                keeps_ms => ticks(keeps_ms),
            },
            came_by: (rule.came_by.iter())
                .map(|side| turn.face(side.face()))
                .collect(),
            faster_than: rule.faster_than,
            level: rule.steps.level.get(state).copied()?,
            shows: rule
                .steps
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
        (self.counts, self.cells, self.faster_than)
            == (other.counts, other.cells, other.faster_than)
            && self.came_by == other.came_by
            && self.takes == other.takes
    }

    /// Whether one there, as `within` says, is counted.
    fn takes_player(&self, within: Within) -> bool {
        (self.came_by.is_empty() || within.by.is_some_and(|side| self.came_by.contains(&side)))
            && (self.faster_than.is_none() || within.fast)
    }

    /// Whether it counts the fluid or the items of the type `name`.
    pub(crate) fn takes(&self, name: &str) -> bool {
        (self.takes.as_ref()).is_none_or(|names| names.contains(name))
    }

    /// Its box, for one at `pos`.
    fn space(&self, pos: BlockPos) -> Aabb {
        let (low, high) = self.cells(pos);
        Aabb {
            min: Aabb::block(low).min,
            max: Aabb::block(high).max,
        }
    }

    /// Whether `body` is in the box of one at `pos`.
    pub(crate) fn holds(&self, pos: BlockPos, body: Aabb) -> bool {
        self.space(pos).overlaps(body)
    }

    /// The step it shows for `tally`, and what it is then.
    pub(crate) fn showing(&self, tally: Tally) -> Option<(u8, BlockId)> {
        let last = self.shows.len().checked_sub(1)?;
        let step = match tally.whole {
            None => usize::try_from(tally.count / u64::from(self.each)).unwrap_or(last),
            Some(_) if tally.count == 0 => 0,
            Some(whole) if tally.count >= whole => last,
            // Between empty and full, neither of the two steps that say so but where there is no other.
            Some(whole) => {
                let between = u64::try_from(last.saturating_sub(1)).ok()?;
                1 + usize::try_from(tally.count.saturating_mul(between) / whole).ok()?
            }
        };
        let step = step.min(last);
        Some((u8::try_from(step).ok()?, *self.shows.get(step)?))
    }
}

/// What a block counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Tally {
    pub(crate) count: u64,
    /// What `count` is a part of, for one that shows how full something is.
    pub(crate) whole: Option<u64>,
    /// Whether nothing is missing of it: what is in a chunk that is not there, or not read yet.
    pub(crate) known: bool,
}

impl Tally {
    /// So many, all of them known or not.
    pub(crate) fn of(count: impl TryInto<u64>, known: bool) -> Self {
        Self {
            count: count.try_into().unwrap_or(u64::MAX),
            whole: None,
            known,
        }
    }
}

/// How a player is in a box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Within {
    /// The side they came by; `None`: they were there already when the box or they appeared.
    by: Option<Face>,
    /// Whether they move faster than the block asks.
    fast: bool,
}

/// The farthest a body goes in a tick by itself, along an axis: past it, it was taken elsewhere, and came by no
/// side.
const MOST_IN_A_TICK: i64 = 4 * SUB_BLOCK_UNITS as i64;

/// A body, and where it was some ticks before.
#[derive(Clone, Copy, Debug)]
struct Moved {
    from: Aabb,
    to: Aabb,
    ticks: u32,
}

impl Moved {
    /// How far it went along each axis; `None` when it was taken there. By its feet: a body that crouches does
    /// not move.
    fn along(&self) -> Option<[i64; 3]> {
        let feet = |body: Aabb| {
            let SubBlockPos { x, y, z } = body.min;
            [
                i64::from(x) + i64::from(body.max.x),
                2 * i64::from(y),
                i64::from(z) + i64::from(body.max.z),
            ]
        };
        let (from, to) = (feet(self.from), feet(self.to));
        let most = MOST_IN_A_TICK.saturating_mul(self.ticks.max(1).into());
        let mut along = [0; 3];
        for (axis, (to, from)) in along.iter_mut().zip(to.into_iter().zip(from)) {
            *axis = (to - from) / 2;
            if axis.abs() > most {
                return None;
            }
        }
        Some(along)
    }

    /// Whether it went faster than `limit`, in thousandths of a block per second.
    fn faster_than(&self, limit: u32) -> bool {
        let Some(along) = self.along() else {
            return false;
        };
        let squared: i128 = along.iter().map(|&axis| i128::from(axis).pow(2)).sum();
        // Both sides in thousandths of a unit per second, over the ticks it took.
        let went = squared * (1000 * i128::from(TICK_HZ)).pow(2);
        let asked = i128::from(limit) * i128::from(SUB_BLOCK_UNITS) * i128::from(self.ticks.max(1));
        went > asked.pow(2)
    }

    /// The side of `space` it came in by, when it did: of those it was beyond, the last it crossed, which is the
    /// one it is the least past.
    fn came_in_by(&self, space: Aabb) -> Option<Face> {
        self.along()?;
        let Self { from, to, .. } = self;
        [
            (
                from.max.x <= space.min.x,
                to.max.x - space.min.x,
                Face::NegX,
            ),
            (
                from.min.x >= space.max.x,
                space.max.x - to.min.x,
                Face::PosX,
            ),
            (
                from.max.y <= space.min.y,
                to.max.y - space.min.y,
                Face::NegY,
            ),
            (
                from.min.y >= space.max.y,
                space.max.y - to.min.y,
                Face::PosY,
            ),
            (
                from.max.z <= space.min.z,
                to.max.z - space.min.z,
                Face::NegZ,
            ),
            (
                from.min.z >= space.max.z,
                space.max.z - to.min.z,
                Face::PosZ,
            ),
        ]
        .into_iter()
        .filter(|&(beyond, ..)| beyond)
        .min_by_key(|&(_, past, _)| past)
        .map(|(.., side)| side)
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
