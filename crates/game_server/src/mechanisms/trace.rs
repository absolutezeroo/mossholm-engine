//! What the mechanisms decide, kept for whoever watches a place ([`MechanismTrace`]): what happened to
//! a block, the rule that answered, what came of it and which decision it follows from. Off unless
//! somebody watches: a mechanism then asks one empty list ([`Notes::watches`]) and nothing is kept.
//!
//! A frame of edits notes what it decides in the boxes watched ([`Notes`], filled by `edit::frame`),
//! and hands it over once it has settled ([`MechanismTrace::take`]). A note never changes what is
//! decided: whatever it needs beyond the decision is read again from the same world, for a block that is
//! watched only. So a world is the same with and without a watcher.
//!
//! Bounded whatever the blocks do: [`MAX_WATCHERS`] boxes of [`WATCHED_HALF`] cells each way, their last
//! [`MAX_ENTRIES`] entries, [`MAX_NOTES`] notes a tick, and a watch nobody asks about ends by itself. In
//! memory only, never in the log.
//!
//! How strong each wire becomes is not noted, nor each cell a fluid enters: one change of a signal or of a
//! pool would push out all the rest. What a wire brings is said by the block that hears it, with the one
//! that gives it, however far.

use std::collections::VecDeque;
use std::ops::Range;

use bevy::prelude::Component;
use game_protocol::PlayerId;
use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos};

use super::around::{Around, first_part, standing};
use super::pushes::Stopping;
use super::responses::{Event, ResponseRules};
use super::signals::{Comes, SignalRules};

/// How many cells a watch goes from its middle, each way along each axis: a box of 32 a side.
pub(crate) const WATCHED_HALF: i32 = 16;
/// Within so many cells of its middle, what is asked about leaves the box where it is.
const STAYS_HALF: i32 = WATCHED_HALF / 2;
/// The most who watch at once.
pub(crate) const MAX_WATCHERS: usize = 4;
/// The most entries kept for each: the oldest go first, and are counted.
pub(crate) const MAX_ENTRIES: usize = 256;
/// The most notes of one tick; those past them are counted.
const MAX_NOTES: usize = 1024;
/// How long a watch lasts after it was last asked about.
const WATCH_TICKS: u32 = 5 * 60 * TICK_HZ;

/// Who watches: each has one box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Watcher {
    /// The inspector of the `game` binary's host.
    Host,
    /// The operator console.
    Console,
    Player(PlayerId),
}

/// What made a block decide something.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Cause {
    /// A player did, and it was taken.
    Placed,
    Broken,
    Pressed,
    /// What happened to it, as its rules name it.
    Event(Event),
    /// What it hears of a signal.
    Signal(Comes),
    /// It was to stay in its state for a while, which is over.
    Waited,
    /// The time its component counts.
    Time,
    /// It counts what is around it, and shows how many.
    Counted,
    /// What it holds of a fluid is another, and it shows how much.
    Filled,
    /// The structure around it came, or is there no more.
    Matched,
    /// It is not where it wants to be, and pushes or pulls.
    Push,
    /// Another one pushed or pulled it there, or put it there as it went.
    Moved,
    /// Blocks answer each other without end.
    Chain,
    /// What notes nothing of its own: a fall, a fluid, a lost support, a cover, a script.
    Other,
}

/// Why a change waits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hindrance {
    /// A player is where the block would come.
    Body,
    /// There is no room among the modified chunks.
    Room,
    /// A part of the block is in this chunk, not loaded.
    Chunk(ChunkPos),
}

/// What came of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Outcome {
    Became(BlockId),
    /// It answered, and stays as it is.
    Stayed,
    /// It is right as it is: nothing to answer.
    Right,
    /// None of its rules for that answers in this state.
    NoRule,
    /// The tests of these rules, by their place in the file, are not met.
    Unmet(Vec<u16>),
    /// It will be tried again.
    PutOff(Hindrance),
    /// It is known once this chunk is loaded.
    Waits(ChunkPos),
    /// The chain is over its bound: not judged.
    Ended,
    /// A part of it is missing, or it could not be told of: dropped.
    Gone,
    Pushed {
        moved: usize,
        broken: usize,
        /// What kept from coming the block it would have pulled.
        without: Option<Stopping>,
    },
    Stopped(Stopping),
}

