//! The stacks that lie in the world (ADR 0091): where each is, how it moves, when it goes, and which cells to
//! look in for one. The stacks themselves are changed by `inventory::ItemSystem` alone (INV-23), which says here
//! what became of each.
//!
//! One at rest is in no list that is walked (INV-30): only those that move are stepped (`motion`), and a change
//! of a cell near one wakes it. Clients are told in `tell`. This module never names `inventory`, which names it.

mod motion;
mod tell;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_protocol::{LyingEnd, LyingEvent, LyingId, LyingStack, PlayerId};
use game_sim::{LyingBody, TICK_HZ};
use game_voxel::{BlockPos, ChunkPos, ItemTypeId, SubBlockPos};

use crate::schedule::ServerSet;
use crate::streaming::ChunkStream;
pub(crate) use motion::{Crossing, Stepped, step};
pub(crate) use tell::tell_lying;

/// Default and range of `lying_per_chunk`.
pub(crate) const DEFAULT_LYING_PER_CHUNK: u32 = 256;
pub(crate) const LYING_PER_CHUNK_RANGE: RangeInclusive<u32> = 16..=4096;
/// Default and range of `lying_moved_per_tick`.
pub(crate) const DEFAULT_LYING_MOVED_PER_TICK: u32 = 512;
pub(crate) const LYING_MOVED_PER_TICK_RANGE: RangeInclusive<u32> = 16..=16_384;
/// Default and range of `lying_told_radius`.
pub(crate) const DEFAULT_LYING_TOLD_RADIUS: u32 = 4;
pub(crate) const LYING_TOLD_RADIUS_RANGE: RangeInclusive<u32> = 1..=8;
/// Default and range of `lying_lifetime_s`, 0 being for ever.
pub(crate) const DEFAULT_LYING_LIFETIME_S: u32 = 300;
pub(crate) const LYING_LIFETIME_S_RANGE: RangeInclusive<u32> = 0..=86_400;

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
}

impl Default for LyingLimits {
    fn default() -> Self {
        Self::of(
            DEFAULT_LYING_PER_CHUNK,
            DEFAULT_LYING_MOVED_PER_TICK,
            DEFAULT_LYING_TOLD_RADIUS,
            DEFAULT_LYING_LIFETIME_S,
        )
    }
}

impl LyingLimits {
    pub(crate) fn of(
        per_chunk: u32,
        moved_per_tick: u32,
        told_radius: u32,
        lifetime_s: u32,
    ) -> Self {
        Self {
            per_chunk: per_chunk as usize,
            moved_per_tick: moved_per_tick as usize,
            told_radius: i32::try_from(told_radius).unwrap_or(i32::MAX),
            lifetime: (lifetime_s > 0).then(|| u64::from(lifetime_s) * u64::from(TICK_HZ)),
        }
    }
}

/// A place among the stacks of a chunk: what `ItemOwner::Lying` and its slot name.
pub(crate) type LyingSlot = (ChunkPos, u16);

/// One stack that lies somewhere. Times are of the `WorldClock`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Lies {
    pub at: LyingSlot,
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
}

