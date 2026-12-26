//! The moving parts on their way from one state to another (ADR 0059): when a block changes to
//! another state of its type, each part whose look says `ease` starts where it is and gets to
//! where the new state holds it. It is then held by a row of its own in the pose table, its
//! **slot**, which its chunk's mesh names; once it is there, the chunk is meshed again without it
//! and the slot given back when that mesh is shown.

use std::collections::{BTreeMap, BTreeSet};

use bevy::math::Affine3A;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, LocalPos,
    appearance::{BlockAppearances, Ease, MAX_MOVING_PARTS, Pose, moving_phase},
};

use super::pose::{Held, clips_at, covered, held_at, in_state, link};
use super::table::PoseRows;

/// The most parts on their way at once: what a terrain vertex can name past the phases
/// (`vertex::part`). Those past them are at once where they go.
pub const MAX_LIVE: usize = 1008;

/// The longest a block's parts wait for a mesh that shows them on their way, in milliseconds: past
/// it they go unseen (the chunk cannot be meshed, a neighbour of it missing).
const LONGEST_WAIT_MS: f64 = 1000.0;

/// A cell whose blocks were written, as they were and as they are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CellWritten {
    pub pos: BlockPos,
    pub old: Cell,
    pub new: Cell,
}

/// A part of a block some part of which is on its way.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Part {
    /// Its place among its block's.
    part: u8,
    /// Its carrier's, a lower one.
    on: Option<u8>,
    pose: u16,
    ease: Ease,
    /// How far from its pose it was at `start`, its carriers aside; nothing left of it once
    /// `ease` is over.
    away: Held,
    start: f64,
    /// `None`: held as every block in its state.
    slot: Option<u16>,
}

impl Part {
    fn is_there(&self, ms: f64) -> bool {
        self.away == Held::NOTHING || ms - self.start >= f64::from(self.ease.ms)
    }

    /// How far from its pose it is now.
    fn away_at(&self, ms: f64) -> Held {
        if self.is_there(ms) {
            return Held::NOTHING;
        }
        let share = (ms - self.start) / f64::from(self.ease.ms.max(1));
        self.away
            .times(1.0 - covered(self.ease.curve, share as f32))
    }
}

/// A block some part of which is on its way.
#[derive(Clone, PartialEq, Debug)]
struct Moving {
    block: BlockId,
    phase: u8,
    /// All its parts, in order.
    parts: Vec<Part>,
    /// Since when no mesh shown names its slots, and the turn from which one made does: its time
    /// stands still until then. What the server changes is meshed off the frame: a part that set off
    /// before would be seen part of the way.
    waits: Option<(u64, f64)>,
    /// They are all there, since this turn: no mesh made from then on names their slots.
    ended: Option<u64>,
}

impl Moving {
    /// Its own time at `ms`.
    fn clock(&self, ms: f64) -> f64 {
        self.waits.map_or(ms, |(_, since)| since)
    }

    /// Its parts set off at `ms`, if they waited.
    fn begin(&mut self, ms: f64) {
        if let Some((_, since)) = self.waits.take() {
            for part in &mut self.parts {
                part.start += ms - since;
            }
        }
    }

    fn part(&self, part: u8) -> Option<&Part> {
        self.parts.iter().find(|one| one.part == part)
    }

    fn slots(&self) -> impl Iterator<Item = u16> {
        self.parts.iter().filter_map(|part| part.slot)
    }

    /// `part` and those that carry it.
    fn chain<'a>(&'a self, part: &'a Part) -> impl Iterator<Item = &'a Part> {
        std::iter::successors(Some(part), move |part| {
            self.part(part.on.filter(|&on| on < part.part)?)
        })
    }
}

/// The slots a chunk's mesh names, and when they were read.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LiveParts {
    turn: u64,
    /// By cell: its block, and the slot of each part that has one.
    cells: BTreeMap<LocalPos, (BlockId, [Option<u16>; MAX_MOVING_PARTS])>,
}

impl LiveParts {
    /// The slot of `part` of the `block` in `cell`.
    pub fn slot(&self, cell: LocalPos, block: BlockId, part: u8) -> Option<u16> {
        let (moving, slots) = self.cells.get(&cell)?;
        // The world may have changed since.
        slots
            .get(usize::from(part))
            .copied()
            .flatten()
            .filter(|_| *moving == block)
    }

    /// When they were read ([`Passages::shown`]).
    pub fn turn(&self) -> u64 {
        self.turn
    }
}

/// Every part on its way.
#[derive(Default, Debug)]
pub struct Passages {
    /// Never an empty chunk.
    chunks: BTreeMap<ChunkPos, BTreeMap<LocalPos, Moving>>,
    /// Slots of blocks that changed again or are gone, which the mesh of their chunk may still
    /// name, each with the turn from which no new one does.
    left: Vec<(ChunkPos, u16, u64)>,
    /// Slots given back, and the first never used.
    free: Vec<u16>,
    unused: u16,
    /// Goes up whenever a slot is no longer to be named.
    turn: u64,
}

