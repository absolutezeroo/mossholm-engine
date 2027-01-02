//! The stacks that lie in the world (ADR 0091): where each is, how it moves, when it goes, and which cells to
//! look in for one. The stacks themselves are changed by `inventory::ItemSystem` alone (INV-23), which says here
//! what became of each.
//!
//! The chunks that hold some are known from the opening of the world: those of any other are known to be none
//! without asking. A chunk that has some is [`Lying::ready`] once they were read; nothing is put there before.
//!
//! One at rest is in no list that is walked (INV-30): only those that move are stepped (`motion`), and a change
//! of a cell near one, or of a field that reaches it (`fields`), wakes it. Clients are told in `tell`. This
//! module never names `inventory`, which names it.

mod fields;
mod motion;
mod rules;
mod tell;
#[cfg(test)]
pub(crate) mod tests;

use crate::realm::{MainState as _, Numbers, begins_beside_main};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_persistence::LyingPlace;
use game_protocol::{ItemId, LyingEnd, LyingEvent, LyingId, LyingStack, PlayerId, Points};
use game_sim::{LyingBody, TICK_HZ};
use game_voxel::{BlockPos, ChunkPos, ItemTypeId, SubBlockPos, motion::Field};

use crate::schedule::{ServerSet, Step};
use crate::streaming::ChunkStream;
pub(crate) use motion::{Crossing, step};
pub(crate) use rules::{LyingRules, Taking};
pub(crate) use tell::tell_lying;

/// Default and range of `lying_per_chunk`.
pub(crate) const DEFAULT_LYING_PER_CHUNK: u32 = 256;
pub(crate) const LYING_PER_CHUNK_RANGE: RangeInclusive<u32> = 16..=4096;
/// Default and range of `lying_moved_per_tick`.
pub(crate) const DEFAULT_LYING_MOVED_PER_TICK: u32 = 512;
pub(crate) const LYING_MOVED_PER_TICK_RANGE: RangeInclusive<u32> = 16..=16_384;
/// Default and range of `lying_told_radius`.
pub(crate) const DEFAULT_LYING_TOLD_RADIUS: u32 = 4;
pub(crate) const LYING_TOLD_RADIUS_RANGE: RangeInclusive<u32> = 1..=16;
/// Default and range of `lying_lifetime_s`, 0 being for ever.
pub(crate) const DEFAULT_LYING_LIFETIME_S: u32 = 300;
pub(crate) const LYING_LIFETIME_S_RANGE: RangeInclusive<u32> = 0..=86_400;
/// Default of `death_drop_lifetime_s`, whose range is the same.
pub(crate) const DEFAULT_DEATH_DROP_LIFETIME_S: u32 = 1800;

/// Past this many changed cells near stacks in one tick, every stack of their chunks wakes instead of those
/// beside each.
const MOST_LOOKED_AROUND: usize = 256;

/// The limits of the stacks that lie in the world (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct LyingLimits {
    /// How many lie in one chunk at most.
    pub per_chunk: usize,
    /// How many are moved in one tick at most: the others wait their turn.
    pub moved_per_tick: usize,
    /// How far from its player a client is told of them, in chunks.
    pub told_radius: i32,
    /// The ticks one lies before it goes; `None`: it stays.
    pub lifetime: Option<u64>,
    /// The same for what a dead player leaves.
    pub death_lifetime: Option<u64>,
}

impl Default for LyingLimits {
    fn default() -> Self {
        Self::of(
            DEFAULT_LYING_PER_CHUNK,
            DEFAULT_LYING_MOVED_PER_TICK,
            DEFAULT_LYING_TOLD_RADIUS,
            (DEFAULT_LYING_LIFETIME_S, DEFAULT_DEATH_DROP_LIFETIME_S),
        )
    }
}