impl Lies {
    /// Whether `player` may pick it up at `now`.
    pub fn may_be_taken_by(&self, player: PlayerId, now: u64) -> bool {
        let own = self
            .thrower
            .is_none_or(|(thrower, from)| thrower != player || from <= now);
        self.taken_from <= now && own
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
#[derive(Resource, Default, Debug)]
pub(crate) struct Lying {
    stacks: BTreeMap<LyingId, Lies>,
    chunks: BTreeMap<ChunkPos, BTreeMap<u16, LyingId>>,
    /// By the cell of each one's middle.
    cells: BTreeSet<(BlockPos, LyingId)>,
    /// Those that move; `true` once clients were told that they do.
    moving: BTreeMap<LyingId, bool>,
    /// The last one stepped: the next tick goes on after it.
    stepped: Option<LyingId>,
    /// Those that go by themselves, the first first.
    ends: BTreeSet<(u64, LyingId)>,
    /// The number the last one was given.
    named: u32,
    /// Since clients were last told.
    happened: Vec<Happened>,
    /// Those that came since then.
    came: BTreeSet<LyingId>,
}

impl Lying {
    pub fn get(&self, id: LyingId) -> Option<&Lies> {
        self.stacks.get(&id)
    }

    /// How many lie in `chunk`.
    pub fn len_in(&self, chunk: ChunkPos) -> usize {
        self.chunks.get(&chunk).map_or(0, BTreeMap::len)
    }

    /// Those of `chunk`, by slot.
    pub fn in_chunk(&self, chunk: ChunkPos) -> impl Iterator<Item = (u16, LyingId)> + '_ {
        let slots = self.chunks.get(&chunk).into_iter().flatten();
        slots.map(|(&slot, &id)| (slot, id))
    }

    /// The first slot of `chunk` where nothing lies, among `most`.
    pub fn free_slot(&self, chunk: ChunkPos, most: usize) -> Option<u16> {
        let most = u16::try_from(most).unwrap_or(u16::MAX);
        let taken = self.chunks.get(&chunk);
        (0..most).find(|slot| taken.is_none_or(|taken| !taken.contains_key(slot)))
    }

    /// `lies` is there from now on, thrown or given in this tick when `comes`. `None`, and nothing done, when
    /// its slot is taken or this run has no number left.
    pub fn put(&mut self, lies: Lies, comes: bool) -> Option<LyingId> {
        let (chunk, slot) = lies.at;
        let number = self.named.checked_add(1)?;
        let slots = self.chunks.entry(chunk).or_default();
        if slots.contains_key(&slot) {
            return None;
        }
        let id = LyingId(number);
        slots.insert(slot, id);
        self.named = number;
        self.cells.insert((lies.body.cell(), id));
        self.ends.extend(lies.until.map(|until| (until, id)));
        self.stacks.insert(id, lies);
        self.moving.insert(id, true);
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
    pub fn remove(&mut self, id: LyingId, why: LyingEnd) -> Option<Lies> {
        let lies = self.forget(id)?;
        self.happens(&lies, LyingEvent::Gone { id, why });
        Some(lies)
    }

    /// Somebody whose middle is at `to` took all of it but `left`.
    pub fn take(&mut self, id: LyingId, to: SubBlockPos, left: u16) {
        let lies = match NonZeroU16::new(left) {
            Some(count) => self.stacks.get_mut(&id).map(|lies| {
                lies.count = count;
                *lies
            }),
            None => self.forget(id),
        };
        if let Some(lies) = lies {
            self.happens(&lies, LyingEvent::Taken { id, to, left });
        }
    }

    /// Another joined it: it is `count` items, and goes no sooner than `until`.
    pub fn join(&mut self, id: LyingId, count: NonZeroU16, until: Option<u64>) {
        let Some(lies) = self.stacks.get_mut(&id) else {
            return;
        };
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
        let lies = *lies;
        self.happens(&lies, LyingEvent::Count { id, count });
    }

    /// It went over the edge of its chunk, as `crossing` says, into the slot `slot` of the other one.
    pub fn cross(&mut self, crossing: Crossing, slot: u16) {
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
        if let Some(stack) = told(id, &lies) {
            let from = from.0;
            self.happened.push(Happened::Crossed { from, to, stack });
        }
        self.moves(id, &lies);
    }

    /// The other chunk does not take what `crossing` says: it falls straight down on its side of the edge, or
    /// rests there when it was going nowhere else.
    pub fn stop(&mut self, crossing: Crossing) {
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
        }
    }

    /// Those whose middle is in a cell from `low` to `high`, the corners included.
    pub fn within(&self, low: BlockPos, high: BlockPos) -> Vec<LyingId> {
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

    /// These cells changed: those that rest beside one are stepped again.
    pub fn wake_around(&mut self, changed: impl IntoIterator<Item = BlockPos>) {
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
            self.moving.entry(id).or_insert(false);
        }
    }

    /// Those whose time is over at `now`, `most` at most.
    pub fn ended(&self, now: u64, most: usize) -> Vec<LyingId> {
        let over = self.ends.iter().take_while(|&&(until, _)| until <= now);
        over.take(most).map(|&(_, id)| id).collect()
    }

    /// `chunk` leaves the memory: what lies there goes with it, told to nobody (no client holds it).
    pub fn unload(&mut self, chunk: ChunkPos) -> Vec<Lies> {
        let ids: Vec<_> = self.in_chunk(chunk).map(|(_, id)| id).collect();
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

    fn rest(&mut self, id: LyingId) {
        // One that never moved since it was woken: nobody was told that it did.
        if self.moving.remove(&id) == Some(true)
            && let Some(&lies) = self.stacks.get(&id)
        {
            let at = lies.body.at;
            self.happens(&lies, LyingEvent::Rests { id, at });
        }
    }

    fn forget(&mut self, id: LyingId) -> Option<Lies> {
        let lies = self.stacks.remove(&id)?;
        self.leave_slot(lies.at, id);
        self.cells.remove(&(lies.body.cell(), id));
        self.moving.remove(&id);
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
    }

    fn happens(&mut self, lies: &Lies, event: LyingEvent) {
        if lies.kind.is_some() {
            self.happened.push(Happened::In(lies.at.0, event));
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<LyingLimits>().init_resource::<Lying>();
    app.register_required_components::<ChunkStream, tell::KnownLying>();
    app.add_systems(
        Update,
        // Before the chunks, one after the other with the senders of this channel.
        tell_lying
            .in_set(ServerSet::Send)
            .after(crate::effects::tell::<game_protocol::SoundStarted>)
            .before(crate::streaming::stream_chunks)
            .run_if(crate::shutdown::running),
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
    })
}
