//! Blocks that push others (ADR 0057): the content's `pushes` and `push` components on
//! the world's ids ([`PushRules`]), and the pure [`PushRules::judge`] of one mover: is it where its
//! state wants it, and if not, which blocks go with its next step. The frame applies a plan as one
//! set of changes (`edit::frame`): no block is ever between two cells, so a stop, an unload or a budget
//! cannot lose or double one.
//!
//! A mover is judged by events only (INV-30): its state changed, its chunk loads
//! ([`PushRules::scan`]), its turn came ([`PushUpdates::turns`]: its delay, its next step, a player
//! in the way), or one of the cells that stopped it changed ([`PushUpdates::changed`]). At rest or
//! stopped, it costs nothing.
//!
//! What goes with a step is gathered from the first block in its way, each once, in a fixed order:
//! what is before it, the other parts of its block (ADR 0056), and its neighbours when it sticks.
//! One that stays, too much weight, the edge of the world or the mover itself stop the step; a cell
//! not loaded is waited for, never taken for free.

use std::collections::{BTreeMap, BTreeSet};

use game_content::blocks::{PushReaction, Pushed, PusherRule, Pushes, Sticks};
use game_sim::TICK_HZ;
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, Face, LandEdge,
    LocalPos, chunk::SupportScan, registry::BlockType,
};

use super::scheduled::ticks;

pub(crate) mod updates;

pub use updates::PushUpdates;

/// Default of `push_retry_ticks`: a third of a second.
pub const DEFAULT_PUSH_RETRY_TICKS: u32 = TICK_HZ / 3;
/// Code ceiling of `push_retry_ticks`: a minute.
pub const MAX_PUSH_RETRY_TICKS: u32 = 60 * TICK_HZ;

/// The blocks that push, and how every block takes a push, on a world's ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PushRules {
    /// By block id; empty when nothing pushes.
    movers: Vec<Option<Mover>>,
    pushers: Vec<Pusher>,
    /// How each block takes a push, by block id; empty when nothing pushes.
    takes: Vec<Takes>,
    /// What the blocks that stick take along, each once.
    sticks: Vec<Stuck>,
}

/// A state of a block that pushes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Mover {
    /// Its type's rule, by index into [`PushRules::pushers`].
    pusher: u16,
    /// How far out it is, and wants to be.
    extended: u8,
    wanted: u8,
    toward: Face,
    /// The same one step nearer to what it wants; `None` when it is there.
    next: Option<BlockId>,
}

/// A type's `pushes`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pusher {
    strength: u32,
    pulls: bool,
    head: Option<BlockType>,
    shaft: Option<BlockType>,
    reach: u8,
    /// Ticks before its first step out or back; 0: at once.
    delay: u32,
    /// Ticks a step takes, at least 1.
    step: u32,
}

/// How a block takes a push.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Takes {
    reaction: PushReaction,
    weight: u8,
    /// What it takes along, by index into [`PushRules::sticks`]; `None`: nothing.
    sticks: Option<u16>,
}

impl Takes {
    /// Takes nothing along, of weight 1.
    const fn alone(reaction: PushReaction) -> Self {
        Self {
            reaction,
            weight: 1,
            sticks: None,
        }
    }
}

/// Which neighbours a block takes along.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Stuck {
    All,
    Only(BTreeSet<BlockType>),
    But(BTreeSet<BlockType>),
}

impl Stuck {
    fn takes(&self, block: Option<BlockType>) -> bool {
        match self {
            Self::All => true,
            Self::Only(blocks) => block.is_some_and(|block| blocks.contains(&block)),
            Self::But(blocks) => block.is_none_or(|block| !blocks.contains(&block)),
        }
    }
}

