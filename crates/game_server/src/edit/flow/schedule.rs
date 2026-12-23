//! Which fluid cells have their turn, and when (step W7, ADR 0047, in the shape of ADR 0052's
//! scheduled events): each chunk's pending cells by due tick, each cell once, at its earliest
//! due. In memory only: a chunk that unloads drops its cells, and the scan of its next load
//! finds them again. Nothing pending costs nothing.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use game_voxel::{BlockPos, ChunkPos, LocalPos};

use super::Contact;

/// Pending chunks looked at per tick: a bound on the bookkeeping, not on the flow. The next
/// tick goes on where it stopped.
const CHUNKS_LOOKED_AT: usize = 1024;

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

/// The chunk at `offset` of `chunk`, `sign` 1 or -1.
fn beyond(chunk: ChunkPos, offset: [i32; 3], sign: i32) -> ChunkPos {
    let [dx, dy, dz] = offset;
    ChunkPos::new(
        chunk.x.saturating_add(dx * sign),
        chunk.y.saturating_add(dy * sign),
        chunk.z.saturating_add(dz * sign),
    )
}

/// The cells waiting for their turn. Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct Schedule {
    /// Never an empty entry.
    chunks: BTreeMap<ChunkPos, Pending>,
    len: usize,
    cursor: Option<ChunkPos>,
    /// Loaded chunks whose sides have not met yet, each pair once: a chunk and which of
    /// [`AHEAD`] the other is. In order, and to find one.
    borders: VecDeque<(ChunkPos, usize)>,
    waiting: BTreeSet<(ChunkPos, usize)>,
    /// Cells of the first border read so far.
    read: usize,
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
        let batch: Vec<ChunkPos> = crate::world::round_robin(&self.chunks, self.cursor)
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

    /// `chunk` entered the world: it is to meet the chunks around it that `meets` accepts.
    pub(crate) fn integrated(&mut self, chunk: ChunkPos, meets: impl Fn(ChunkPos) -> bool) {
        for (index, offset) in AHEAD.into_iter().enumerate() {
            for (sign, side) in [(1, chunk), (-1, beyond(chunk, offset, -1))] {
                let other = beyond(chunk, offset, sign);
                if !meets(other) {
                    continue;
                }
                let border = (side, index);
                if self.waiting.insert(border) {
                    self.borders.push_back(border);
                } else if self.borders.front() == Some(&border) {
                    // It left and came back meanwhile, its turns forgotten: read from the start.
                    self.read = 0;
                }
            }
        }
    }

    /// The next two chunks to meet, until [`Self::met`]. One of them may have left since.
    pub(crate) fn border(&self) -> Option<Border> {
        let &(chunk, index) = self.borders.front()?;
        let offset = AHEAD.get(index).copied()?;
        Some(Border {
            chunk,
            other: beyond(chunk, offset, 1),
            offset,
            read: self.read,
        })
    }

    /// The tick's budget ended inside [`Self::border`]: the next tick goes on from its cell
    /// `read`.
    pub(crate) fn read_up_to(&mut self, read: usize) {
        self.read = read;
    }

    /// [`Self::border`] is done with: read to its end, or one of its chunks left.
    pub(crate) fn met(&mut self) {
        if let Some(border) = self.borders.pop_front() {
            self.waiting.remove(&border);
        }
        self.read = 0;
    }

    /// `chunk` left the world: its cells go. Its borders are passed over when they come.
    pub(crate) fn unloaded(&mut self, chunk: ChunkPos) {
        self.contacts.remove(&chunk);
        if let Some(pending) = self.chunks.remove(&chunk) {
            self.len = self.len.saturating_sub(pending.due.len());
        }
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
        self.borders.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Two chunks meet once whichever loads last, diagonals included.
    #[test]
    fn two_chunks_meet_once() {
        let (a, b) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
        let mut schedule = Schedule::default();
        schedule.integrated(a, |_| false);
        assert_eq!(schedule.borders(), 0);
        schedule.integrated(b, |chunk| chunk == a);
        schedule.integrated(a, |chunk| chunk == b);
        assert_eq!(schedule.borders(), 1);
        schedule.add(at(40, 0, 0), 0);
        schedule.unloaded(b);
        assert_eq!((schedule.borders(), schedule.len()), (1, 0));
        schedule.integrated(b, |chunk| chunk == a);
        let border = Border {
            chunk: a,
            other: b,
            offset: [1, 0, 0],
            read: 0,
        };
        assert_eq!(schedule.border(), Some(border));
        schedule.met();
        assert_eq!(schedule.border(), None);
        schedule.integrated(a, |_| true);
        assert_eq!(schedule.borders(), 26);
        let mut around = BTreeSet::new();
        while let Some(Border { chunk, other, .. }) = schedule.border() {
            assert!(chunk == a || other == a);
            around.insert(if chunk == a { other } else { chunk });
            schedule.met();
        }
        assert_eq!(around.len(), 26);
    }

    /// A border read in several ticks goes on where it stopped, unless one of its chunks came
    /// anew meanwhile: an unload forgot the turns its first cells were given. The next border
    /// starts at its own first cell.
    #[test]
    fn a_border_goes_on_where_it_stopped() {
        let (a, b) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
        let mut schedule = Schedule::default();
        schedule.integrated(b, |chunk| chunk == a);
        schedule.integrated(b, |chunk| chunk == ChunkPos::new(2, 0, 0));
        assert_eq!(schedule.borders(), 2);
        let read = |schedule: &Schedule| schedule.border().map(|border| border.read);
        schedule.read_up_to(700);
        assert_eq!(read(&schedule), Some(700));
        schedule.unloaded(b);
        schedule.integrated(b, |chunk| chunk == a);
        assert_eq!((schedule.borders(), read(&schedule)), (2, Some(0)));
        schedule.read_up_to(700);
        schedule.met();
        assert_eq!((schedule.borders(), read(&schedule)), (1, Some(0)));
    }
}