impl LyingLimits {
    pub(crate) fn of(
        per_chunk: u32,
        moved_per_tick: u32,
        told_radius: u32,
        (lifetime_s, death_lifetime_s): (u32, u32),
    ) -> Self {
        let ticks = |s: u32| (s > 0).then(|| u64::from(s) * u64::from(TICK_HZ));
        Self {
            per_chunk: per_chunk as usize,
            moved_per_tick: moved_per_tick as usize,
            told_radius: i32::try_from(told_radius).unwrap_or(i32::MAX),
            lifetime: ticks(lifetime_s),
            death_lifetime: ticks(death_lifetime_s),
        }
    }
}

/// A place among the stacks of a chunk: what `ItemOwner::Lying` and its slot name.
pub(crate) type LyingSlot = (ChunkPos, u16);

/// From when anybody may pick a stack up, and who threw it with when they may: what a [`Lies`] says of it.
pub(crate) type Waits = (u64, Option<(PlayerId, u64)>);

/// What a stack that lies came from. Kept in memory alone, and only while it is sure: scripts count on it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum LyingSource {
    /// A block that went gave it.
    Block,
    /// A creature that died left it.
    Creature,
    /// A player threw it.
    Player,
    /// It was in a container that went.
    Container,
    /// A script made it, or took it out of an inventory.
    Script,
}

impl LyingSource {
    /// As scripts read it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Creature => "creature",
            Self::Player => "player",
            Self::Container => "container",
            Self::Script => "script",
        }
    }
}

/// Whether blocks that gather pick a stack up: players do whatever it says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Gathered {
    /// What the file of its item says.
    pub item: bool,
    /// What a script said of this one, which is saved with it: stronger.
    pub said: Option<bool>,
}

impl Gathered {
    pub fn is_so(self) -> bool {
        self.said.unwrap_or(self.item)
    }
}

/// Of an item whose pack says nothing.
impl Default for Gathered {
    fn default() -> Self {
        Self {
            item: true,
            said: None,
        }
    }
}

/// One stack that lies somewhere. Times are of the `WorldClock`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Lies {
    pub at: LyingSlot,
    pub item: ItemId,
    pub body: LyingBody,
    /// `None` for a type the content no longer has: no client is told of it.
    pub kind: Option<ItemTypeId>,
    pub count: NonZeroU16,
    /// When it goes by itself, if ever.
    pub until: Option<u64>,
    /// From when anybody may pick it up.
    pub taken_from: u64,
    /// Who threw it, and from when they may pick it up again.
    pub thrower: Option<(PlayerId, u64)>,
    /// `None`: nothing sure is known of it.
    pub source: Option<LyingSource>,
    /// How far around the box of a player they pick it up, in units; half as much above and below.
    pub within: i32,
    /// What it is stuck in, if it is (ADR 0106). Not saved.
    pub stuck: Option<Stuck>,
    /// Whether something improves it (ADR 0107), for how it is drawn: what it carries never changes while it lies.
    pub improved: bool,
    pub gathered: Gathered,
}

/// What a stack that flew is stuck in: it stays while that block stops anything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Stuck {
    pub cell: BlockPos,
    /// The way it points.
    pub points: Points,
}

impl Lies {
    /// What the world keeps of where it lies, at `now`.
    pub fn place(&self, now: u64) -> LyingPlace {
        LyingPlace {
            at: self.body.at,
            left: self.left(now),
            gathered: self.gathered.said,
        }
    }

    /// The ticks it still lies there at `now`, if it goes by itself.
    pub fn left(&self, now: u64) -> Option<u64> {
        self.until.map(|until| until.saturating_sub(now))
    }

    /// Whether `player` may pick it up at `now`.
    pub fn may_be_taken_by(&self, player: PlayerId, now: u64) -> bool {
        let own = self
            .thrower
            .is_none_or(|(thrower, from)| thrower != player || from <= now);
        self.taken_from <= now && own
    }