/// What becomes of a mover asked about.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Judged {
    /// It is none, or where it wants to be.
    Rests,
    /// It waits this many ticks first.
    Waits(u32),
    /// A cell its step reads is in this chunk, not loaded; the blocks looked at before it.
    Unknown(ChunkPos, usize),
    /// Something stops it, and one of these cells has to change first.
    Stopped(BTreeSet<BlockPos>, Stopping),
    /// A player is where something would come; what it cost ([`Plan::cost`]).
    Body(usize),
    Steps(Plan),
}

/// One step of a mover.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Plan {
    /// Every cell it changes, its own among them, and what that cell then holds.
    pub writes: Vec<(BlockPos, Cell)>,
    /// The cells the blocks that went along left, in the order they were found, then the one its
    /// head left: the mover's own when it only came out, which `out` is then.
    pub left: Vec<BlockPos>,
    pub out: BlockId,
    /// The side they went to.
    pub toward: Face,
    /// Blocks that went along, and the cells whose blocks broke, as they were.
    pub moved: usize,
    pub broken: Vec<(BlockPos, Cell)>,
    /// Ticks the step takes: the mover does nothing else before they are over.
    pub ticks: u32,
    /// The cells it changes, and the blocks it looked at that do not come.
    pub cost: usize,
    /// What kept from coming the block it would have pulled.
    pub without: Option<Stopping>,
}

/// What stops a push: the first cell found that does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Stopping {
    pub at: BlockPos,
    pub why: StoppedBy,
}

/// Why a cell stops a push.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StoppedBy {
    /// It is the mover's own.
    Mover,
    /// It is past the world's edge.
    Edge,
    /// Something took the place of what the mover holds out there.
    HeldOut,
    /// Its block stays where it is.
    Stays,
    /// With its block the mover has more to move than it can.
    Weight,
    /// A player is where it would come.
    Body,
}

/// What goes with a step.
#[derive(Default, Debug)]
struct Gathered {
    /// Each block that goes, as it was, in the order they were found.
    moved: Vec<(BlockPos, Cell)>,
    broken: Vec<(BlockPos, Cell)>,
}

impl Gathered {
    /// The cells they leave, emptied.
    fn left(&self) -> BTreeMap<BlockPos, Cell> {
        self.moved
            .iter()
            .map(|&(from, _)| (from, Cell::single(BlockId::AIR)))
            .collect()
    }

    /// The cells they come to, one to `toward`, and what each then holds.
    fn arrivals(&self, toward: Face) -> impl Iterator<Item = (BlockPos, Cell)> + '_ {
        self.moved
            .iter()
            .map(move |&(from, cell)| (toward.neighbor(from), cell))
    }
}

/// Why nothing goes.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Stop {
    /// This chunk is not loaded; the blocks found before it.
    Unknown(ChunkPos, usize),
    /// One of these has to change first.
    Cells(BTreeSet<BlockPos>, Stopping),
}

/// How a cell is come to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    /// It is where a block goes: it goes too, breaks, or stops them all.
    Ahead,
    /// The block of this cell sticks, and it is beside it.
    Beside(BlockPos),
    /// It holds another part of a block that goes.
    Part,
}

/// The cell `cells` from `pos` on the side `toward`.
fn along(pos: BlockPos, toward: Face, cells: u8) -> BlockPos {
    let [x, y, z] = toward.offset().map(|one| one * i32::from(cells));
    BlockPos::new(
        pos.x.saturating_add(x),
        pos.y.saturating_add(y),
        pos.z.saturating_add(z),
    )
}