impl Passages {
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Follows a block's change at `ms`: its parts start from where they are.
    pub fn follow(
        &mut self,
        written: &CellWritten,
        looks: &BlockAppearances,
        rows: &PoseRows,
        registry: &BlockRegistry,
        ms: f64,
    ) {
        let (chunk, local) = written.pos.split();
        let cells = self.chunks.get_mut(&chunk);
        let before = cells.and_then(|cells| cells.remove(&local));
        if self.chunks.get(&chunk).is_some_and(BTreeMap::is_empty) {
            self.chunks.remove(&chunk);
        }
        // A cell of two parts moves nothing.
        let [old, new] =
            [written.old, written.new].map(|cell| (!cell.is_mixed()).then_some(cell.first));
        let next = old.zip(new).and_then(|(old, new)| {
            let same = registry.block_type(old) == registry.block_type(new);
            let was = before
                .clone()
                .filter(|moving| moving.block == old)
                .unwrap_or_else(|| still(old, looks, moving_phase(written.pos)));
            same.then(|| passage(&was, new, looks, rows, ms))?
        });
        let next = next.map(|moving| self.with_slots(moving, before.as_ref()));
        // What is no longer named by the meshes to come.
        let kept: BTreeSet<u16> = next.iter().flat_map(Moving::slots).collect();
        let left: Vec<u16> = (before.iter().flat_map(Moving::slots))
            .filter(|slot| !kept.contains(slot))
            .collect();
        if !left.is_empty() {
            self.turn += 1;
            let turn = self.turn;
            (self.left).extend(left.into_iter().map(|slot| (chunk, slot, turn)));
        }
        // None got a slot: all at once where they go.
        if let Some(mut moving) = next.filter(|moving| moving.slots().next().is_some()) {
            self.turn += 1;
            moving.waits = Some((self.turn, ms));
            self.chunks.entry(chunk).or_default().insert(local, moving);
        }
    }

    /// `moving` with a slot for each part that is on its way or carried by one that is: the one
    /// it had `before`, or another while there are some.
    fn with_slots(&mut self, mut moving: Moving, before: Option<&Moving>) -> Moving {
        let goes: Vec<bool> = moving
            .parts
            .iter()
            .map(|part| {
                let mut chain = moving.chain(part);
                chain.any(|part| part.away != Held::NOTHING)
            })
            .collect();
        for (part, goes) in moving.parts.iter_mut().zip(goes) {
            let had = before.and_then(|before| before.part(part.part)?.slot);
            part.slot = goes.then(|| had.or_else(|| self.take_slot())).flatten();
        }
        moving
    }

    fn take_slot(&mut self) -> Option<u16> {
        self.free.pop().or_else(|| {
            let slot = self.unused;
            (usize::from(slot) < MAX_LIVE).then(|| {
                self.unused += 1;
                slot
            })
        })
    }

    /// The chunks to mesh again: some of their blocks have every part there at `ms`; all of
    /// them, `at_once`.
    pub fn settle(&mut self, ms: f64, at_once: bool) -> BTreeSet<ChunkPos> {
        let mut again = BTreeSet::new();
        for (&chunk, cells) in &mut self.chunks {
            for moving in cells.values_mut() {
                if at_once {
                    moving.waits = None;
                    for part in &mut moving.parts {
                        part.away = Held::NOTHING;
                    }
                }
                if moving
                    .waits
                    .is_some_and(|(_, since)| ms - since >= LONGEST_WAIT_MS)
                {
                    moving.begin(ms);
                }
                let own = moving.clock(ms);
                if moving.ended.is_none() && moving.parts.iter().all(|part| part.is_there(own)) {
                    if again.is_empty() {
                        self.turn += 1;
                    }
                    moving.ended = Some(self.turn);
                    again.insert(chunk);
                }
            }
        }
        again
    }

    /// What a mesh of `chunk` made now names.
    pub fn live_in(&self, chunk: ChunkPos) -> LiveParts {
        let cells = self.chunks.get(&chunk).into_iter().flatten();
        LiveParts {
            turn: self.turn,
            cells: cells
                .filter(|(_, moving)| moving.ended.is_none())
                .map(|(&local, moving)| {
                    let mut slots = [None; MAX_MOVING_PARTS];
                    for part in &moving.parts {
                        if let Some(slot) = slots.get_mut(usize::from(part.part)) {
                            *slot = part.slot;
                        }
                    }
                    (local, (moving.block, slots))
                })
                .collect(),
        }
    }