impl Outcome {
    /// Whether something may follow from it.
    fn acts(&self) -> bool {
        matches!(self, Self::Became(_) | Self::Stayed | Self::Pushed { .. })
    }
}

/// One decision of a block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Note {
    /// The first cell of the block, and its state before.
    pub at: BlockPos,
    pub block: BlockId,
    pub cause: Cause,
    /// The first cells of the blocks it may follow from.
    sources: Vec<BlockPos>,
    /// The place in the file of the rule that answered, from 0.
    pub rule: Option<u16>,
    pub outcome: Outcome,
}

/// The first cell of the block a cell is of.
fn first_cell(world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> BlockPos {
    world
        .block(pos)
        .map_or(pos, |id| first_part(registry, id, pos).0)
}

impl Note {
    /// What the block whose part `id` stands, or stood, at `pos` made of `cause`. It follows from what
    /// that same block did before.
    pub(crate) fn new(
        registry: &BlockRegistry,
        (pos, id): (BlockPos, BlockId),
        cause: Cause,
        outcome: Outcome,
    ) -> Self {
        let (at, block) = first_part(registry, id, pos);
        let outcome = match outcome {
            // What its first cell holds, as `block`.
            Outcome::Became(to) => Outcome::Became(first_part(registry, to, pos).1),
            other => other,
        };
        let sources = match cause {
            // They begin something, or do not say what they follow from.
            Cause::Placed
            | Cause::Broken
            | Cause::Pressed
            | Cause::Time
            | Cause::Counted
            | Cause::Filled
            | Cause::Matched
            | Cause::Other => Vec::new(),
            _ => vec![at],
        };
        Self {
            at,
            block,
            cause,
            sources,
            rule: None,
            outcome,
        }
    }

    /// The block whose part `id` is at `pos` from now on came there with the push of the one at `mover`.
    pub(crate) fn moved(
        registry: &BlockRegistry,
        (pos, id): (BlockPos, BlockId),
        mover: BlockPos,
    ) -> Self {
        Self {
            sources: vec![mover],
            ..Self::new(registry, (pos, id), Cause::Moved, Outcome::Became(id))
        }
    }

    /// What the block at `pos` makes of `event`, read before anything comes of it: as it is when no rule
    /// answers, and to be given its outcome else ([`Self::with`]). `None`: no block there.
    pub(crate) fn of(
        around: Around<'_>,
        (rules, signals): (&ResponseRules, &SignalRules),
        pos: BlockPos,
        event: Event,
    ) -> Option<Self> {
        let Around {
            world, registry, ..
        } = around;
        let here = (pos, world.block(pos)?);
        let first = |pos| first_cell(world, registry, pos);
        if let Event::Signal(way) | Event::Pulse(way) = event {
            let comes = signals.comes(world, registry, pos, way);
            let cause = comes.map_or(Cause::Event(event), Cause::Signal);
            let mut note = Self::new(registry, here, cause, Outcome::Right);
            // None known: it follows from what this block heard before, if anything.
            if let Some(from) = comes.and_then(|comes| comes.from) {
                note.sources = vec![first(from)];
            }
            return Some(note);
        }
        let explained = rules.explain(around, pos, event);
        let outcome = if explained.unmet.is_empty() {
            Outcome::NoRule
        } else {
            Outcome::Unmet(explained.unmet)
        };
        let mut note = Self::new(registry, here, Cause::Event(event), outcome);
        note.rule = explained.answers;
        // What a player does with their body, or a chunk that comes, follows from nothing noted.
        if matches!(
            event,
            Event::Loaded | Event::SteppedOn | Event::SteppedOff | Event::Entered | Event::Left
        ) {
            note.sources.clear();
        }
        if let Event::Beside(side) | Event::SignalBeside(side) | Event::Told { from: side, .. } =
            event
        {
            let block = standing(world, registry, here.1, pos);
            let cells = match block {
                Ok(Some(block)) => block.cells,
                _ => vec![pos],
            };
            let beside: Vec<BlockPos> = cells.iter().map(|&cell| side.neighbor(cell)).collect();
            note.sources = beside.iter().map(|&at| first(at)).collect();
            // A wire is not noted: what gives it its signal is.
            if matches!(event, Event::SignalBeside(_)) {
                let fed = beside.iter().filter_map(|&at| signals.fed_by(world, at));
                note.sources.extend(fed.map(first));
            }
            note.sources.retain(|&source| source != note.at);
        }
        Some(note)
    }

    /// The same, with what came of it.
    pub(crate) fn with(self, outcome: Outcome) -> Self {
        Self { outcome, ..self }
    }
}

/// Whether `at` is in the box of `half` cells each way around `middle`.
fn within(middle: BlockPos, at: BlockPos, half: i32) -> bool {
    let near = |at: i32, middle: i32| {
        let far = i64::from(at) - i64::from(middle);
        (-i64::from(half)..i64::from(half)).contains(&far)
    };
    near(at.x, middle.x) && near(at.y, middle.y) && near(at.z, middle.z)
}

/// What a frame of edits decided in the boxes watched.
#[derive(Default, Debug)]
pub(crate) struct Notes {
    /// The middles of the boxes: none, and nothing is noted.
    boxes: Vec<BlockPos>,
    list: Vec<Note>,
    /// Those past [`MAX_NOTES`].
    lost: u64,
    /// The records of the frame that a note says already, in order.
    said: Vec<Range<usize>>,
    /// Those before this one were looked at, for what no note says.
    pub looked: usize,
}

impl Notes {
    /// Notes what happens where `trace` is watched, from now on.
    pub(crate) fn follow(&mut self, trace: &MechanismTrace) {
        self.boxes.clear();
        self.boxes
            .extend(trace.watches.iter().map(|watch| watch.middle));
    }

    /// Whether somebody watches some place.
    pub(crate) fn is_on(&self) -> bool {
        !self.boxes.is_empty()
    }

    /// Whether somebody watches `at`.
    pub(crate) fn watches(&self, at: BlockPos) -> bool {
        self.boxes
            .iter()
            .any(|&middle| within(middle, at, WATCHED_HALF))
    }

    pub(crate) fn add(&mut self, note: Note) {
        if self.list.len() < MAX_NOTES {
            self.list.push(note);
        } else {
            self.lost = self.lost.saturating_add(1);
        }
    }

    /// The records `made`, the last there are, are what a note says, watched or not.
    pub(crate) fn say(&mut self, made: Range<usize>) {
        if self.is_on() && !made.is_empty() {
            self.said.push(made);
        }
    }

    /// Whether a note says the record `index`.
    pub(crate) fn says(&self, index: usize) -> bool {
        let after = self.said.partition_point(|made| made.end <= index);
        self.said
            .get(after)
            .is_some_and(|made| made.contains(&index))
    }
}

/// A note kept.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Entry {
    /// Its number, one for the whole run.
    pub number: u64,
    /// The tick of the last time it happened.
    pub tick: u32,
    pub note: Note,
    /// The last entry before it of what it may follow from.
    pub follows: Option<u64>,
    /// How many times in a row the block decided the same.
    pub times: u32,
}