    /// The waits of the two once they are one, at `now`: the later of each, so that nobody has back sooner what they
    /// throw onto another. `None` when two players still wait for what they threw: one stack remembers one of them.
    pub fn waits_with(&self, other: &Self, now: u64) -> Option<Waits> {
        let waiting = |lies: &Self| lies.thrower.filter(|&(_, from)| from > now);
        let thrower = match (waiting(self), waiting(other)) {
            (Some((one, _)), Some((other, _))) if one != other => return None,
            (Some((one, from)), Some((_, until))) => Some((one, from.max(until))),
            (one, other) => one.or(other),
        };
        Some((self.taken_from.max(other.taken_from), thrower))
    }
}

/// What happened to one in this tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Happened {
    /// In this chunk, as clients are told.
    In(ChunkPos, LyingEvent),
    /// It went from one chunk into another.
    Crossed {
        from: ChunkPos,
        to: ChunkPos,
        stack: LyingStack,
    },
}

/// Every stack that lies in a loaded chunk, and the lists it is found by.
#[derive(Component, Default, Debug)]
pub struct Lying {
    stacks: BTreeMap<LyingId, Lies>,
    chunks: BTreeMap<ChunkPos, BTreeMap<u16, LyingId>>,
    /// The stacks that fly, by the place that is theirs in the chunk they left (ADR 0106): nothing finds them there.
    flying: BTreeMap<LyingSlot, ItemId>,
    /// By the cell of each one's middle.
    cells: BTreeSet<(BlockPos, LyingId)>,
    /// Those that move; `true` once clients were told that they do.
    moving: BTreeMap<LyingId, bool>,
    /// Those that would move, in the chunks no client holds: likewise, by chunk.
    parked: BTreeMap<ChunkPos, BTreeMap<LyingId, bool>>,
    /// The last of those chunks looked at: the next tick goes on after it.
    looked: Option<ChunkPos>,
    /// By a chunk that did not take them, those that rest at its edge: stepped again once it may. One that
    /// went since may be named still.
    refused: BTreeMap<ChunkPos, BTreeSet<LyingId>>,
    /// The last one stepped: the next tick goes on after it.
    stepped: Option<LyingId>,
    /// Those that go by themselves, the first first.
    ends: BTreeSet<(u64, LyingId)>,
    /// Counted with those of the other realms.
    numbers: Numbers,
    /// Since clients were last told.
    happened: Vec<Happened>,
    /// Those that came since then.
    came: BTreeSet<LyingId>,
    /// The chunks whose stacks are in the world database and not here.
    stored: BTreeSet<ChunkPos>,
    /// Those of them that are loaded: their stacks are to be read.
    wanted: BTreeSet<ChunkPos>,
    /// The chunks with stacks that left the memory since [`Self::take_left`].
    left: Vec<ChunkPos>,
    /// The fields of each chunk (ADR 0093) as the stacks around them last felt them. Never an empty entry.
    fields: BTreeMap<ChunkPos, Vec<(BlockPos, Field)>>,
    /// The chunks that came or went since then, whose fields are to be looked at.
    came_or_went: BTreeSet<ChunkPos>,
    /// Whether the operator was told of a chunk with too many of them.
    crowded: bool,
    /// What stirred since each [`Self::take_stirred`]; nothing for a watcher whose blocks watch nowhere.
    stirred: BTreeMap<Watcher, Stirred>,
}

/// The kinds of blocks that watch what lies around them, each told of it in its own time.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Watcher {
    /// Those that count it.
    Counting,
    /// Those that pick it up (ADR 0095).
    Gathering,
}

/// What a watcher has to know of: the cells where a stack came, went or is another number of items, and the
/// chunks whose stacks were read.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Stirred {
    cells: BTreeSet<BlockPos>,
    chunks: BTreeSet<ChunkPos>,
}

/// What lies in a box ([`Lying::count`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Found {
    pub stacks: u32,
    /// All that these stacks hold.
    pub items: u32,
    /// Whether the stacks of every chunk of the box are known here.
    pub known: bool,
}

