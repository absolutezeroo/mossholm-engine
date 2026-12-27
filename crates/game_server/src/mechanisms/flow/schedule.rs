//! Which fluid cells have their turn, and when (ADR 0047, in the shape of ADR 0052's
//! scheduled events): each chunk's pending cells by due tick, each cell once, at its earliest
//! due. In memory only: a chunk that unloads drops its cells, and the scan of its next load
//! finds them again. Nothing pending costs nothing.
//!
//! The borders where two loaded chunks are to meet wait here too, those somebody changed first. A
//! chunk that unloads takes its own with it, and its next load queues them again
//! ([`Schedule::integrated`]), so none waits for a chunk that is gone.

use std::collections::{BTreeMap, BTreeSet};

use bevy::log::warn;
use game_voxel::{BlockPos, ChunkPos, LocalPos};

use super::Contact;

/// Pending chunks looked at per tick: a bound on the bookkeeping, not on the flow. The next
/// tick goes on where it stopped.
const CHUNKS_LOOKED_AT: usize = 1024;

/// Why two loaded chunks are to meet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Meeting {
    /// One of them was changed since it was generated: its fluid may have stopped there.
    Changed,
    /// Both are as generated, by other rules than today's: hardly ever anything to do, and a
    /// whole sea of it. After every [`Meeting::Changed`].
    Generated,
}

/// Half of the 26 chunks around one, by their offset: the other half are these, seen from the
/// other chunk.
const AHEAD: [[i32; 3]; 13] = [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
    [1, 1, 0],
    [1, -1, 0],
    [0, 1, 1],
    [0, 1, -1],
    [1, 0, 1],
    [1, 0, -1],
    [1, 1, 1],
    [1, 1, -1],
    [1, -1, 1],
    [1, -1, -1],
];

/// Two chunks side by side, as one key: a chunk, and which of [`AHEAD`] the other is.
type Pair = (ChunkPos, usize);

/// The chunk at `offset` of `chunk`, `sign` 1 or -1.
fn beyond(chunk: ChunkPos, offset: [i32; 3], sign: i32) -> ChunkPos {
    let [dx, dy, dz] = offset;
    ChunkPos::new(
        chunk.x.saturating_add(dx * sign),
        chunk.y.saturating_add(dy * sign),
        chunk.z.saturating_add(dz * sign),
    )
}

/// The 26 pairs `chunk` is one of, each with the other chunk.
fn pairs(chunk: ChunkPos) -> impl Iterator<Item = (Pair, ChunkPos)> {
    AHEAD
        .into_iter()
        .enumerate()
        .flat_map(move |(index, offset)| {
            let behind = beyond(chunk, offset, -1);
            [
                ((chunk, index), beyond(chunk, offset, 1)),
                ((behind, index), behind),
            ]
        })
}

/// The cells waiting for their turn. Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct Schedule {
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, Pending>,
    len: usize,
    cursor: Option<ChunkPos>,
    /// Loaded chunks whose sides have not met yet, each pair once, by the number it was queued
    /// under ([`Self::queued`]): the changed ones, first, then the generated ones.
    borders: BTreeMap<u64, Pair>,
    generated_borders: BTreeMap<u64, Pair>,
    /// Where each of them waits, and the one being read ([`Self::meeting`]): to find a chunk's
    /// without a look at the others.
    waiting: BTreeMap<Pair, (Meeting, u64)>,
    /// Borders queued since the start.
    queued: u64,
    /// The border being read, taken from its queue, and how many of its cells were.
    meeting: Option<(Pair, usize)>,
    /// Generated borders left out since the start, as many as may wait being there already.
    pub borders_dropped: u64,
    /// Contacts that are to last before they act: each cell's reaction and when it does. The
    /// cell has a turn by then. Never an empty entry.
    contacts: BTreeMap<ChunkPos, BTreeMap<LocalPos, (u16, u32)>>,
}

/// Two chunks that are to meet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Border {
    pub chunk: ChunkPos,
    pub other: ChunkPos,
    /// `other`'s, from `chunk`.
    pub offset: [i32; 3],
    /// Its cells read in the ticks before.
    pub read: usize,
}