impl PushRules {
    /// The rules of `content` on `registry`'s ids. A type the registry lacks has none, and a block
    /// it lacks is not held out.
    #[must_use]
    pub fn new(content: &Pushes, registry: &BlockRegistry) -> Self {
        let mut index: BTreeMap<BlockType, (u16, &PusherRule)> = BTreeMap::new();
        let mut pushers = Vec::new();
        for (name, rule) in &content.pushers {
            let (Some(block), Ok(at)) = (registry.type_of(name), u16::try_from(pushers.len()))
            else {
                continue;
            };
            let named = |name: &Option<String>| registry.type_of(name.as_deref()?);
            index.insert(block, (at, rule));
            pushers.push(Pusher {
                strength: rule.strength.into(),
                pulls: rule.pulls,
                head: named(&rule.head),
                shaft: named(&rule.shaft),
                reach: rule.states.iter().map(|one| one.wanted).max().unwrap_or(0),
                delay: match rule.delay_ms {
                    0 => 0,
                    delay => ticks(delay),
                },
                step: ticks(rule.step_ms),
            });
        }
        if pushers.is_empty() {
            return Self::default();
        }
        let mover = |id: BlockId| {
            let block = registry.block_type(id)?;
            let &(pusher, rule) = index.get(&block)?;
            let state = rule.states.get(usize::from(registry.state_index(id)?))?;
            let next = match state.extended.cmp(&state.wanted) {
                std::cmp::Ordering::Less => Some(state.extended + 1),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(state.extended - 1),
            };
            let property = registry.property_id(block, game_content::blocks::EXTENDED)?;
            Some(Mover {
                pusher,
                extended: state.extended,
                wanted: state.wanted,
                toward: state.toward,
                // The values are the numbers from 0, in order.
                next: next.and_then(|next| registry.with_property(id, property, next.into())),
            })
        };
        let movers: Vec<Option<Mover>> = registry.ids().map(mover).collect();
        // Its mover alone moves what is held out.
        let held: BTreeSet<BlockType> = pushers
            .iter()
            .flat_map(|pusher| [pusher.head, pusher.shaft])
            .flatten()
            .collect();
        let mut sticks: Vec<Stuck> = Vec::new();
        let types = |names: &[String]| -> BTreeSet<BlockType> {
            let blocks = names.iter().flat_map(|name| content.tags.blocks(name));
            blocks.filter_map(|block| registry.type_of(block)).collect()
        };
        let takes = registry
            .ids()
            .zip(&movers)
            .map(|(id, mover)| {
                let block = registry.block_type(id);
                // Out, it is held by what it holds out.
                if mover.is_some_and(|mover| mover.extended > 0)
                    || block.is_some_and(|block| held.contains(&block))
                {
                    return Takes::alone(PushReaction::Stays);
                }
                declared(content, registry, id).map_or_else(
                    || Takes::alone(ordinary(registry, id)),
                    |pushed| Takes {
                        reaction: pushed.reaction,
                        weight: pushed.weight,
                        sticks: stuck(registry, id, &pushed.sticks, types)
                            .and_then(|stuck| interned(&mut sticks, stuck)),
                    },
                )
            })
            .collect();
        Self {
            movers,
            pushers,
            takes,
            sticks,
        }
    }

