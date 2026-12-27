//! Where a fluid may go from a block that keeps one: from block to block, by the sides that let it, to those
//! that keep it and to the world ([`follow`]). For who asks why a fluid does not arrive, never in a tick's own
//! work: it reads, wakes nothing and moves nothing.
//!
//! It says what may be reached, not what happens first: a block gives by the first of its sides that takes,
//! and never tries the next while that one does.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Face};

use super::{Reservoir, ReservoirRules, Way, may_lie};
use crate::mechanisms::timed::alone;

/// The most blocks followed for one answer.
pub(crate) const MAX_FOLLOWED: usize = 512;

/// Which blocks each gives to.
type Links = BTreeMap<BlockPos, BTreeSet<BlockPos>>;

/// What the fluids are asked of.
pub(crate) struct Around<'a> {
    pub world: &'a VoxelWorld,
    pub registry: &'a BlockRegistry,
    pub rules: &'a ReservoirRules,
    /// What the block of a cell holds: which fluid, by name, and how much.
    pub held: &'a dyn Fn(BlockPos) -> Option<(&'a str, u32)>,
    /// Whether the block of the first cell may reach into the block of the second.
    pub lets_through: &'a dyn Fn(BlockPos, BlockPos) -> bool,
    /// Whether it may make a source in the second.
    pub lets_flow: &'a dyn Fn(BlockPos, BlockPos) -> bool,
}

/// What a way comes to.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum End {
    /// A block that keeps it, with room for so much.
    Room(u32),
    /// A cell of the world where a source may be made.
    World,
    /// A block that would give it further and has nothing to give it to, with room for so much.
    Last(u32),
    /// A block that keeps it and is full.
    Full,
    /// A block that gives nothing further in the state it is in, and would in another.
    Stopped,
    /// A block whose side lets nothing by.
    Shut,
    /// A protected area that lets nothing by.
    Area,
    /// A block that does not take this fluid.
    Refused,
    /// A block that holds another fluid.
    Another,
    /// A cell of the world where a fluid lies already.
    Taken,
    /// A chunk that is not loaded: what is past it is not known.
    Unloaded,
}

impl End {
    /// Whether the fluid may leave by it, as things are.
    pub(crate) const fn is_open(self) -> bool {
        matches!(self, Self::Room(_) | Self::World | Self::Last(_))
    }
}

/// Where a fluid may go from a block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Circuit {
    /// What the ways come to, the nearest first.
    pub ends: Vec<(BlockPos, End)>,
    /// The blocks that give to one another in rounds nothing is known to leave: the nearest, and how many.
    pub round: Option<(BlockPos, usize)>,
    /// Whether it goes on past [`MAX_FOLLOWED`] blocks.
    pub cut: bool,
}

/// What is by one side of a block.
enum Beside {
    /// A block it gives to, or that takes from it.
    Next(BlockPos),
    End(BlockPos, End),
}

impl<'a> Around<'a> {
    fn reservoir(&self, pos: BlockPos) -> Option<&'a Reservoir> {
        self.rules.reservoir(alone(self.world, pos)?)
    }

    /// Why the block `other` of `cell` lets no `fluid` in, whatever its room; `None` when it does.
    fn refusal(&self, other: &Reservoir, cell: BlockPos, fluid: Option<&str>) -> Option<End> {
        let fluid = fluid?;
        if (other.accepts.as_ref()).is_some_and(|names| !names.contains(fluid)) {
            return Some(End::Refused);
        }
        let holds = (self.held)(cell);
        holds
            .is_some_and(|(held, _)| held != fluid)
            .then_some(End::Another)
    }

    /// Whether a source of `fluid`, of any for `None`, may be made in `cell`.
    fn may_lie(&self, cell: BlockPos, fluid: Option<&str>) -> bool {
        let lies = |source: BlockId| may_lie(self.world, self.registry, cell, source);
        match fluid {
            Some(fluid) => self.rules.source(fluid).is_some_and(lies),
            None => self.rules.sources.values().copied().any(lies),
        }
    }

    /// Where the block `own` of `pos` may send `fluid` by `side`; `None` when it has nothing to do with what
    /// is there.
    fn beside(
        &self,
        (pos, own): (BlockPos, &Reservoir),
        side: Face,
        fluid: Option<&str>,
    ) -> Option<Beside> {
        let cell = side.neighbor(pos);
        if !cell.is_in_world() {
            return None;
        }
        let gives = (own.way(Way::Drains)).filter(|does| does.sides.contains(&side));
        if self.world.cell(cell).is_none() {
            // One there could take from it, too.
            let may = gives.is_some() || own.lets(side, false);
            return may.then_some(Beside::End(cell, End::Unloaded));
        }
        if let Some(other) = self.reservoir(cell) {
            let back = side.opposite();
            let takes = (other.way(Way::Draws)).is_some_and(|does| does.sides.contains(&back));
            if gives.is_none() && !takes {
                return None;
            }
            let given = gives.is_some() && other.lets(back, true);
            let taken = takes && own.lets(side, false);
            if !given && !taken {
                // Its own side when it is only taken from.
                let shut = if gives.is_some() { cell } else { pos };
                return Some(Beside::End(shut, End::Shut));
            }
            // An area is asked about the one that reaches out.
            let reaches =
                given && (self.lets_through)(pos, cell) || taken && (self.lets_through)(cell, pos);
            if !reaches {
                return Some(Beside::End(cell, End::Area));
            }
            return Some(match self.refusal(other, cell, fluid) {
                Some(end) => Beside::End(cell, end),
                None => Beside::Next(cell),
            });
        }
        gives.filter(|does| does.sources)?;
        if !(self.lets_flow)(pos, cell) {
            return Some(Beside::End(cell, End::Area));
        }
        if self.may_lie(cell, fluid) {
            return Some(Beside::End(cell, End::World));
        }
        let lies = self.world.fluid(cell).filter(|&lies| lies != BlockId::AIR);
        lies.map(|_| Beside::End(cell, End::Taken))
    }

    /// How much more `own`, which holds what the block of `pos` does, takes of a fluid it lets in.
    fn room(&self, own: &Reservoir, pos: BlockPos) -> u32 {
        let amount = (self.held)(pos).map_or(0, |(_, amount)| amount);
        own.holds.saturating_sub(amount)
    }
}