/// One chunk's cells, twice: in turn order, and each cell's due. At most one per cell.
#[derive(Default, Debug)]
struct Pending {
    turns: BTreeSet<(u32, LocalPos)>,
    due: BTreeMap<LocalPos, u32>,
}

impl Schedule {
    /// `pos` has its turn at `due`, or earlier if it already had one.
    pub(crate) fn add(&mut self, pos: BlockPos, due: u32) {
        let (chunk, local) = pos.split();
        let pending = self.chunks.entry(chunk).or_default();
        match pending.due.get(&local).copied() {
            Some(sooner) if sooner <= due => return,
            Some(later) => {
                pending.turns.remove(&(later, local));
            }
            None => self.len += 1,
        }
        pending.due.insert(local, due);
        pending.turns.insert((due, local));
    }

    /// What `pos` touches now: a reaction that waits has it a turn once it has lasted, counted
    /// from when the same one began; without one the count is over. Whether it acts at `now`.
    pub(crate) fn touches(&mut self, pos: BlockPos, contact: Option<Contact>, now: u32) -> bool {
        let (chunk, local) = pos.split();
        let Some(contact) = contact.filter(|contact| contact.delay > 0) else {
            if let Some(cells) = self.contacts.get_mut(&chunk) {
                cells.remove(&local);
                if cells.is_empty() {
                    self.contacts.remove(&chunk);
                }
            }
            return contact.is_some();
        };
        let began = (contact.reaction, now.saturating_add(contact.delay));
        let held = self
            .contacts
            .entry(chunk)
            .or_default()
            .entry(local)
            .or_insert(began);
        if held.0 != contact.reaction {
            *held = began;
        }
        let due = held.1;
        if due > now {
            self.add(pos, due);
            return false;
        }
        // The next contact lasts as long, also when this one could not act.
        self.touches(pos, None, now);
        true
    }

    /// The chunks to look at this tick, from the one after the last looked at.
    pub(crate) fn chunks(&mut self) -> Vec<ChunkPos> {
        let batch: Vec<ChunkPos> = crate::round_robin::round_robin(&self.chunks, self.cursor)
            .take(CHUNKS_LOOKED_AT)
            .collect();
        batch
    }

    /// `chunk` had its share of the tick: the next tick starts after it.
    pub(crate) fn served(&mut self, chunk: ChunkPos) {
        self.cursor = Some(chunk);
    }

    /// The next cell of `chunk` whose turn has come at `now`.
    pub(crate) fn next(&mut self, chunk: ChunkPos, now: u32) -> Option<BlockPos> {
        let pending = self.chunks.get_mut(&chunk)?;
        let &(due, local) = pending.turns.first()?;
        if due > now {
            return None;
        }
        pending.turns.pop_first();
        pending.due.remove(&local);
        self.len = self.len.saturating_sub(1);
        if pending.turns.is_empty() {
            self.chunks.remove(&chunk);
        }
        Some(chunk.block(local))
    }

    /// The cells whose turn has come at `now`, at most `most`, chunk after chunk from the one after
    /// the last served.
    pub(crate) fn due(&mut self, now: u32, most: usize) -> Vec<BlockPos> {
        let mut due = Vec::new();
        for chunk in self.chunks() {
            if due.len() >= most {
                break;
            }
            self.served(chunk);
            while due.len() < most
                && let Some(pos) = self.next(chunk, now)
            {
                due.push(pos);
            }
        }
        due
    }