    /// `chunk` shows, from `ms` on, a mesh made at `turn`: the parts it is the first to name set off,
    /// and the slots it no longer names are given back.
    pub fn shown(&mut self, chunk: ChunkPos, turn: u64, ms: f64) {
        if let Some(cells) = self.chunks.get_mut(&chunk) {
            cells.retain(|_, moving| {
                if moving.waits.is_some_and(|(since, _)| since <= turn) {
                    moving.begin(ms);
                }
                let named = moving.ended.is_none_or(|ended| ended > turn);
                if !named {
                    self.free.extend(moving.slots());
                }
                named
            });
            if cells.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
        self.left.retain(|&(left, slot, since)| {
            let named = left != chunk || since > turn;
            if !named {
                self.free.push(slot);
            }
            named
        });
    }

    /// `chunk` is gone, its mesh with it.
    pub fn unload(&mut self, chunk: ChunkPos) {
        for moving in self.chunks.remove(&chunk).iter().flat_map(BTreeMap::values) {
            self.free.extend(moving.slots());
        }
        self.shown(chunk, u64::MAX, 0.0);
    }

    /// Each slot in use, and where it puts its part's boxes at `ms`.
    pub fn placed<'a>(
        &'a self,
        poses: &'a [Pose],
        rows: &'a PoseRows,
        ms: f64,
    ) -> impl Iterator<Item = (u16, Affine3A)> + 'a {
        let all = self.chunks.values().flat_map(BTreeMap::values);
        all.flat_map(move |moving| {
            let own = moving.clock(ms);
            moving.parts.iter().filter_map(move |part| {
                let phase = rows.phase(part.pose, moving.phase);
                let pose = |part: &Part| poses.get(usize::from(part.pose));
                let links = moving.chain(part).fold(Affine3A::IDENTITY, |links, part| {
                    pose(part).map_or(links, |pose| {
                        let held = held_at(pose, ms, phase).plus(part.away_at(own));
                        link(pose, held) * links
                    })
                });
                Some((part.slot?, in_state(pose(part)?, links)))
            })
        })
    }

    /// The slots given out and not back yet.
    #[cfg(test)]
    fn in_use(&self) -> usize {
        usize::from(self.unused) - self.free.len()
    }
}

/// `block` with every part where its state holds it.
fn still(block: BlockId, looks: &BlockAppearances, phase: u8) -> Moving {
    let moving = looks.moving();
    let mut parts: Vec<Part> = Vec::new();
    for one in (moving.of(block).iter()).filter_map(|&n| moving.boxes().get(usize::from(n))) {
        let Some(pose) = moving.poses().get(usize::from(one.pose)) else {
            continue;
        };
        // The boxes of a part come together.
        if parts.last().is_none_or(|last| last.part != one.part) {
            parts.push(Part {
                part: one.part,
                on: one.on,
                pose: one.pose,
                ease: pose.ease,
                away: Held::NOTHING,
                start: 0.0,
                slot: None,
            });
        }
    }
    Moving {
        block,
        phase,
        parts,
        waits: None,
        ended: None,
    }
}

/// `new` with its parts on their way from where those of `was` are at `ms`; `None` when none
/// moves.
fn passage(
    was: &Moving,
    new: BlockId,
    looks: &BlockAppearances,
    rows: &PoseRows,
    ms: f64,
) -> Option<Moving> {
    let mut next = still(new, looks, was.phase);
    let own = was.clock(ms);
    let poses = looks.moving().poses();
    for part in &mut next.parts {
        // One that was not there comes at once.
        let Some(before) = was.part(part.part) else {
            continue;
        };
        let pose = |number: u16| poses.get(usize::from(number));
        let (Some(from), Some(to)) = (pose(before.pose), pose(part.pose)) else {
            continue;
        };
        let alike = (from.stance, &from.clips, from.pivot, from.ease)
            == (to.stance, &to.clips, to.pivot, to.ease);
        if alike {
            // Whatever carries it, it goes on as it did.
            if !before.is_there(own) {
                (part.away, part.start) = (before.away, before.start + (ms - own));
            }
        } else if to.ease.ms > 0 {
            // The phases they are drawn at.
            let phases = [before.pose, part.pose].map(|pose| rows.phase(pose, was.phase));
            let away = between([from, to], phases, ms).plus(before.away_at(own));
            (part.away, part.start) = (away, ms);
        }
    }
    let moves = next.parts.iter().any(|part| part.away != Held::NOTHING);
    moves.then_some(next)
}

/// How far a part held as `from` is at `ms` from being held as `to`: as far as their files say,
/// but for what their clips turned, the shortest way (a part that spins is never spun back).
fn between([from, to]: [&Pose; 2], [from_phase, to_phase]: [u8; 2], ms: f64) -> Held {
    let stances = Held::of(from.stance).minus(Held::of(to.stance));
    let spun = clips_at(from, ms, from_phase).minus(clips_at(to, ms, to_phase));
    let spun = spun.unwound();
    Held {
        // Scales are multiplied, not added.
        scale: held_at(from, ms, from_phase).scale - held_at(to, ms, to_phase).scale,
        ..stances.plus(spun)
    }
}

#[cfg(test)]
mod tests;