impl Lying {
    /// Of the main realm, whose stacks lie in the chunks `stored`, none of them read yet.
    pub fn stored_in(stored: impl IntoIterator<Item = ChunkPos>) -> Self {
        let mut lying = Self::default();
        lying.stored(stored);
        lying
    }

    /// These, none yet, are of a realm whose stacks lie in the chunks `stored`: as [`Self::stored_in`], but for the numbers, which
    /// are counted for all the realms and went on since.
    pub(crate) fn stored(&mut self, stored: impl IntoIterator<Item = ChunkPos>) {
        self.stored = stored.into_iter().collect();
    }

    /// `chunk` is in the world from now on: its stacks, if it has some, are to be read.
    pub(crate) fn arrived(&mut self, chunk: ChunkPos) {
        self.came_or_went.insert(chunk);
        if self.stored.contains(&chunk) {
            self.wanted.insert(chunk);
        }
    }

    /// The loaded chunks whose stacks are to be read.
    pub(crate) fn wanted(&self) -> &BTreeSet<ChunkPos> {
        &self.wanted
    }

    /// The stacks of `chunk` were read: they are put next.
    pub(crate) fn read(&mut self, chunk: ChunkPos) {
        self.stored.remove(&chunk);
        self.wanted.remove(&chunk);
        self.wake_refused(chunk);
        for stirred in self.stirred.values_mut() {
            stirred.chunks.insert(chunk);
        }
    }

    /// The stacks of `chunk` cannot be read: they stay where they are, and nothing is put beside them.
    pub(crate) fn unreadable(&mut self, chunk: ChunkPos) {
        self.wanted.remove(&chunk);
    }

    /// Whether what lies in `chunk`, a loaded one, is known here.
    pub(crate) fn ready(&self, chunk: ChunkPos) -> bool {
        !self.stored.contains(&chunk)
    }

    /// The chunks with stacks that left the memory since the last call.
    pub(crate) fn take_left(&mut self) -> Vec<ChunkPos> {
        std::mem::take(&mut self.left)
    }

    pub(crate) fn get(&self, id: LyingId) -> Option<&Lies> {
        self.stacks.get(&id)
    }

