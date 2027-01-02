//! Where a fluid may go from a block that keeps one: from block to block, by the sides that let it, to those
//! that keep it and to the world ([`follow`]). For who asks why a fluid does not arrive, never in a tick's own
//! work: it reads, wakes nothing and moves nothing.
//!
//! It says what may be reached, not what happens first: a block gives by the first of its sides that takes,
//! and never tries the next while that one does.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Face};

use super::{Pouring, Reservoir, ReservoirRules, Way, may_lie};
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
    /// A block past which it goes no further, as things are, with room for so much.
    Last(u32),
    /// The block asked about, which keeps what comes back to it.
    Back,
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
        matches!(
            self,
            Self::Room(_) | Self::World | Self::Last(_) | Self::Back
        )
    }
}

/// Where a fluid may go from a block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Circuit {
    /// What the ways come to, the nearest first.
    pub ends: Vec<(BlockPos, End)>,
    /// The blocks that give to one another in a round nothing is known to leave: the nearest, and how many.
    pub round: Option<(BlockPos, usize)>,
    /// Whether it goes on past [`MAX_FOLLOWED`] blocks.
    pub cut: bool,
}

/// What is by one side of a block.
enum Beside {
    /// A block it gives to (`given`), or that takes from it.
    Next {
        cell: BlockPos,
        given: bool,
    },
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

    /// Where the block `own` of `pos` may send `fluid` by `side`, the world left out ([`Self::outside`]);
    /// `None` when it has nothing to do with what is there.
    fn beside(
        &self,
        (pos, own): (BlockPos, &Reservoir),
        side: Face,
        fluid: Option<&str>,
    ) -> Option<Beside> {
        let cell = side.neighbor(pos);
        if !self.world.holds(cell) {
            return None;
        }
        let gives = gives_by(own, side).is_some();
        if self.world.cell(cell).is_none() {
            // One there could take from it, too.
            let may = gives || own.lets(side, false);
            return may.then_some(Beside::End(cell, End::Unloaded));
        }
        let other = self.reservoir(cell)?;
        let back = side.opposite();
        let takes = (other.way(Way::Draws)).is_some_and(|does| does.sides.contains(&back));
        if !gives && !takes {
            return None;
        }
        let given = gives && other.lets(back, true);
        let taken = takes && own.lets(side, false);
        if !given && !taken {
            // Its own side when it is only taken from.
            return Some(Beside::End(if gives { cell } else { pos }, End::Shut));
        }
        // An area is asked about the one that reaches out.
        let given = given && (self.lets_through)(pos, cell);
        let taken = taken && (self.lets_through)(cell, pos);
        if !given && !taken {
            return Some(Beside::End(cell, End::Area));
        }
        Some(match self.refusal(other, cell, fluid) {
            Some(end) => Beside::End(cell, end),
            None => Beside::Next { cell, given },
        })
    }

    /// What the block `own` of `pos` finds of the world by `side`, if it makes sources there. A block that
    /// keeps a fluid comes first, and says itself why it takes none.
    fn outside(
        &self,
        (pos, own): (BlockPos, &Reservoir),
        side: Face,
        fluid: Option<&str>,
    ) -> Option<(BlockPos, End)> {
        gives_by(own, side).filter(|does| does.sources)?;
        let cell = side.neighbor(pos);
        let lies = self.world.fluid(cell).filter(|_| cell.is_in_world())?;
        let is_free = self.reservoir(cell).is_none();
        if !(self.lets_flow)(pos, cell) {
            return is_free.then_some((cell, End::Area));
        }
        if self.may_lie(cell, fluid) {
            return Some((cell, End::World));
        }
        (is_free && lies != BlockId::AIR).then_some((cell, End::Taken))
    }

    /// How much more `own`, which holds what the block of `pos` does, takes of a fluid it lets in.
    fn room(&self, own: &Reservoir, pos: BlockPos) -> u32 {
        let amount = (self.held)(pos).map_or(0, |(_, amount)| amount);
        own.holds.saturating_sub(amount)
    }
}