    /// `chunk` entered the world: it is to meet the chunks around it that `meets` accepts. A
    /// generated border that finds `most` of them waiting is left out and counted: its fluid
    /// stays as it was made until one of the two chunks loads again, or something changes near it.
    /// A changed one always waits: there are at most 13 for each loaded chunk.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        most: usize,
        meets: impl Fn(ChunkPos) -> Option<Meeting>,
    ) {
        for (pair, other) in pairs(chunk) {
            let Some(meeting) = meets(other) else {
                continue;
            };
            if self.waiting.contains_key(&pair) {
                continue;
            }
            if meeting == Meeting::Generated && self.generated_borders.len() >= most {
                if self.borders_dropped == 0 {
                    warn!(
                        ?chunk,
                        most,
                        "operator alert: too many borders between generated chunks wait to have \
                         their fluids compared; those past the bound are compared when one of \
                         their chunks loads again (see `max_waiting_fluid_borders`)"
                    );
                }
                self.borders_dropped = self.borders_dropped.saturating_add(1);
                continue;
            }
            let number = self.queued;
            self.queued = self.queued.saturating_add(1);
            self.waiting.insert(pair, (meeting, number));
            self.queue(meeting).insert(number, pair);
        }
    }

    fn queue(&mut self, meeting: Meeting) -> &mut BTreeMap<u64, Pair> {
        match meeting {
            Meeting::Changed => &mut self.borders,
            Meeting::Generated => &mut self.generated_borders,
        }
    }

    /// The two chunks to meet, until [`Self::met`]: one begun is finished before another, even
    /// before a changed one. Both chunks are loaded: one that leaves takes its borders with it.
    pub(crate) fn border(&mut self) -> Option<Border> {
        if self.meeting.is_none() {
            let (_, next) = self
                .borders
                .pop_first()
                .or_else(|| self.generated_borders.pop_first())?;
            self.meeting = Some((next, 0));
        }
        let ((chunk, index), read) = self.meeting?;
        let offset = AHEAD.get(index).copied()?;
        Some(Border {
            chunk,
            other: beyond(chunk, offset, 1),
            offset,
            read,
        })
    }

    /// The tick's budget ended inside [`Self::border`]: the next tick goes on from its cell
    /// `read`.
    pub(crate) fn read_up_to(&mut self, read: usize) {
        if let Some((_, read_so_far)) = &mut self.meeting {
            *read_so_far = read;
        }
    }

    /// [`Self::border`] is done with.
    pub(crate) fn met(&mut self) {
        if let Some((border, _)) = self.meeting.take() {
            self.waiting.remove(&border);
        }
    }

    /// `chunk` left the world: its cells go, and its borders, the one being read too. Its next
    /// load finds them again, and they are read from the start: the turns their first cells were
    /// given here are forgotten. The cost is 26 lookups, however many borders wait.
    pub(crate) fn unloaded(&mut self, chunk: ChunkPos) {
        for (pair, _) in pairs(chunk) {
            let Some((meeting, number)) = self.waiting.remove(&pair) else {
                continue;
            };
            self.queue(meeting).remove(&number);
            if self.meeting.is_some_and(|(under_way, _)| under_way == pair) {
                self.meeting = None;
            }
        }
        self.contacts.remove(&chunk);
        if let Some(pending) = self.chunks.remove(&chunk) {
            self.len = self.len.saturating_sub(pending.due.len());
        }
    }

    /// How many ticks past its turn the one that has waited longest is, at `now`. Not in the metrics:
    /// what waits where no player is near is not late, and only the tests know that all is watched.
    #[cfg(test)]
    pub(crate) fn overdue(&self, now: u32) -> u32 {
        let first = |waiting: &Pending| waiting.turns.first().map(|turn| turn.0);
        let soonest = self.chunks.values().filter_map(first).min();
        soonest.map_or(0, |due| now.saturating_sub(due))
    }

    /// Cells waiting for their turn.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Borders waiting to be met.
    #[must_use]
    pub fn borders(&self) -> usize {
        self.borders.len() + self.generated_borders.len() + usize::from(self.meeting.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bound on the generated borders that none of these reaches.
    const MANY: usize = 1000;

    fn at(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos::new(x, y, z)
    }

    /// A cell has one turn, its earliest; turns come in due order, then cell order.
    #[test]
    fn a_cell_waits_once_for_its_earliest_turn() {
        let mut schedule = Schedule::default();
        schedule.add(at(1, 1, 1), 9);
        schedule.add(at(2, 1, 1), 5);
        schedule.add(at(1, 1, 1), 4);
        schedule.add(at(1, 1, 1), 7);
        assert_eq!(schedule.len(), 2);
        let chunk = ChunkPos::new(0, 0, 0);
        assert_eq!(schedule.next(chunk, 3), None);
        assert_eq!(schedule.next(chunk, 5), Some(at(1, 1, 1)));
        assert_eq!(schedule.next(chunk, 5), Some(at(2, 1, 1)));
        assert_eq!(schedule.next(chunk, 99), None);
        assert!(schedule.is_empty() && schedule.chunks().is_empty());
    }

    /// A contact counts from when it began, whatever else gives the cell a turn, and starts
    /// over once broken or become another.
    #[test]
    fn a_contact_lasts_before_it_acts() {
        let contact = |reaction, delay| Some(Contact { reaction, delay });
        let mut schedule = Schedule::default();
        let pos = at(1, 1, 1);
        assert!(schedule.touches(pos, contact(0, 0), 5), "no delay");
        assert!(schedule.is_empty() && schedule.contacts.is_empty());
        assert!(!schedule.touches(pos, contact(0, 10), 5));
        assert!(!schedule.touches(pos, contact(0, 10), 14));
        assert_eq!(schedule.next(pos.chunk(), 14), None);
        assert_eq!(schedule.next(pos.chunk(), 15), Some(pos));
        assert!(schedule.touches(pos, contact(0, 10), 15));
        assert!(!schedule.touches(pos, contact(1, 10), 16), "another");
        assert!(!schedule.touches(pos, None, 17));
        assert!(schedule.contacts.is_empty());
        assert!(!schedule.touches(pos, contact(1, 10), 26), "it began anew");
        schedule.unloaded(pos.chunk());
        assert!(schedule.is_empty() && schedule.contacts.is_empty());
    }

    /// Chunks are served in turn, whatever one of them holds.
    #[test]
    fn the_next_tick_starts_after_the_last_chunk_served() {
        let mut schedule = Schedule::default();
        for x in 0..3 {
            schedule.add(at(x * 32, 0, 0), 0);
        }
        let first = schedule.chunks();
        assert_eq!(first.len(), 3);
        schedule.served(first[0]);
        assert_eq!(schedule.chunks(), [first[1], first[2], first[0]]);
    }

    /// What somebody changed does not wait behind a sea nobody touched (a world whose content
    /// changed): failed before, in the order they were loaded.
    #[test]
    fn changed_chunks_meet_before_the_generated_ones() {
        let (sea, flood) = (ChunkPos::new(0, 0, 0), ChunkPos::new(9, 0, 0));
        let mut schedule = Schedule::default();
        schedule.integrated(sea, MANY, |_| Some(Meeting::Generated));
        schedule.integrated(flood, MANY, |_| Some(Meeting::Changed));
        assert_eq!(schedule.borders(), 52);
        let next = |schedule: &mut Schedule| {
            let border = schedule.border()?;
            schedule.met();
            Some(border.chunk == flood || border.other == flood)
        };
        let met: Vec<bool> = std::iter::from_fn(|| next(&mut schedule)).collect();
        assert_eq!(met, [vec![true; 26], vec![false; 26]].concat());
    }

    /// Two chunks meet once whichever loads last, diagonals included.
    #[test]
    fn two_chunks_meet_once() {
        let (a, b) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
        let mut schedule = Schedule::default();
        schedule.integrated(a, MANY, |_| None);
        assert_eq!(schedule.borders(), 0);
        let with = |one| move |chunk| (chunk == one).then_some(Meeting::Changed);
        schedule.integrated(b, MANY, with(a));
        schedule.integrated(a, MANY, with(b));
        assert_eq!(schedule.borders(), 1);
        schedule.add(at(40, 0, 0), 0);
        schedule.unloaded(b);
        assert_eq!((schedule.borders(), schedule.len()), (0, 0));
        schedule.integrated(b, MANY, with(a));
        let border = Border {
            chunk: a,
            other: b,
            offset: [1, 0, 0],
            read: 0,
        };
        assert_eq!(schedule.border(), Some(border));
        assert_eq!(schedule.borders(), 1, "until it is met");
        schedule.met();
        assert_eq!((schedule.border(), schedule.borders()), (None, 0));
        schedule.integrated(a, MANY, |_| Some(Meeting::Changed));
        assert_eq!(schedule.borders(), 26);
        let mut around = BTreeSet::new();
        while let Some(Border { chunk, other, .. }) = schedule.border() {
            assert!(chunk == a || other == a);
            around.insert(if chunk == a { other } else { chunk });
            schedule.met();
        }
        assert_eq!(around.len(), 26);
    }

    /// A chunk that leaves takes its borders with it, whatever else waits: a player who travels
    /// leaves nothing behind to go through first. Failed before: each stayed until its turn.
    #[test]
    fn a_chunk_that_leaves_takes_its_borders() {
        let chunk = |x| ChunkPos::new(x, 0, 0);
        let mut schedule = Schedule::default();
        for x in 0..500 {
            // Both queues, in turn.
            let meeting = if x % 2 == 0 {
                Meeting::Changed
            } else {
                Meeting::Generated
            };
            schedule.integrated(chunk(x), MANY, |other| {
                (other == chunk(x - 1)).then_some(meeting)
            });
            schedule.unloaded(chunk(x - 3));
            assert!(schedule.borders() <= 2, "chunk {x}");
        }
        assert_eq!(schedule.waiting.len(), 2);
        // The two between the three still there, the changed one first.
        let next = |schedule: &mut Schedule| {
            let border = schedule.border()?;
            schedule.met();
            Some([border.chunk, border.other])
        };
        let met: Vec<_> = std::iter::from_fn(|| next(&mut schedule)).collect();
        assert_eq!(met, [[chunk(497), chunk(498)], [chunk(498), chunk(499)]]);
        assert!(schedule.waiting.is_empty());
    }

    /// As many generated borders wait as may, the others counted; what somebody changed waits
    /// whatever the generated ones do, and a border left out comes back with its chunk.
    #[test]
    fn the_generated_borders_are_bounded_and_the_changed_ones_never_left_out() {
        let (sea, flood) = (ChunkPos::new(0, 0, 0), ChunkPos::new(9, 0, 0));
        let counts = |schedule: &Schedule| (schedule.borders(), schedule.borders_dropped);
        let mut schedule = Schedule::default();
        schedule.integrated(sea, 10, |_| Some(Meeting::Generated));
        assert_eq!(counts(&schedule), (10, 16));
        schedule.integrated(flood, 10, |_| Some(Meeting::Changed));
        assert_eq!(counts(&schedule), (36, 16));
        let first = schedule.border().unwrap();
        assert!([first.chunk, first.other].contains(&flood));
        schedule.unloaded(sea);
        assert_eq!(counts(&schedule), (26, 16));
        schedule.integrated(sea, 26, |_| Some(Meeting::Generated));
        assert_eq!(counts(&schedule), (52, 16));
    }

    /// A border read in several ticks goes on where it stopped, unless one of its chunks came
    /// anew meanwhile: an unload forgot the turns its first cells were given. The next border
    /// starts at its own first cell.
    #[test]
    fn a_border_goes_on_where_it_stopped() {
        let (a, b) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
        let mut schedule = Schedule::default();
        let with = |one| move |chunk| (chunk == one).then_some(Meeting::Generated);
        let arrives = |schedule: &mut Schedule| {
            schedule.integrated(b, MANY, with(a));
            schedule.integrated(b, MANY, with(ChunkPos::new(2, 0, 0)));
        };
        arrives(&mut schedule);
        assert_eq!(schedule.borders(), 2);
        let read = |schedule: &mut Schedule| schedule.border().map(|border| border.read);
        assert_eq!(read(&mut schedule), Some(0));
        schedule.read_up_to(700);
        assert_eq!(read(&mut schedule), Some(700));
        schedule.unloaded(b);
        assert_eq!((schedule.borders(), read(&mut schedule)), (0, None));
        arrives(&mut schedule);
        assert_eq!(schedule.borders(), 2);
        assert_eq!(read(&mut schedule), Some(0));
        schedule.read_up_to(700);
        schedule.met();
        assert_eq!((schedule.borders(), read(&mut schedule)), (1, Some(0)));
        // A changed one that comes meanwhile starts at its first cell, and never at this one's.
        schedule.read_up_to(300);
        let flood = ChunkPos::new(9, 0, 0);
        schedule.integrated(flood, MANY, |chunk| {
            (chunk == ChunkPos::new(10, 0, 0)).then_some(Meeting::Changed)
        });
        assert_eq!(read(&mut schedule), Some(300), "what is begun is finished");
        schedule.met();
        let next = schedule.border().unwrap();
        assert_eq!((next.chunk, next.read), (flood, 0));
    }
}