/// Where `fluid` may go from the block of `start`; any fluid for `None`. `None` when no block there keeps one.
/// At most [`MAX_FOLLOWED`] blocks are looked at.
pub(crate) fn follow(around: &Around<'_>, start: BlockPos, fluid: Option<&str>) -> Option<Circuit> {
    around.reservoir(start)?;
    let mut links = Links::from([(start, BTreeSet::new())]);
    let mut waiting = VecDeque::from([start]);
    let mut reached = Vec::new();
    // From which block, where, and what.
    let mut ends: Vec<(BlockPos, BlockPos, End)> = Vec::new();
    // Those from which the way goes on past what is followed.
    let mut unfollowed = BTreeSet::new();
    while let Some(pos) = waiting.pop_front() {
        reached.push(pos);
        let Some(own) = around.reservoir(pos) else {
            continue;
        };
        let before = ends.len();
        let mut goes_on = false;
        for side in Face::ALL {
            match around.beside((pos, own), side, fluid) {
                Some(Beside::Next(cell)) => {
                    goes_on = true;
                    if !links.contains_key(&cell) {
                        if links.len() >= MAX_FOLLOWED {
                            unfollowed.insert(pos);
                            continue;
                        }
                        links.insert(cell, BTreeSet::new());
                        waiting.push_back(cell);
                    }
                    links.entry(pos).or_default().insert(cell);
                }
                Some(Beside::End(cell, end)) => ends.push((pos, cell, end)),
                None => {}
            }
        }
        // One that empties itself keeps nothing for as long as it may give, and what stops it is said already.
        if own.way(Way::Drains).is_some() && (goes_on || ends.len() > before) {
            continue;
        }
        let room = around.room(own, pos);
        let end = match own.way(Way::Drains) {
            _ if own.stopped && !goes_on => End::Stopped,
            // What asks is no end of its own way.
            _ if pos == start => continue,
            None if room > 0 => End::Room(room),
            Some(_) if room > 0 => End::Last(room),
            _ if goes_on => continue,
            _ => End::Full,
        };
        ends.push((pos, pos, end));
    }
    // Unless it keeps what comes back to it.
    if let Some(own) = around.reservoir(start)
        && own.way(Way::Drains).is_none()
        && links.values().any(|tos| tos.contains(&start))
    {
        let room = around.room(own, start);
        if room > 0 {
            ends.push((start, start, End::Room(room)));
        }
    }
    // Shut by one side, and reached by another.
    ends.retain(|(from, at, end)| {
        !matches!(end, End::Shut | End::Area) || from == at || !links.contains_key(at)
    });
    // A round that nothing leaves, for all that is known.
    let leaves = (ends.iter())
        .filter(|(_, _, end)| end.is_open() || *end == End::Unloaded)
        .map(|&(from, ..)| from)
        .chain(unfollowed.iter().copied());
    let leaving = sources_of(&links, leaves);
    links.retain(|pos, _| !leaving.contains(pos));
    let rounds = without_ends(turned(&without_ends(links)));
    let nearest = reached.iter().find(|&pos| rounds.contains_key(pos));
    let mut told = BTreeSet::new();
    Some(Circuit {
        ends: (ends.into_iter())
            .map(|(_, at, end)| (at, end))
            .filter(|end| told.insert(*end))
            .collect(),
        round: nearest.map(|&pos| (pos, rounds.len())),
        cut: !unfollowed.is_empty(),
    })
}

/// `links` the other way: which blocks give to each.
fn turned(links: &Links) -> Links {
    let mut back: Links = links.keys().map(|&pos| (pos, BTreeSet::new())).collect();
    for (&from, tos) in links {
        for to in tos {
            if let Some(froms) = back.get_mut(to) {
                froms.insert(from);
            }
        }
    }
    back
}

/// `ends`, and every block from which one of them is reached.
fn sources_of(links: &Links, ends: impl Iterator<Item = BlockPos>) -> BTreeSet<BlockPos> {
    let back = turned(links);
    let mut waiting: Vec<BlockPos> = ends.collect();
    let mut found = BTreeSet::new();
    while let Some(pos) = waiting.pop() {
        if found.insert(pos) {
            waiting.extend(back.get(&pos).into_iter().flatten());
        }
    }
    found
}

/// `links` without the blocks that give to none, then without those that gave only to these, and so on: what
/// is left goes round, or leads to what does.
fn without_ends(mut links: Links) -> Links {
    let back = turned(&links);
    let present: BTreeSet<BlockPos> = links.keys().copied().collect();
    let mut ends = Vec::new();
    for (&pos, tos) in &mut links {
        tos.retain(|to| present.contains(to));
        if tos.is_empty() {
            ends.push(pos);
        }
    }
    while let Some(end) = ends.pop() {
        links.remove(&end);
        for from in back.get(&end).into_iter().flatten() {
            if let Some(tos) = links.get_mut(from)
                && tos.remove(&end)
                && tos.is_empty()
            {
                ends.push(*from);
            }
        }
    }
    links
}