/// What one watches.
#[derive(Debug)]
struct Watch {
    who: Watcher,
    middle: BlockPos,
    /// The tick it was last asked about.
    asked: u32,
    entries: VecDeque<Entry>,
    lost: u64,
}

impl Watch {
    /// The entry `note` follows from. A signal that is gone comes from nowhere: it follows from what gave
    /// the one this block heard before.
    fn followed(&self, note: &Note) -> Option<u64> {
        let gave_before = match note.cause {
            Cause::Signal(Comes { from: None, .. }) => {
                let own = self.entries.iter().rev().map(|entry| &entry.note);
                let mut heard = own.filter(|before| before.at == note.at);
                heard.find_map(|before| match before.cause {
                    Cause::Signal(Comes { from: Some(_), .. }) => Some(before.sources.as_slice()),
                    _ => None,
                })
            }
            _ => None,
        };
        let sources = gave_before.unwrap_or(&note.sources);
        let mut before = self.entries.iter().rev();
        before
            .find(|entry| sources.contains(&entry.note.at) && entry.note.outcome.acts())
            .map(|entry| entry.number)
    }

    /// Whether `note` only says that a block is right after what it made of the same signal: one that
    /// answers is judged again for its own change, which would hide what it did.
    fn is_known(&self, note: &Note) -> bool {
        if note.outcome != Outcome::Right || !matches!(note.cause, Cause::Signal(_)) {
            return false;
        }
        let own = self.entries.iter().rev().map(|entry| &entry.note);
        let mut heard =
            own.filter(|before| before.at == note.at && matches!(before.cause, Cause::Signal(_)));
        heard
            .next()
            .is_some_and(|before| before.cause == note.cause && before.outcome.acts())
    }