    /// How many lie in the loaded chunks, and how many of them move: more than
    /// [`LyingLimits::moved_per_tick`] take turns.
    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.stacks.len(), self.moving.len())
    }

    /// Whether it rests.
    pub(crate) fn is_still(&self, id: LyingId) -> bool {
        !self.moving.contains_key(&id) && !self.is_parked(id)
    }

    fn is_parked(&self, id: LyingId) -> bool {
        let chunk = self.stacks.get(&id).map(|lies| lies.at.0);
        chunk
            .and_then(|chunk| self.parked.get(&chunk))
            .is_some_and(|parked| parked.contains_key(&id))
    }

    /// How many lie in `chunk`.
    #[cfg(test)]
    pub(crate) fn len_in(&self, chunk: ChunkPos) -> usize {
        self.chunks.get(&chunk).map_or(0, BTreeMap::len)
    }

    /// Those of `chunk`, by slot.
    pub(crate) fn in_chunk(&self, chunk: ChunkPos) -> impl Iterator<Item = (u16, LyingId)> + '_ {
        let slots = self.chunks.get(&chunk).into_iter().flatten();
        slots.map(|(&slot, &id)| (slot, id))
    }

    /// The first slot of `chunk` where nothing lies, among `most`; `None` too while its stacks are not known,
    /// and once this run has no number left for another.
    pub(crate) fn free_slot(&self, chunk: ChunkPos, most: usize) -> Option<u16> {
        if !self.ready(chunk) || self.numbers.are_spent() {
            return None;
        }
        let most = u16::try_from(most).unwrap_or(u16::MAX);
        let taken = self.chunks.get(&chunk);
        (0..most).find(|&slot| {
            taken.is_none_or(|taken| !taken.contains_key(&slot))
                && !self.flying.contains_key(&(chunk, slot))
        })
    }

    /// The stack `item` that an operation has just put in `at` flies: it lies nowhere until [`Self::landed`].
    pub(crate) fn flies(&mut self, at: LyingSlot, item: ItemId) {
        self.flying.insert(at, item);
    }

    /// Whether `item` still flies from `at`: its chunk stayed.
    pub(crate) fn is_flying(&self, at: LyingSlot, item: ItemId) -> bool {
        self.flying.get(&at) == Some(&item)
    }

    /// What flew from `at` does no more.
    pub(crate) fn landed(&mut self, at: LyingSlot) {
        self.flying.remove(&at);
        self.wake_refused(at.0);
    }

    /// `lies` is there from now on, thrown or given in this tick when `comes`, else as it was left. `None`,
    /// and nothing done, when its slot is taken or this run has no number left.
    pub(crate) fn put(&mut self, lies: Lies, comes: bool) -> Option<LyingId> {
        let (chunk, slot) = lies.at;
        let slots = self.chunks.entry(chunk).or_default();
        if slots.contains_key(&slot) {
            return None;
        }
        let id = LyingId(self.numbers.give()?);
        slots.insert(slot, id);
        self.cells.insert((lies.body.cell(), id));
        self.stir(lies.body.cell());
        self.ends.extend(lies.until.map(|until| (until, id)));
        self.stacks.insert(id, lies);
        // One that was left still is said to move once it does.
        self.moving.insert(id, comes);
        if let Some(stack) = told(id, &lies) {
            let event = if comes {
                self.came.insert(id);
                LyingEvent::Came(stack)
            } else {
                LyingEvent::Here(stack)
            };
            self.happened.push(Happened::In(chunk, event));
        }
        Some(id)
    }

    /// It is there no more.
    pub(crate) fn remove(&mut self, id: LyingId, why: LyingEnd) -> Option<Lies> {
        let lies = self.forget(id)?;
        self.happens(&lies, LyingEvent::Gone { id, why });
        Some(lies)
    }

    /// Somebody whose middle is at `to` took all of it but `left`.
    pub(crate) fn take(&mut self, id: LyingId, to: SubBlockPos, left: u16) {
        let lies = match NonZeroU16::new(left) {
            Some(count) => self.stacks.get_mut(&id).map(|lies| {
                lies.count = count;
                *lies
            }),
            None => self.forget(id),
        };
        if let Some(lies) = lies {
            self.stir(lies.body.cell());
            self.happens(&lies, LyingEvent::Taken { id, to, left });
        }
    }

    /// Nothing sure is known any more of where it came from.
    pub(crate) fn forget_source(&mut self, id: LyingId) {
        if let Some(lies) = self.stacks.get_mut(&id) {
            lies.source = None;
        }
    }

    /// Blocks that gather pick it up, or not, from now on: those that watch where it lies look again.
    pub(crate) fn say_gathered(&mut self, id: LyingId, gathered: bool) -> Option<&Lies> {
        let lies = self.stacks.get_mut(&id)?;
        lies.gathered.said = Some(gathered);
        let cell = lies.body.cell();
        self.stir(cell);
        self.stacks.get(&id)
    }

    /// Another, which came from `source`, joined it: it is `count` items, goes no sooner than `until`, and is
    /// picked up as `waits` says ([`Lies::waits_with`]). It has a source still only when both had the same.
    pub(crate) fn join(
        &mut self,
        id: LyingId,
        count: NonZeroU16,
        (until, waits, source): (Option<u64>, Waits, Option<LyingSource>),
    ) {
        let Some(lies) = self.stacks.get_mut(&id) else {
            return;
        };
        lies.source = lies.source.filter(|_| lies.source == source);
        if let Some(end) = lies.until {
            self.ends.remove(&(end, id));
        }
        lies.until = match (lies.until, until) {
            (Some(one), Some(other)) => Some(one.max(other)),
            // Either never goes.
            _ => None,
        };
        self.ends.extend(lies.until.map(|until| (until, id)));
        lies.count = count;
        (lies.taken_from, lies.thrower) = waits;
        let lies = *lies;
        self.stir(lies.body.cell());
        self.happens(&lies, LyingEvent::Count { id, count });
    }

    /// It went over the edge of its chunk, as `crossing` says, into the slot `slot` of the other one.
    pub(crate) fn cross(&mut self, crossing: Crossing, slot: u16) {
        let Crossing { id, to, body } = crossing;
        let Some(lies) = self.stacks.get_mut(&id) else {
            return;
        };
        let (from, before) = (lies.at, lies.body.cell());
        lies.at = (to, slot);
        lies.body = body;
        let lies = *lies;
        self.leave_slot(from, id);
        self.chunks.entry(to).or_default().insert(slot, id);
        self.cells.remove(&(before, id));
        self.cells.insert((body.cell(), id));
        self.stir(before);
        self.stir(body.cell());
        if let Some(stack) = told(id, &lies) {
            let from = from.0;
            self.happened.push(Happened::Crossed { from, to, stack });
        }
        self.moves(id, &lies);
    }

    /// The other chunk does not take what `crossing` says: it falls straight down on its side of the edge, or
    /// rests there when it was going nowhere else, until the other chunk has room.
    pub(crate) fn stop(&mut self, crossing: Crossing) {
        let id = crossing.id;
        let Some(lies) = self.stacks.get_mut(&id) else {
            return;
        };
        let beside = crossing.to.y == lies.at.0.y;
        let went = (lies.body.vel.x, lies.body.vel.z) != (0, 0);
        let y = if beside { lies.body.vel.y } else { 0 };
        lies.body.vel = SubBlockPos::new(0, y, 0);
        let lies = *lies;
        if beside && went {
            self.moving.insert(id, false);
            self.moves(id, &lies);
        } else {
            self.rest(id);
            self.refused.entry(crossing.to).or_default().insert(id);
        }
    }

    /// Those whose middle is in a cell from `low` to `high`, the corners included.
    pub(crate) fn within(&self, low: BlockPos, high: BlockPos) -> Vec<LyingId> {
        let mut found = Vec::new();
        let chunks = (low.chunk(), high.chunk());
        if self.chunks_from(chunks).next().is_none() {
            return found;
        }
        for x in low.x..=high.x {
            for y in low.y..=high.y {
                let from = (BlockPos::new(x, y, low.z), LyingId(0));
                let to = (BlockPos::new(x, y, high.z), LyingId(u32::MAX));
                found.extend(self.cells.range(from..=to).map(|&(_, id)| id));
            }
        }
        found
    }

    /// How many lie in the cells from `low` to `high`, the corners included, of the kinds that `takes` says.
    pub(crate) fn count(
        &self,
        (low, high): (BlockPos, BlockPos),
        takes: impl Fn(ItemTypeId) -> bool,
    ) -> Found {
        let mut found = Found {
            stacks: 0,
            items: 0,
            known: true,
        };
        let (from, to) = (low.chunk(), high.chunk());
        for x in from.x..=to.x {
            for y in from.y..=to.y {
                let row = ChunkPos::new(x, y, from.z)..=ChunkPos::new(x, y, to.z);
                found.known &= self.stored.range(row).next().is_none();
            }
        }
        let mut add = |id: LyingId, all: bool| {
            let Some(lies) = self.stacks.get(&id) else {
                return;
            };
            let BlockPos { x, y, z } = lies.body.cell();
            let inside = (low.x..=high.x).contains(&x)
                && (low.y..=high.y).contains(&y)
                && (low.z..=high.z).contains(&z);
            if (all || inside) && lies.kind.is_some_and(&takes) {
                found.stacks = found.stacks.saturating_add(1);
                found.items = found.items.saturating_add(lies.count.get().into());
            }
        };
        // The shorter way: each stack of these chunks, or each column of the box.
        let columns = low.x.abs_diff(high.x).saturating_add(1) as usize
            * low.y.abs_diff(high.y).saturating_add(1) as usize;
        let near = self.chunks_from((from, to));
        let near: usize = near.map(|chunk| self.in_chunk(chunk).count()).sum();
        if near <= columns {
            for chunk in self.chunks_from((from, to)) {
                self.in_chunk(chunk).for_each(|(_, id)| add(id, false));
            }
        } else {
            self.within(low, high)
                .into_iter()
                .for_each(|id| add(id, true));
        }
        found
    }

    /// The cells where something lying changed since the last call of `watcher`, and the chunks whose stacks
    /// were read; `watched`: whether some block of its watches, without which nothing is kept for it from now
    /// on.
    pub(crate) fn take_stirred(
        &mut self,
        watcher: Watcher,
        watched: bool,
    ) -> (BTreeSet<BlockPos>, BTreeSet<ChunkPos>) {
        let since = if watched {
            self.stirred.insert(watcher, Stirred::default())
        } else {
            self.stirred.remove(&watcher)
        };
        let Stirred { cells, chunks } = since.unwrap_or_default();
        (cells, chunks)
    }

    /// Something of what lies in `cell` is another.
    fn stir(&mut self, cell: BlockPos) {
        for stirred in self.stirred.values_mut() {
            stirred.cells.insert(cell);
        }
    }

    /// These cells changed: those that rest beside one are stepped again.
    pub(crate) fn wake_around(&mut self, changed: impl IntoIterator<Item = BlockPos>) {
        if self.stacks.is_empty() {
            return;
        }
        let near = |cell: BlockPos| {
            let around = |by: i32| {
                BlockPos::new(
                    cell.x.saturating_add(by),
                    cell.y.saturating_add(by),
                    cell.z.saturating_add(by),
                )
            };
            (around(-1), around(1))
        };
        let mut looked = 0;
        let mut whole = BTreeSet::new();
        let mut woken = Vec::new();
        for cell in changed {
            let (low, high) = near(cell);
            // At its edge, a chunk's cell is beside those of others.
            let chunks = (low.chunk(), high.chunk());
            if self.chunks_from(chunks).next().is_none() {
                continue;
            }
            looked += 1;
            if looked > MOST_LOOKED_AROUND {
                whole.extend(self.chunks_from(chunks));
            } else {
                woken.extend(self.within(low, high));
            }
        }
        for chunk in whole {
            woken.extend(self.in_chunk(chunk).map(|(_, id)| id));
        }
        for id in woken {
            self.wake(id);
        }
    }

    /// `id` is stepped again, if it is there: once a client holds its chunk when none does.
    fn wake(&mut self, id: LyingId) {
        if self.stacks.contains_key(&id) && !self.is_parked(id) {
            self.moving.entry(id).or_insert(false);
        }
    }

    /// `chunk` may take one more: those it refused try again.
    fn wake_refused(&mut self, chunk: ChunkPos) {
        for id in self.refused.remove(&chunk).into_iter().flatten() {
            self.wake(id);
        }
    }

    /// Those whose time is over at `now`, `most` at most.
    pub(crate) fn ended(&self, now: u64, most: usize) -> Vec<LyingId> {
        let over = self.ends.iter().take_while(|&&(until, _)| until <= now);
        over.take(most).map(|&(_, id)| id).collect()
    }

    /// `chunk` leaves the memory: what lies there goes with it, told to nobody (no client holds it). To be
    /// read again when it comes back.
    pub(crate) fn unload(&mut self, chunk: ChunkPos) -> Vec<Lies> {
        self.wanted.remove(&chunk);
        self.came_or_went.insert(chunk);
        let ids: Vec<_> = self.in_chunk(chunk).map(|(_, id)| id).collect();
        // What flies from there is read with the rest where it was thrown from.
        let from = (chunk, 0)..=(chunk, u16::MAX);
        let flying: Vec<_> = self.flying.range(from).map(|(&at, _)| at).collect();
        for at in &flying {
            self.flying.remove(at);
        }
        if !ids.is_empty() || !flying.is_empty() {
            self.stored.insert(chunk);
            self.left.push(chunk);
        }
        ids.into_iter().filter_map(|id| self.forget(id)).collect()
    }

    /// The chunks where some lie from the corner `low` to the corner `high`, both included.
    fn chunks_from(
        &self,
        (low, high): (ChunkPos, ChunkPos),
    ) -> impl Iterator<Item = ChunkPos> + '_ {
        (low.x..=high.x).flat_map(move |x| {
            (low.y..=high.y).flat_map(move |y| {
                let row = ChunkPos::new(x, y, low.z)..=ChunkPos::new(x, y, high.z);
                self.chunks.range(row).map(|(&chunk, _)| chunk)
            })
        })
    }

    /// `lies` moves: said once, until it is said to rest.
    fn moves(&mut self, id: LyingId, lies: &Lies) {
        if self.moving.insert(id, true) == Some(false) {
            let LyingBody { at, vel, .. } = lies.body;
            self.happens(lies, LyingEvent::Moves { id, at, vel });
        }
    }

    /// It moves no more: whether it did since it was woken. Nobody was told of one that did not.
    fn rest(&mut self, id: LyingId) -> bool {
        let moved = self.moving.remove(&id) == Some(true);
        if moved && let Some(&lies) = self.stacks.get(&id) {
            let at = lies.body.at;
            self.happens(&lies, LyingEvent::Rests { id, at });
        }
        moved
    }

    fn forget(&mut self, id: LyingId) -> Option<Lies> {
        let lies = self.stacks.remove(&id)?;
        self.leave_slot(lies.at, id);
        self.cells.remove(&(lies.body.cell(), id));
        self.stir(lies.body.cell());
        self.moving.remove(&id);
        if let Some(parked) = self.parked.get_mut(&lies.at.0) {
            parked.remove(&id);
            if parked.is_empty() {
                self.parked.remove(&lies.at.0);
            }
        }
        if let Some(until) = lies.until {
            self.ends.remove(&(until, id));
        }
        Some(lies)
    }

    fn leave_slot(&mut self, (chunk, slot): LyingSlot, id: LyingId) {
        if let Some(slots) = self.chunks.get_mut(&chunk) {
            if slots.get(&slot) == Some(&id) {
                slots.remove(&slot);
            }
            if slots.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
        self.wake_refused(chunk);
    }

    fn happens(&mut self, lies: &Lies, event: LyingEvent) {
        if lies.kind.is_some() {
            self.happened.push(Happened::In(lies.at.0, event));
        }
    }
}

