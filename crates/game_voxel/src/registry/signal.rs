//! Where a wire goes (ADR 0075): the blocks it is drawn towards, which are also those it gives its
//! signal to. One rule for who draws it and for who works the signal out, so that a wire never looks
//! joined to what it does not reach.

use super::state::{BlockType, TypeEntry};
use super::{BlockFlags, BlockRegistry};
use crate::Cell;
use crate::chunk::storage::BlockId;
use crate::shape::{CONNECTION_FACES, FaceSupport};
use crate::spatial::raycast::Face;

/// What a block type with a part in signals shows of it: how strong a signal is, and what comes of it,
/// is the server's alone.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SignalShape {
    /// For each state, the sides by which a wire beside it is drawn to it, a bit each
    /// (`1 << Face as u8`): of one that carries, those it goes by.
    pub joins: Vec<u8>,
    /// Whether a signal given into it reaches what is around it. A block without a part in signals
    /// does when it is a whole opaque one.
    pub conducts: bool,
    /// Whether it is a wire: it goes to the blocks it is drawn towards.
    pub points: bool,
    /// Whether it also joins one that climbs a block higher or lower, over the edge between them.
    pub climbs: bool,
}

/// What one state shows of a signal.
#[derive(Clone, Copy)]
struct Shown {
    joins: u8,
    conducts: bool,
    points: bool,
    climbs: bool,
}

impl Shown {
    fn joins(self, side: Face) -> bool {
        self.joins & 1 << side as u8 != 0
    }
}

/// How a wire goes to one of its sides.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Link {
    #[default]
    None,
    /// Along the ground.
    Level,
    /// Along the ground, then up the block beside it.
    Up,
}

/// How a wire goes to each of its four sides, in the order of [`CONNECTION_FACES`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Links(pub [Link; 4]);

impl Links {
    /// How many there are.
    pub const COUNT: u8 = 81;

    /// To every side along the ground: a wire alone.
    pub const CROSS: Self = Self([Link::Level; 4]);

    /// Its number, below [`Links::COUNT`].
    #[must_use]
    pub fn number(self) -> u8 {
        self.0
            .iter()
            .fold(0, |number, &link| 3 * number + link as u8)
    }

    /// Every one, by its number.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..Self::COUNT).map(|number| {
            Self([27, 9, 3, 1].map(|place| match number / place % 3 {
                0 => Link::None,
                1 => Link::Level,
                _ => Link::Up,
            }))
        })
    }

    /// Whether it goes to `side`, one of the four.
    #[must_use]
    pub fn goes(self, side: Face) -> bool {
        let sides = CONNECTION_FACES.iter().zip(self.0);
        sides
            .into_iter()
            .any(|(&face, link)| face == side && link != Link::None)
    }

    /// One that goes along a single line goes to both ends of it, and one that goes nowhere goes
    /// everywhere: a wire has no side by which it stops.
    fn carried_on(self) -> Self {
        // North, east, south, west: the sides of a line are two apart.
        let goes = self.0.map(|link| link != Link::None);
        let [north, east, south, west] = goes;
        let along = [east || west, north || south];
        let mut links = self;
        for ((link, goes), crossed) in links.0.iter_mut().zip(goes).zip(along.into_iter().cycle()) {
            if !goes && !crossed {
                *link = Link::Level;
            }
        }
        links
    }
}

/// Some [`Links`]: when a part of a look is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LinkSet(u128);

impl LinkSet {
    pub const EVERY: Self = Self((1 << Links::COUNT) - 1);

    /// Those `holds` says.
    #[must_use]
    pub fn of(holds: impl Fn(Links) -> bool) -> Self {
        let held = Links::all().filter(|&links| holds(links));
        Self(held.fold(0, |set, links| set | 1 << links.number()))
    }

    #[must_use]
    pub fn holds(self, links: Links) -> bool {
        self.0 >> links.number() & 1 != 0
    }
}

impl Default for LinkSet {
    fn default() -> Self {
        Self::EVERY
    }
}