    fn add(&mut self, number: u64, now: u32, note: &Note) {
        let last = self
            .entries
            .iter()
            .rposition(|entry| entry.note.at == note.at);
        // One put off at each try is one entry, at the place of its last time.
        if let Some(last) = last
            && self
                .entries
                .get(last)
                .is_some_and(|last| last.note == *note)
            && let Some(mut again) = self.entries.remove(last)
        {
            again.times = again.times.saturating_add(1);
            again.tick = now;
            self.entries.push_back(again);
            return;
        }
        if self.is_known(note) {
            return;
        }
        let follows = self.followed(note);
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.pop_front();
            self.lost = self.lost.saturating_add(1);
        }
        self.entries.push_back(Entry {
            number,
            tick: now,
            note: note.clone(),
            follows,
            times: 1,
        });
    }
}

/// What the mechanisms decided where somebody watches.
#[derive(Component, Default, Debug)]
pub(crate) struct MechanismTrace {
    watches: Vec<Watch>,
    /// The number of the last entry.
    last: u64,
}

impl MechanismTrace {
    /// `who` asks at `now` about the block at `at`, which is watched from then on if it was not. What was
    /// kept stays, and so does the box while `at` is well inside. `false`: [`MAX_WATCHERS`] others watch.
    pub(crate) fn watch(&mut self, who: Watcher, at: BlockPos, now: u32) -> bool {
        self.expire(now);
        if let Some(watch) = self.watches.iter_mut().find(|watch| watch.who == who) {
            watch.asked = now;
            if !within(watch.middle, at, STAYS_HALF) {
                watch.middle = at;
            }
            return true;
        }
        if self.watches.len() >= MAX_WATCHERS {
            return false;
        }
        self.watches.push(Watch {
            who,
            middle: at,
            asked: now,
            entries: VecDeque::new(),
            lost: 0,
        });
        true
    }

    /// `who` watches no more: what was kept goes.
    pub(crate) fn leave(&mut self, who: Watcher) {
        self.watches.retain(|watch| watch.who != who);
    }

    /// Those nobody asked about for long end.
    fn expire(&mut self, now: u32) {
        self.watches
            .retain(|watch| now.saturating_sub(watch.asked) <= WATCH_TICKS);
    }

    /// Keeps what the frame of `now` decided, taken out of `notes`.
    pub(crate) fn take(&mut self, notes: &mut Notes, now: u32) {
        self.expire(now);
        let lost = std::mem::take(&mut notes.lost);
        for watch in &mut self.watches {
            watch.lost = watch.lost.saturating_add(lost);
        }
        for note in notes.list.drain(..) {
            self.last = self.last.saturating_add(1);
            for watch in &mut self.watches {
                if within(watch.middle, note.at, WATCHED_HALF) {
                    watch.add(self.last, now, &note);
                }
            }
        }
    }

    /// What `who` has, the oldest first; empty for one who does not watch.
    pub(crate) fn entries(&self, who: Watcher) -> impl DoubleEndedIterator<Item = &Entry> {
        let watch = self.watches.iter().find(move |watch| watch.who == who);
        watch.into_iter().flat_map(|watch| &watch.entries)
    }

    /// How many entries `who` lost.
    pub(crate) fn lost(&self, who: Watcher) -> u64 {
        let watch = self.watches.iter().find(|watch| watch.who == who);
        watch.map_or(0, |watch| watch.lost)
    }
}

#[cfg(test)]
mod tests;