/// One tick of what lies in the world: after what each player did in it.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LyingTurn;

/// What lies in the main realm, and in each that opens, where nothing does yet: the stacks of all are one count.
pub(crate) fn begin(world: &mut World) {
    world.init_main::<Lying>();
    begins_beside_main::<Lying>(world, |_, main| Lying {
        numbers: main.numbers.shared(),
        ..Lying::default()
    });
}

pub(crate) fn plugin(app: &mut App) {
    crate::realm::forgets_with_land::<tell::KnownLying>(app);
    app.init_resource::<LyingLimits>()
        .init_resource::<LyingRules>();
    begin(app.world_mut());
    app.register_required_components::<ChunkStream, tell::KnownLying>();
    app.add_systems(
        Update,
        // Before the chunks, one after the other with the senders of this channel.
        tell_lying
            .in_set(ServerSet::Send)
            .after(crate::effects::tell::<game_protocol::ItemBroke>)
            .before(Step::SendChunks)
            .run_if(crate::schedule::running),
    );
}

/// `lies` as a client is told of it, unless its content has no such type.
fn told(id: LyingId, lies: &Lies) -> Option<LyingStack> {
    Some(LyingStack {
        id,
        kind: lies.kind?,
        count: lies.count,
        at: lies.body.at,
        vel: lies.body.vel,
        points: lies.stuck.map(|stuck| stuck.points),
        improved: lies.improved,
    })
}