impl TypeEntry {
    fn shown_signal(&self, state: u16) -> Option<Shown> {
        let shape = self.signal.as_ref()?;
        Some(Shown {
            joins: shape.joins.get(usize::from(state)).copied().unwrap_or(0),
            conducts: shape.conducts,
            points: shape.points,
            climbs: shape.climbs,
        })
    }
}

impl BlockRegistry {
    /// What type `block` shows of the signals it has a part in, as declared.
    #[must_use]
    pub fn type_signal(&self, block: BlockType) -> Option<&SignalShape> {
        self.entry(block)?.signal.as_ref()
    }

    fn shown_signal(&self, id: BlockId) -> Option<Shown> {
        let state = self.state_ref(id)?;
        self.entry(state.block)?.shown_signal(state.index)
    }

    /// Whether a signal given into `id` reaches what is around it.
    #[must_use]
    pub fn conducts_signal(&self, id: BlockId) -> bool {
        self.shown_signal(id).map_or_else(
            || {
                self.is(id, BlockFlags::OPAQUE)
                    && !self.is(id, BlockFlags::UNKNOWN)
                    && self.collision(id).is_full()
            },
            |shown| shown.conducts,
        )
    }

    /// Whether what `cell` holds does; two halves together are a whole block.
    #[must_use]
    pub fn cell_conducts_signal(&self, cell: Cell) -> bool {
        cell.is_mixed() || self.conducts_signal(cell.first)
    }

    /// Whether wires around a cell go the same ways whichever of `one` and `other` it holds.
    #[must_use]
    pub fn links_alike(&self, one: Cell, other: Cell) -> bool {
        if one.is_mixed() || other.is_mixed() {
            return one == other;
        }
        let of = |cell: Cell| {
            let shown = self.shown_signal(cell.first);
            // What else of it matters is to conduct, or not, and to be a wall.
            (
                shown.map_or((0, false), |shown| (shown.joins, shown.climbs)),
                self.cell_conducts_signal(cell),
                CONNECTION_FACES
                    .map(|side| self.cell_support_offered(cell, side) == FaceSupport::Full),
            )
        };
        of(one) == of(other)
    }

    /// Where the wire `id` goes, from what is around it: `at` tells the cell so many blocks from its
    /// own, `None` past the edge of the world, and its error comes back. Nowhere for a block that is
    /// no wire.
    ///
    /// It goes to the blocks that join by the side between them, up the block beside it to a wire
    /// over that one unless a block over it cuts it, and down over the edge the same way; then as
    /// [`Links::carried_on`] says.
    pub fn wire_links<E>(
        &self,
        id: BlockId,
        at: impl Fn([i32; 3]) -> Result<Option<Cell>, E>,
    ) -> Result<Links, E> {
        let Some(own) = self.shown_signal(id).filter(|own| own.points) else {
            return Ok(Links::default());
        };
        let single = |cell: Option<Cell>| {
            let cell = cell.filter(|cell| !cell.is_mixed())?;
            self.shown_signal(cell.first)
        };
        let conducts =
            |cell: Option<Cell>| cell.is_some_and(|cell| self.cell_conducts_signal(cell));
        let climbs_up = own.climbs && !conducts(at([0, 1, 0])?);
        let mut links = Links::default();
        for (link, &side) in links.0.iter_mut().zip(&CONNECTION_FACES) {
            if !own.joins(side) {
                continue;
            }
            let back = side.opposite();
            let climber =
                |cell| single(cell).is_some_and(|other| other.climbs && other.joins(back));
            let [x, _, z] = side.offset();
            let beside = at([x, 0, z])?;
            if climbs_up && climber(at([x, 1, z])?) {
                let wall = beside
                    .is_some_and(|cell| self.cell_support_offered(cell, back) == FaceSupport::Full);
                *link = if wall { Link::Up } else { Link::Level };
            } else if single(beside).is_some_and(|other| other.joins(back))
                || (own.climbs && !conducts(beside) && climber(at([x, -1, z])?))
            {
                *link = Link::Level;
            }
        }
        let mut links = links.carried_on();
        for (link, &side) in links.0.iter_mut().zip(&CONNECTION_FACES) {
            if !own.joins(side) {
                *link = Link::None;
            }
        }
        Ok(links)
    }
}

#[cfg(test)]
mod tests;
