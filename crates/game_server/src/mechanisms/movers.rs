//! What moves stacks without a player (ADR 0095): the content's `gathers` and `throws` components, and the
//! `sides` of its containers, on the world's ids ([`MoverRules`]); and which of these blocks have something
//! to do, and when ([`updates`]). Moving a stack is the item system's: this module names neither the containers
//! nor what lies in the world.
//!
//! A block that found nothing to move, or no room for it, sleeps until something it depends on changes: its
//! container or one against it, a block there, what lies in its box, a chunk that comes. So one that has
//! nothing to do costs nothing (INV-30).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use game_content::blocks::{MoveRule, Movers};
use game_voxel::shape::CellTurn;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, Face, LocalPos};

use super::around::chunks_of;
use super::matches::away;
use super::scheduled::ticks;

pub(crate) mod updates;

pub use updates::MoverUpdates;
pub(crate) use updates::Went;

/// One of the two things such a block does.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Way {
    Gathers,
    Throws,
}

impl Way {
    pub(crate) const ALL: [Self; 2] = [Self::Gathers, Self::Throws];
}

/// What a state of a block does by itself: a `gathers` or a `throws`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Moving {
    /// The slots of its own container it fills, or empties.
    pub(crate) slots: Range<u16>,
    /// The sides of the world where the other container stands, the first first.
    pub(crate) sides: Vec<Face>,
    /// The first and the last cell where it picks up what lies there, from its own.
    cells: Option<[[i16; 3]; 2]>,
    /// Whether it throws into the world.
    pub(crate) on_ground: bool,
    /// The items it moves, by name; `None`: all.
    pub(crate) takes: Option<Arc<BTreeSet<String>>>,
    /// The most items of one move.
    pub(crate) count: u16,
    /// Ticks between two.
    every: u64,
    /// How many times it does so once it is in such a state; `None`: as long as it is.
    times: Option<u8>,
}

impl Moving {
    fn new(rule: &MoveRule, turn: CellTurn) -> Self {
        Self {
            slots: rule.slots.clone(),
            sides: rule
                .sides
                .iter()
                .map(|side| turn.face(side.face()))
                .collect(),
            cells: rule.cells.map(|cells| {
                // Turned about the middle of the block's own cell, one unit wide.
                let [low, past] = turn.spread(cells, 1);
                [low, past.map(|past| past - 1)]
            }),
            on_ground: rule.on_ground,
            takes: rule.takes.clone().map(Arc::new),
            count: rule.count,
            every: ticks(rule.every_ms).into(),
            times: rule.times,
        }
    }

    /// The first and the last cell where one at `pos` picks up what lies there.
    pub(crate) fn cells(&self, pos: BlockPos) -> Option<(BlockPos, BlockPos)> {
        self.cells
            .map(|[low, high]| (away(pos, low), away(pos, high)))
    }
}

/// What a state of a block does by itself.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Mover {
    gathers: Option<Moving>,
    throws: Option<Moving>,
}

impl Mover {
    fn way(&self, way: Way) -> Option<&Moving> {
        match way {
            Way::Gathers => self.gathers.as_ref(),
            Way::Throws => self.throws.as_ref(),
        }
    }

    /// The box of one at `pos`, if it picks things up.
    fn cells(&self, pos: BlockPos) -> Option<(BlockPos, BlockPos)> {
        self.gathers.as_ref()?.cells(pos)
    }

    /// The chunks one at `pos` has to know of: those of its box, and those where another container of its may
    /// stand but its own.
    fn chunks(&self, pos: BlockPos) -> BTreeSet<ChunkPos> {
        let mut chunks: BTreeSet<ChunkPos> =
            self.cells(pos).into_iter().flat_map(chunks_of).collect();
        let own = pos.chunk();
        let moving = Way::ALL.into_iter().filter_map(|way| self.way(way));
        let beside = moving.flat_map(|moving| &moving.sides);
        let beside = beside.map(|side| side.neighbor(pos).chunk());
        chunks.extend(beside.filter(|&chunk| chunk != own));
        chunks
    }
}

/// Some sides of a container, in the world's axes, and the slots they lead to.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Side {
    faces: Vec<Face>,
    slots: Range<u16>,
    put: bool,
    take: bool,
}

/// What moves without a player in a world, on its ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MoverRules {
    /// By block id: its place in `movers`. Empty when no block moves anything.
    of: Vec<Option<u16>>,
    movers: Vec<Mover>,
    /// The sides of each state of a container that has some, in the order of its file.
    sides: BTreeMap<BlockId, Vec<Side>>,
}

impl MoverRules {
    /// What the blocks of `content` move, and what passes by the sides of its containers, on `registry`'s
    /// ids. A type or a state the registry lacks does nothing.
    #[must_use]
    pub fn new(content: &Movers, registry: &BlockRegistry) -> Self {
        let mut all = Self::default();
        if content.blocks.is_empty() {
            // Nothing asks what passes by a side.
            return all;
        }
        let mut of = vec![None; registry.len()];
        for id in registry.ids() {
            let named = registry.block_type(id);
            let Some((name, state)) = named
                .and_then(|kind| registry.type_name(kind))
                .zip(registry.state_index(id).map(usize::from))
            else {
                continue;
            };
            if let Some(sided) = content.sides.get(name)
                && let Some(&turn) = sided.turns.get(state)
            {
                let sides = sided.sides.iter().map(|side| Side {
                    faces: (side.from.iter())
                        .map(|from| turn.face(from.face()))
                        .collect(),
                    slots: side.slots.clone(),
                    put: side.put,
                    take: side.take,
                });
                all.sides.insert(id, sides.collect());
            }
            let Some(moving) = content.blocks.get(name) else {
                continue;
            };
            let Some(&turn) = moving.turns.get(state) else {
                continue;
            };
            let way = |rules: &[Option<MoveRule>]| {
                let rule = rules.get(state)?.as_ref()?;
                Some(Moving::new(rule, turn))
            };
            let mover = Mover {
                gathers: way(&moving.gathers),
                throws: way(&moving.throws),
            };
            // As many as blocks at most, which are numbered so.
            if mover != Mover::default()
                && let (Ok(at), Some(slot)) = (
                    u16::try_from(all.movers.len()),
                    of.get_mut(usize::from(id.0)),
                )
            {
                *slot = Some(at);
                all.movers.push(mover);
            }
        }
        all.of = of;
        all
    }

    /// Whether no block moves anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.movers.is_empty()
    }

    fn mover(&self, block: BlockId) -> Option<&Mover> {
        let at = self.of.get(usize::from(block.0)).copied().flatten()?;
        self.movers.get(usize::from(at))
    }

    /// What `block` does that way.
    pub(crate) fn moving(&self, block: BlockId, way: Way) -> Option<&Moving> {
        self.mover(block)?.way(way)
    }

    /// The slots that the side `face` of the container `block` leads to, for what is put in or for what is
    /// taken out: in the order of its file.
    pub(crate) fn slots(&self, block: BlockId, face: Face, put: bool) -> Vec<Range<u16>> {
        let sides = self.sides.get(&block).into_iter().flatten();
        sides
            .filter(|side| side.faces.contains(&face) && if put { side.put } else { side.take })
            .map(|side| side.slots.clone())
            .collect()
    }

    /// The cells of a chunk that comes whose blocks move something.
    pub(crate) fn scan(&self, blocks: &ChunkStorage) -> Vec<LocalPos> {
        let moves = |id: BlockId| self.mover(id).is_some();
        if self.is_empty() || !blocks.may_hold(moves) {
            return Vec::new();
        }
        LocalPos::all()
            .filter(|&at| moves(blocks.get(at)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