    /// Whether nothing pushes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pushers.is_empty()
    }

    /// The mover `cell` holds, and its type's rule.
    fn mover(&self, cell: Cell) -> Option<(Mover, Pusher)> {
        let mover = self.movers.get(usize::from(cell.first.0)).copied()??;
        let pusher = self.pushers.get(usize::from(mover.pusher)).copied()?;
        (!cell.is_mixed()).then_some((mover, pusher))
    }

    /// Whether `cell` holds a block that pushes.
    fn pushes(&self, cell: Cell) -> bool {
        self.mover(cell).is_some()
    }

    /// Whether `cell` holds a block that pushes and is not where it wants to be.
    #[must_use]
    pub fn owes(&self, cell: Cell) -> bool {
        self.mover(cell)
            .is_some_and(|(mover, _)| mover.next.is_some())
    }

    /// How what `cell` holds takes a push; `None` when it holds nothing. Two parts go as one, and
    /// stick to nothing: one that breaks goes along with one that does not.
    fn takes(&self, cell: Cell) -> Option<Takes> {
        let of = |id: BlockId| {
            self.takes
                .get(usize::from(id.0))
                .copied()
                .unwrap_or(Takes::alone(PushReaction::Stays))
        };
        if cell.first == BlockId::AIR {
            return None;
        }
        let first = of(cell.first);
        if !cell.is_mixed() {
            return Some(first);
        }
        let second = of(cell.second);
        let both = [first.reaction, second.reaction];
        let reaction = if both.contains(&PushReaction::Stays) {
            PushReaction::Stays
        } else if both == [PushReaction::Breaks; 2] {
            PushReaction::Breaks
        } else if both.contains(&PushReaction::Pushed) {
            PushReaction::Pushed
        } else {
            PushReaction::Moves
        };
        Some(Takes {
            reaction,
            weight: first.weight.saturating_add(second.weight),
            sticks: None,
        })
    }

    /// Whether the block of `from` takes the one of `to`, beside it, along: it sticks to it, and
    /// `to`, when it sticks too, sticks to it.
    fn holds(&self, registry: &BlockRegistry, from: Cell, to: Cell) -> bool {
        let stuck = |cell: Cell| {
            let sticks = self.takes(cell)?.sticks?;
            self.sticks.get(usize::from(sticks))
        };
        let to_type = registry.block_type(to.first);
        stuck(from).is_some_and(|stuck| stuck.takes(to_type))
            && stuck(to).is_none_or(|stuck| stuck.takes(registry.block_type(from.first)))
    }

    /// What becomes of the block at `pos` (module doc), in a land that ends at `edge`. `waited`: its delay is over. `read`: a
    /// cell, `None` when not loaded; `obstruct`: whether a player would be in what those cells are
    /// to hold. Cells read: for each unit of its strength at most those around one block and
    /// its other parts, and a few of its own.
    pub(crate) fn judge(
        &self,
        registry: &BlockRegistry,
        (pos, edge): (BlockPos, LandEdge),
        waited: bool,
        read: impl Fn(BlockPos) -> Option<Cell>,
        obstruct: impl Fn(&[(BlockPos, Cell)]) -> bool,
    ) -> Judged {
        let Some((mover, pusher)) = read(pos).and_then(|cell| self.mover(cell)) else {
            return Judged::Rests;
        };
        let Some(next) = mover.next else {
            return Judged::Rests;
        };
        // From one of its ends, its delay first.
        let at_end = mover.extended == 0 || mover.extended == pusher.reach;
        if at_end && !waited && pusher.delay > 0 {
            return Judged::Waits(pusher.delay);
        }
        let step = Step {
            rules: self,
            registry,
            pos,
            edge,
            mover,
            pusher,
            next,
        };
        if mover.wanted > mover.extended {
            step.out(&read, &obstruct)
        } else {
            step.back(&read, &obstruct)
        }
    }

    /// Adds to `scan` the movers of a chunk that enters the world which are not where they want to
    /// be: a stop, a full budget or a neighbour not loaded kept them there. Off the tick; a chunk
    /// whose palette holds none costs no cell read.
    pub(crate) fn scan(
        &self,
        blocks: &ChunkStorage,
        parts: Option<&ChunkStorage>,
        scan: &mut SupportScan,
    ) {
        if self.is_empty() || !blocks.may_hold(|id| self.owes(Cell::single(id))) {
            return;
        }
        let owing = LocalPos::all().filter(|&at| {
            self.owes(Cell {
                first: blocks.get(at),
                second: parts.map_or(BlockId::AIR, |parts| parts.get(at)),
            })
        });
        scan.unsupported.extend(owing);
    }
}

/// How the state `id` says it takes a push (its `push`), if it does.
fn declared<'a>(content: &'a Pushes, registry: &BlockRegistry, id: BlockId) -> Option<&'a Pushed> {
    let states = content
        .pushed
        .get(registry.type_name(registry.block_type(id)?)?)?;
    states.get(usize::from(registry.state_index(id)?))?.as_ref()
}

