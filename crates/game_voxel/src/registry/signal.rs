//! Where a wire goes (ADR 0075): the blocks it is drawn towards, which are also those it gives its
//! signal to. One rule for who draws it and for who works the signal out, so that a wire never looks
//! joined to what it does not reach.

use super::{BlockFlags, BlockRegistry, BlockType};
use crate::Cell;
use crate::chunk::storage::BlockId;
use crate::shape::{ALL_FACES, CONNECTION_FACES, FaceSupport};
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
    /// Whether it also goes over the edges of the blocks beside it, to one that climbs too.
    pub climbs: bool,
    /// For each state, the side it lies on: a wire goes along that face of its cell. Empty: on the
    /// block under it, in every state.
    pub lies: Vec<Face>,
}

/// The four ways a wire that lies on `surface` goes, each across from the one two places farther: north,
/// east, south and west on the ground.
#[must_use]
pub const fn ways_along(surface: Face) -> [Face; 4] {
    match surface {
        Face::NegY | Face::PosY => CONNECTION_FACES,
        Face::NegZ | Face::PosZ => [Face::PosY, Face::PosX, Face::NegY, Face::NegX],
        Face::NegX | Face::PosX => [Face::PosY, Face::PosZ, Face::NegY, Face::NegZ],
    }
}

/// How a wire goes to one of its sides.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Link {
    #[default]
    None,
    /// Along what it lies on.
    Level,
    /// Along what it lies on, then up the block beside it, away from there.
    Up,
}

/// How a wire goes each of its four ways, in the order of [`ways_along`] what it lies on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Links(pub [Link; 4]);

impl Links {
    /// How many there are.
    pub const COUNT: u8 = 81;

    /// Every way, level: a wire alone.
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

    /// Whether a wire that lies on `surface` goes to `side`.
    #[must_use]
    pub fn goes(self, surface: Face, side: Face) -> bool {
        let ways = ways_along(surface).into_iter().zip(self.0);
        ways.into_iter()
            .any(|(way, link)| way == side && link != Link::None)
    }

    /// One that goes along a single line goes to both ends of it, and one that goes nowhere goes
    /// everywhere: a wire has no side by which it stops.
    fn carried_on(self) -> Self {
        // On the ground north, east, south and west: the ends of a line are two apart.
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

/// What one block shows of signals.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Shown {
    joins: u8,
    /// The sides it offers whole, which a wire goes up along.
    walls: u8,
    lies: Face,
    conducts: bool,
    points: bool,
    climbs: bool,
}

impl Shown {
    /// An id past the end: a whole block that is none of ours.
    const UNKNOWN: Self = Self {
        joins: 0,
        walls: ALL_FACES,
        lies: Face::NegY,
        conducts: false,
        points: false,
        climbs: false,
    };

    fn joins(self, side: Face) -> bool {
        self.joins & 1 << side as u8 != 0
    }
}

/// A block another one joins.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Joined {
    /// How far it is from that one's cell.
    pub at: [i32; 3],
    pub block: BlockId,
    /// How a wire goes there.
    pub link: Link,
}

/// What each block of a registry shows of signals, by id: all it takes to tell which blocks join, read
/// for each wire drawn and each one a signal goes through.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SignalTable {
    of: Vec<Shown>,
}

impl SignalTable {
    pub(super) fn of(registry: &BlockRegistry) -> Self {
        Self {
            of: registry.ids().map(|id| registry.shown_signal(id)).collect(),
        }
    }

    fn shown(&self, id: BlockId) -> Shown {
        let shown = self.of.get(usize::from(id.0));
        shown.copied().unwrap_or(Shown::UNKNOWN)
    }

    /// Whether what `cell` holds conducts: a signal given into it reaches what is around it, and no wire
    /// goes through it. Two halves together are a whole block.
    #[must_use]
    pub fn conducts(&self, cell: Option<Cell>) -> bool {
        cell.is_some_and(|cell| cell.is_mixed() || self.shown(cell.first).conducts)
    }

    /// Whether `cell` offers `face` whole: a wire goes up along it.
    fn is_wall(&self, cell: Option<Cell>, face: Face) -> bool {
        cell.is_some_and(|cell| {
            cell.is_mixed() || self.shown(cell.first).walls & 1 << face as u8 != 0
        })
    }

    /// The side `block` lies on.
    #[must_use]
    pub fn surface(&self, block: BlockId) -> Face {
        self.shown(block).lies
    }

    /// Whether signals and wires around a cell are the same whichever of `one` and `other` it holds.
    #[must_use]
    pub fn alike(&self, one: Cell, other: Cell) -> bool {
        if one.is_mixed() || other.is_mixed() {
            return one == other;
        }
        self.shown(one.first) == self.shown(other.first)
    }