/// What `own` does to empty itself, when it does by `side`.
fn gives_by(own: &Reservoir, side: Face) -> Option<&Pouring> {
    own.way(Way::Drains)
        .filter(|does| does.sides.contains(&side))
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
    let mut start_keeps = false;
    // Those that keep a fluid, are full, and give some only to what takes it.
    let mut full = Vec::new();
    while let Some(pos) = waiting.pop_front() {
        reached.push(pos);
        let Some(own) = around.reservoir(pos) else {
            continue;
        };
        // Whether it gives to something by itself, and whether anything gets some from it at all.
        let (mut gives_on, mut goes_on) = (false, false);
        for side in Face::ALL {
            match around.beside((pos, own), side, fluid) {
                Some(Beside::Next { cell, given }) => {
                    goes_on = true;
                    gives_on |= given;
                    if links.contains_key(&cell) || links.len() < MAX_FOLLOWED {
                        links.entry(pos).or_default().insert(cell);
                        links.entry(cell).or_insert_with(|| {
                            waiting.push_back(cell);
                            BTreeSet::new()
                        });
                    } else {
                        unfollowed.insert(pos);
                    }
                }
                Some(Beside::End(cell, end)) => {
                    gives_on |= end == End::Unloaded && gives_by(own, side).is_some();
                    ends.push((pos, cell, end));
                }
                None => {}
            }
            if let Some((cell, end)) = around.outside((pos, own), side, fluid) {
                gives_on |= end == End::World;
                ends.push((pos, cell, end));
            }
        }
        if own.stopped && !goes_on {
            ends.push((pos, pos, End::Stopped));
        }
        // What asks is no end of its own way.
        if pos == start {
            start_keeps = !gives_on;
            continue;
        }
        // One that gives nothing by itself keeps what it gets, even if others take from it.
        let end = match around.room(own, pos) {
            _ if gives_on => continue,
            0 if goes_on => {
                full.push(pos);
                continue;
            }
            0 if own.stopped => continue,
            0 => End::Full,
            room if goes_on || own.way(Way::Drains).is_none() && !own.stopped => End::Room(room),
            room => End::Last(room),
        };
        ends.push((pos, pos, end));
    }
    if start_keeps && links.values().any(|tos| tos.contains(&start)) {
        ends.push((start, start, End::Back));
    }
    // Shut by one side, and reached by another.
    ends.retain(|(from, at, end)| {
        !matches!(end, End::Shut | End::Area) || from == at || !links.contains_key(at)
    });
    // What is left leads nowhere, for all that is known.
    let leaves = (ends.iter())
        .filter(|(_, _, end)| end.is_open() || *end == End::Unloaded)
        .map(|&(from, ..)| from)
        .chain(unfollowed.iter().copied());
    let leaving = spread(&turned(&links), leaves);
    links.retain(|pos, _| !leaving.contains(pos));
    let full = full.into_iter().filter(|pos| links.contains_key(pos));
    ends.extend(full.map(|pos| (pos, pos, End::Full)));
    // Before what stops it, the last blocks that have room are filled all the same.
    let rounds = without_ends(links.clone());
    let room = |pos: BlockPos| {
        if pos == start || rounds.contains_key(&pos) {
            return 0;
        }
        around.reservoir(pos).map_or(0, |own| around.room(own, pos))
    };
    let back = turned(&links);
    let roomy: Vec<(BlockPos, u32)> = (reached.iter())
        .filter(|&pos| links.contains_key(pos))
        .map(|&pos| (pos, room(pos)))
        .filter(|&(_, room)| room > 0)
        .collect();
    // It goes on from these, to one that has room.
    let givers = roomy.iter().filter_map(|(pos, _)| back.get(pos));
    let before = spread(&back, givers.flatten().copied());
    let last = roomy.iter().filter(|(pos, _)| !before.contains(pos));
    ends.extend(last.map(|&(pos, room)| (pos, pos, End::Last(room))));
    let filled = spread(&back, roomy.iter().map(|&(pos, _)| pos));
    links.retain(|pos, _| !filled.contains(pos));
    let mut told = BTreeSet::new();
    Some(Circuit {
        ends: (ends.into_iter())
            .map(|(_, at, end)| (at, end))
            .filter(|end| told.insert(*end))
            .collect(),
        round: round(links, &reached),
        cut: !unfollowed.is_empty(),
    })
}

/// The round of `links` nearest in `reached`: its first block, and how many it has.
fn round(links: Links, reached: &[BlockPos]) -> Option<(BlockPos, usize)> {
    let rounds = without_ends(turned(&without_ends(links)));
    let &nearest = reached.iter().find(|&pos| rounds.contains_key(pos))?;
    // Two of them may be joined by a way: those it both leads to and comes from.
    let before = spread(&rounds, [nearest].into_iter());
    let after = spread(&turned(&rounds), [nearest].into_iter());
    Some((nearest, before.intersection(&after).count()))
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

/// `from`, and every block `links` lead to from there.
fn spread(links: &Links, from: impl Iterator<Item = BlockPos>) -> BTreeSet<BlockPos> {
    let mut waiting: Vec<BlockPos> = from.collect();
    let mut found = BTreeSet::new();
    while let Some(pos) = waiting.pop() {
        if found.insert(pos) {
            waiting.extend(links.get(&pos).into_iter().flatten());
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