/// How a block that does not say takes a push.
fn ordinary(registry: &BlockRegistry, id: BlockId) -> PushReaction {
    if registry.is(id, BlockFlags::REPLACEABLE) {
        PushReaction::Breaks
    } else if registry.is(id, BlockFlags::BREAKABLE) {
        PushReaction::Moves
    } else {
        PushReaction::Stays
    }
}

/// What the state `id` takes along when its file says `sticks`, whose names stand for `types`;
/// `None`: nothing.
fn stuck(
    registry: &BlockRegistry,
    id: BlockId,
    sticks: &Sticks,
    types: impl Fn(&[String]) -> BTreeSet<BlockType>,
) -> Option<Stuck> {
    match sticks {
        Sticks::None => None,
        Sticks::All => Some(Stuck::All),
        Sticks::Same => Some(Stuck::Only(registry.block_type(id).into_iter().collect())),
        Sticks::Only(names) => Some(Stuck::Only(types(names))),
        Sticks::But(names) => Some(Stuck::But(types(names))),
    }
}

/// The index of `stuck` in `table`, added when it is not there yet.
fn interned(table: &mut Vec<Stuck>, stuck: Stuck) -> Option<u16> {
    let at = table.iter().position(|known| *known == stuck);
    let at = at.unwrap_or_else(|| {
        table.push(stuck);
        table.len() - 1
    });
    u16::try_from(at).ok()
}

/// What a step does of the mover's head.
struct Went {
    /// The cell it leaves; `None` when it has none, or what was there is no longer its own.
    head: Option<BlockPos>,
    /// What comes out of the mover's own cell; air for nothing.
    out: BlockId,
}

/// A step asked about.
struct Step<'a> {
    rules: &'a PushRules,
    registry: &'a BlockRegistry,
    pos: BlockPos,
    /// Where its land ends: nothing is pushed past it.
    edge: LandEdge,
    mover: Mover,
    pusher: Pusher,
    /// The mover once it is made.
    next: BlockId,
}