    /// The blocks `block` joins by its side `by`, or over an edge that way, each told to `found`: two of
    /// them join each other, or neither does. `above` and `beside`: the cells over it, away from what it
    /// lies on, and across `by`. `at` tells the cell so many blocks from its own, `None` past the edge of
    /// the world, and its error comes back.
    ///
    /// Two blocks join by the side between them when both go by it; two wires, when they lie on the same
    /// side too. Those that climb also join:
    /// - up the block beside, one that lies on that block's top, unless what is over this one conducts;
    /// - down over the edge, one that lies under it the same way, or on the side of the block this one
    ///   lies on, unless what is beside this one conducts;
    /// - in the corner of a cell, where the block it lies on meets the one beside: from the ground, one on
    ///   that wall right over it.
    pub fn joined<E>(
        &self,
        block: BlockId,
        by: Face,
        [above, beside]: [Option<Cell>; 2],
        at: impl Fn([i32; 3]) -> Result<Option<Cell>, E>,
        mut found: impl FnMut(Joined),
    ) -> Result<(), E> {
        let own = self.shown(block);
        if !own.joins(by) {
            return Ok(());
        }
        let (lies, over, back) = (own.lies, own.lies.opposite(), by.opposite());
        let along = by != lies && by != over;
        let single = |cell: Option<Cell>| {
            let cell = cell.filter(|cell| !cell.is_mixed())?;
            Some((cell.first, self.shown(cell.first)))
        };
        let mut meets = |at, block, link| found(Joined { at, block, link });
        if let Some((block, other)) = single(beside)
            && other.joins(back)
            && (!own.points || !other.points || along && other.lies == lies)
        {
            meets(by.offset(), block, Link::Level);
        }
        if !own.climbs || !along {
            return Ok(());
        }
        // What climbs there, lies on `surface` and goes by `side`.
        let climber = |cell, surface: Face, side: Face| {
            let (block, other) = single(cell)?;
            (other.climbs && other.lies == surface && other.joins(side)).then_some(block)
        };
        let wall = self.is_wall(beside, back);
        if wall && let Some(block) = climber(above, by, lies) {
            meets(over.offset(), block, Link::Up);
        }
        if let Some(block) = climber(beside, by, lies)
            && self.is_wall(at(sum(by, lies))?, over)
        {
            meets(by.offset(), block, Link::Level);
        }
        if !self.conducts(above) {
            let up = sum(by, over);
            if let Some(block) = climber(at(up)?, lies, back) {
                meets(up, block, if wall { Link::Up } else { Link::Level });
            }
        }
        if !self.conducts(beside) {
            let down = sum(by, lies);
            let cell = at(down)?;
            if let Some(block) = climber(cell, lies, back).or_else(|| climber(cell, back, over)) {
                meets(down, block, Link::Level);
            }
        }
        Ok(())
    }

    /// Where the wire `id` goes, from what is around it, which `at` tells as for
    /// [`joined`](Self::joined); nowhere for a block that is no wire. It goes to what it joins, then as
    /// [`Links::carried_on`] says.
    pub fn links<E>(
        &self,
        id: BlockId,
        at: impl Fn([i32; 3]) -> Result<Option<Cell>, E>,
    ) -> Result<Links, E> {
        let own = self.shown(id);
        if !own.points {
            return Ok(Links::default());
        }
        let ways = ways_along(own.lies);
        let above = at(own.lies.opposite().offset())?;
        let mut links = Links::default();
        for (link, way) in links.0.iter_mut().zip(ways) {
            if own.joins(way) {
                let around = [above, at(way.offset())?];
                self.joined(id, way, around, &at, |one| *link = one.link.max(*link))?;
            }
        }
        let mut links = links.carried_on();
        for (link, way) in links.0.iter_mut().zip(ways) {
            if !own.joins(way) {
                *link = Link::None;
            }
        }
        Ok(links)
    }
}

/// The cell one step both ways.
fn sum(one: Face, other: Face) -> [i32; 3] {
    let ([x, y, z], [dx, dy, dz]) = (one.offset(), other.offset());
    [x + dx, y + dy, z + dz]
}

impl BlockRegistry {
    /// What type `block` shows of the signals it has a part in, as declared.
    #[must_use]
    pub fn type_signal(&self, block: BlockType) -> Option<&SignalShape> {
        self.entry(block)?.signal.as_ref()
    }

    /// What each block shows of signals.
    #[must_use]
    pub const fn signal_table(&self) -> &SignalTable {
        &self.signals
    }

    fn shown_signal(&self, id: BlockId) -> Shown {
        let walls = Face::ALL.into_iter();
        let walls = walls.filter(|&face| self.support_offered(id, face) == FaceSupport::Full);
        let shown = Shown {
            walls: walls.fold(0, |all, face| all | 1 << face as u8),
            conducts: self.is(id, BlockFlags::OPAQUE)
                && !self.is(id, BlockFlags::UNKNOWN)
                && self.collision(id).is_full(),
            ..Shown::UNKNOWN
        };
        let state = self.state_ref(id);
        let part = state.and_then(|state| Some((state, self.entry(state.block)?)));
        let part = part.and_then(|(state, entry)| Some((state.index, entry.signal.as_ref()?)));
        let Some((state, signal)) = part else {
            return shown;
        };
        let state = usize::from(state);
        Shown {
            joins: signal.joins.get(state).copied().unwrap_or(0),
            lies: signal.lies.get(state).copied().unwrap_or(Face::NegY),
            conducts: signal.conducts,
            points: signal.points,
            climbs: signal.climbs,
            ..shown
        }
    }

    /// Whether a signal given into `id` reaches what is around it.
    #[must_use]
    pub fn conducts_signal(&self, id: BlockId) -> bool {
        self.signals.shown(id).conducts
    }

    /// [`SignalTable::links`] of this registry's wires.
    pub fn wire_links<E>(
        &self,
        id: BlockId,
        at: impl Fn([i32; 3]) -> Result<Option<Cell>, E>,
    ) -> Result<Links, E> {
        self.signals.links(id, at)
    }
}

#[cfg(test)]
mod tests;