impl Step<'_> {
    /// The cell `cells` before the mover.
    fn at(&self, cells: u8) -> BlockPos {
        along(self.pos, self.mover.toward, cells)
    }

    /// Whether `at` is one of the cells what the mover holds out takes.
    fn is_held_out(&self, at: BlockPos) -> bool {
        (1..=self.mover.extended).any(|cells| self.at(cells) == at)
    }

    /// Whether `cell` holds the block `held` of the mover's.
    fn holds(&self, cell: Option<Cell>, held: Option<BlockType>) -> bool {
        held.is_some()
            && cell.is_some_and(|cell| {
                !cell.is_mixed() && self.registry.block_type(cell.first) == held
            })
    }

    /// The state of `held` the mover holds out: turned as it is.
    fn held(&self, held: Option<BlockType>) -> Cell {
        let state = held.and_then(|held| self.registry.like(self.next, held));
        Cell::single(state.unwrap_or(BlockId::AIR))
    }

    /// One cell further out.
    fn out(
        &self,
        read: &impl Fn(BlockPos) -> Option<Cell>,
        obstruct: &impl Fn(&[(BlockPos, Cell)]) -> bool,
    ) -> Judged {
        let toward = self.mover.toward;
        let end = self.at(self.mover.extended.saturating_add(1));
        let gathered = match self.gather(end, toward, None, read) {
            Ok(gathered) => gathered,
            Err(Stop::Unknown(chunk, cost)) => return Judged::Unknown(chunk, cost),
            Err(Stop::Cells(cells, by)) => return Judged::Stopped(cells, by),
        };
        let mut writes = gathered.left();
        writes.extend(gathered.arrivals(toward));
        let head = self.held(self.pusher.head);
        let mut went = Went {
            head: None,
            out: BlockId::AIR,
        };
        // Where its head was, what holds it out now; unless something took it.
        let last = self.at(self.mover.extended);
        if self.mover.extended == 0 {
            if self.pusher.head.is_some() {
                went.head = Some(self.pos);
                went.out = head.first;
            }
        } else if self.holds(read(last), self.pusher.head) {
            writes.insert(last, self.held(self.pusher.shaft));
            went.head = Some(last);
        }
        writes.insert(end, head);
        self.made(writes, went, toward, &gathered, 0, obstruct)
    }

    /// One cell back, with the block before its head when it pulls and that one can come.
    fn back(
        &self,
        read: &impl Fn(BlockPos) -> Option<Cell>,
        obstruct: &impl Fn(&[(BlockPos, Cell)]) -> bool,
    ) -> Judged {
        let toward = self.mover.toward.opposite();
        let end = self.at(self.mover.extended);
        let before = self.at(self.mover.extended.saturating_sub(1));
        // What it holds out is known before it comes back: it would be left there else.
        for at in [end, before] {
            if self.edge.holds(at) && read(at).is_none() {
                return Judged::Unknown(at.chunk(), 1);
            }
        }
        let own = self.holds(read(end), self.pusher.head);
        let mut gathered = Gathered::default();
        let mut left_there = 0;
        let mut without = None;
        if self.pusher.pulls {
            let beyond = self.at(self.mover.extended.saturating_add(1));
            let comes = match self.edge.holds(beyond).then(|| read(beyond)) {
                None => false,
                Some(None) => return Judged::Unknown(beyond.chunk(), 1),
                Some(Some(cell)) => self
                    .rules
                    .takes(cell)
                    .is_some_and(|takes| takes.reaction == PushReaction::Moves),
            };
            if comes {
                match self.gather(beyond, toward, own.then_some(end), read) {
                    Err(Stop::Unknown(chunk, cost)) => return Judged::Unknown(chunk, cost),
                    // It comes back without what it cannot pull.
                    Err(Stop::Cells(cells, by)) => {
                        left_there = cells.len();
                        without = Some(by);
                    }
                    Ok(found) => {
                        let come: Vec<(BlockPos, Cell)> = found.arrivals(toward).collect();
                        if obstruct(&come) {
                            left_there = come.len();
                            let why = StoppedBy::Body;
                            without = Some(Stopping { at: beyond, why });
                        } else {
                            gathered = found;
                        }
                    }
                }
            }
        }
        let mut writes = BTreeMap::new();
        if own {
            writes.insert(end, Cell::single(BlockId::AIR));
        }
        writes.extend(gathered.left());
        writes.extend(gathered.arrivals(toward));
        // Its head takes the place of what held it out; unless something else is there.
        let mut comes_in = self.mover.extended == 1;
        if self.mover.extended > 1
            && self.pusher.head.is_some()
            && !writes.contains_key(&before)
            && (self.holds(read(before), self.pusher.shaft)
                || read(before).is_some_and(|cell| self.rules.takes(cell).is_none()))
        {
            writes.insert(before, self.held(self.pusher.head));
            comes_in = true;
        }
        let went = Went {
            head: (own && comes_in).then_some(end),
            out: BlockId::AIR,
        };
        let mut judged = self.made(writes, went, toward, &gathered, left_there, obstruct);
        if let Judged::Steps(plan) = &mut judged {
            plan.without = without;
        }
        judged
    }

    /// The step that makes `writes`, and the mover's own; unless a player would be in one.
    /// `left_there`: the blocks looked at that do not come.
    fn made(
        &self,
        mut writes: BTreeMap<BlockPos, Cell>,
        went: Went,
        toward: Face,
        gathered: &Gathered,
        left_there: usize,
        obstruct: &impl Fn(&[(BlockPos, Cell)]) -> bool,
    ) -> Judged {
        writes.insert(self.pos, Cell::single(self.next));
        let writes: Vec<(BlockPos, Cell)> = writes.into_iter().collect();
        let cost = writes.len().saturating_add(left_there);
        if obstruct(&writes) {
            return Judged::Body(cost);
        }
        Judged::Steps(Plan {
            writes,
            left: gathered
                .moved
                .iter()
                .map(|&(from, _)| from)
                .chain(went.head)
                .collect(),
            out: went.out,
            toward,
            moved: gathered.moved.len(),
            broken: gathered.broken.clone(),
            ticks: self.pusher.step,
            cost,
            without: None,
        })
    }

    /// The blocks that go one cell to `toward` when the one at `first`, if any, does (module doc).
    /// `open`: a cell the mover leaves, so free whatever it holds.
    fn gather(
        &self,
        first: BlockPos,
        toward: Face,
        open: Option<BlockPos>,
        read: &impl Fn(BlockPos) -> Option<Cell>,
    ) -> Result<Gathered, Stop> {
        let mut gathered = Gathered::default();
        let mut known: BTreeSet<BlockPos> = BTreeSet::new();
        let mut broken: BTreeMap<BlockPos, Cell> = BTreeMap::new();
        let mut weight: u32 = 0;
        let mut ways = std::collections::VecDeque::from([(first, Way::Ahead)]);
        while let Some((at, way)) = ways.pop_front() {
            if known.contains(&at) || open == Some(at) {
                continue;
            }
            // What stops them: that cell, or one of those that would go.
            let stop = |why: StoppedBy| {
                let mut cells = known.clone();
                cells.insert(at);
                Stop::Cells(cells, Stopping { at, why })
            };
            if at == self.pos || !self.edge.holds(at) {
                let why = if at == self.pos {
                    StoppedBy::Mover
                } else {
                    StoppedBy::Edge
                };
                match way {
                    Way::Ahead | Way::Part => return Err(stop(why)),
                    Way::Beside(_) => continue,
                }
            }
            let Some(cell) = read(at) else {
                return Err(Stop::Unknown(at.chunk(), known.len().saturating_add(1)));
            };
            let Some(takes) = self.rules.takes(cell) else {
                continue;
            };
            // Whatever took the place of what the mover holds out stays there, as that would: the
            // mover writes these cells itself.
            if self.is_held_out(at) {
                match way {
                    Way::Ahead | Way::Part => return Err(stop(StoppedBy::HeldOut)),
                    Way::Beside(_) => continue,
                }
            }
            let goes = match (way, takes.reaction) {
                (Way::Ahead | Way::Part, PushReaction::Stays) => {
                    return Err(stop(StoppedBy::Stays));
                }
                (Way::Ahead, PushReaction::Breaks) => {
                    broken.insert(at, cell);
                    false
                }
                (Way::Ahead, PushReaction::Moves | PushReaction::Pushed) | (Way::Part, _) => true,
                (Way::Beside(from), PushReaction::Moves) => {
                    read(from).is_some_and(|from| self.rules.holds(self.registry, from, cell))
                }
                (Way::Beside(_), _) => false,
            };
            if !goes {
                continue;
            }
            weight = weight.saturating_add(takes.weight.into());
            if weight > self.pusher.strength {
                return Err(stop(StoppedBy::Weight));
            }
            known.insert(at);
            broken.remove(&at);
            gathered.moved.push((at, cell));
            ways.push_back((toward.neighbor(at), Way::Ahead));
            if !cell.is_mixed() {
                for (part, id) in self.registry.other_parts(cell.first, at) {
                    // One that is missing is on its way out, and takes the others with it.
                    let stands =
                        read(part).is_none_or(|there| self.registry.canonical(there.first) == id);
                    if stands {
                        ways.push_back((part, Way::Part));
                    }
                }
            }
            if takes.sticks.is_some() {
                let beside = Face::ALL.map(|face| (face.neighbor(at), Way::Beside(at)));
                ways.extend(beside);
            }
        }
        gathered.broken = broken.into_iter().collect();
        Ok(gathered)
    }
}

#[cfg(test)]
mod tests;
