//! The increase's working set (the remedy ADR 0042's amendment named for the worst arrival,
//! a chunk made only of emitters: 67 ms when every cell went through the chunk map): the chunks
//! a spread reaches, each copied once into a plain array of levels with its cells beside it,
//! slots found from a cell's neighbour by index arithmetic (a chunk's six face neighbours
//! remembered), and every changed chunk written back once at the end. The rule is the
//! engine's (`sent`, the falling sky); only where levels live during the spread changes.

use std::sync::Arc;

use super::{Buckets, Channel, ChunkLightCells, LAST, LightWorld, SIDE};
use crate::emission::MAX_LIGHT_LEVEL;
use crate::light::region::{LightCell, SKY, emission_channel, sent};
use crate::spatial::coords::{BlockPos, CHUNK_VOLUME, ChunkPos, LocalPos};
use crate::spatial::raycast::Face;

/// The cells of a chunk a spread has read this many times are read all at once (a uniform
/// chunk is one cell; a paletted one a table per palette entry): a spread reads few of most
/// chunks' cells, and copying them all costs more than it saves, but a large one (a chunk of
/// emitters lighting its neighbours) reads them tens of thousands of times.
const CELLS_AT: u32 = 4096;

/// No slot known yet (a face neighbour not looked up).
const UNKNOWN: u16 = u16::MAX;

/// One chunk of the window.
struct Slot {
    pos: ChunkPos,
    /// Its levels in the channel, one per cell in storage order; `None`: a chunk not held
    /// (light stops there, as it does at a missing chunk).
    levels: Option<Vec<u8>>,
    /// Its cells once read whole (past [`CELLS_AT`] reads), and the reads until then.
    cells: Option<ChunkLightCells>,
    reads: u32,
    /// Its face neighbours' slots (`Face as usize`), [`UNKNOWN`] until looked up.
    faces: [u16; 6],
    /// Whether a level changed.
    dirty: bool,
    /// The chunks whose padded sample (the chunk and one cell beyond) holds a changed cell:
    /// one bit per neighbourhood offset, `(dx + 1) + 3 (dz + 1) + 9 (dy + 1)`.
    reach: u32,
}

/// The chunks an increase reached, and its queue: one list of `(slot, index)` per level.
struct Window {
    slots: Vec<Slot>,
    queue: [Vec<(u16, u16)>; 16],
}

/// Cell `index`'s local coordinates (storage order: x, then z, then y).
const fn coordinates(index: usize) -> (usize, usize, usize) {
    (index % SIDE, index / (SIDE * SIDE), (index / SIDE) % SIDE)
}

/// The neighbour of cell `(x, y, z)` across `face`: its index, in the same chunk (`true`) or
/// the one across that face (`false`, the index wrapped onto it).
const fn step(face: Face, x: usize, y: usize, z: usize) -> (usize, bool) {
    let last = LAST as usize;
    let (x, y, z, inside) = match face {
        Face::NegX if x == 0 => (last, y, z, false),
        Face::NegX => (x - 1, y, z, true),
        Face::PosX if x == last => (0, y, z, false),
        Face::PosX => (x + 1, y, z, true),
        Face::NegY if y == 0 => (x, last, z, false),
        Face::NegY => (x, y - 1, z, true),
        Face::PosY if y == last => (x, 0, z, false),
        Face::PosY => (x, y + 1, z, true),
        Face::NegZ if z == 0 => (x, y, last, false),
        Face::NegZ => (x, y, z - 1, true),
        Face::PosZ if z == last => (x, y, 0, false),
        Face::PosZ => (x, y, z + 1, true),
    };
    (x + z * SIDE + y * SIDE * SIDE, inside)
}

/// Queues `pos` at `level` (one bucket per level).
fn push_pos(buckets: &mut Buckets, pos: BlockPos, level: u8) {
    if let Some(bucket) = buckets.get_mut(usize::from(level)) {
        bucket.push(pos);
    }
}

/// The neighbourhood offsets whose padded sample holds cell `(x, y, z)`, as [`Slot::reach`]
/// bits.
fn reach_bits(x: usize, y: usize, z: usize) -> u32 {
    let last = LAST as usize;
    let range = |coordinate: usize| match coordinate {
        0 => 0..=1,
        c if c == last => 1..=2,
        _ => 1..=1,
    };
    let mut bits = 0;
    for dy in range(y) {
        for dz in range(z) {
            for dx in range(x) {
                bits |= 1 << (dx + 3 * dz + 9 * dy);
            }
        }
    }
    bits
}

impl Window {
    /// The slot of chunk `pos`, made on first use from the world's light.
    fn slot(&mut self, world: &LightWorld, pos: ChunkPos, channel: usize) -> u16 {
        if let Some(found) = self.slots.iter().position(|slot| slot.pos == pos) {
            return u16::try_from(found).unwrap_or(UNKNOWN);
        }
        let levels = world.channel(pos, channel).map(|held| match held {
            Channel::Uniform(level) => vec![*level; CHUNK_VOLUME],
            Channel::Nibbles(nibbles) => nibbles
                .iter()
                .flat_map(|byte| [byte & 0xf, byte >> 4])
                .collect(),
        });
        self.slots.push(Slot {
            pos,
            levels,
            cells: None,
            reads: 0,
            faces: [UNKNOWN; 6],
            dirty: false,
            reach: 0,
        });
        u16::try_from(self.slots.len() - 1).unwrap_or(UNKNOWN)
    }

    /// The slot across `face` of slot `slot`.
    fn across(&mut self, world: &LightWorld, slot: u16, face: Face, channel: usize) -> u16 {
        let Some(known) = self.slots.get(usize::from(slot)) else {
            return UNKNOWN;
        };
        let cached = known.faces[face as usize];
        if cached != UNKNOWN {
            return cached;
        }
        let pos = known.pos.adjacent(face);
        let found = self.slot(world, pos, channel);
        if let Some(known) = self.slots.get_mut(usize::from(slot)) {
            known.faces[face as usize] = found;
        }
        found
    }

    fn level(&self, slot: u16, index: usize) -> Option<u8> {
        self.slots
            .get(usize::from(slot))?
            .levels
            .as_ref()?
            .get(index)
            .copied()
    }

    /// What light needs of cell `index` of slot `slot`: read one at a time from `source`,
    /// then from the chunk's cells read whole once it was read [`CELLS_AT`] times.
    fn cell(
        &mut self,
        source: &mut impl super::CellSource,
        slot: u16,
        index: usize,
    ) -> Option<LightCell> {
        let held = self.slots.get_mut(usize::from(slot))?;
        if let Some(cells) = &held.cells {
            return cells.get(index);
        }
        held.reads = held.reads.saturating_add(1);
        if held.reads >= CELLS_AT {
            held.cells = source.chunk_cells(held.pos);
            if let Some(cells) = &held.cells {
                return cells.get(index);
            }
        }
        let pos = self.pos(slot, index)?;
        source.cell(pos)
    }

    /// The world position of cell `index` of slot `slot`.
    fn pos(&self, slot: u16, index: usize) -> Option<BlockPos> {
        let held = self.slots.get(usize::from(slot))?;
        let local = LocalPos::from_index(u16::try_from(index).ok()?)?;
        Some(held.pos.block(local))
    }

    fn set(&mut self, slot: u16, index: usize, level: u8) {
        let Some(held) = self.slots.get_mut(usize::from(slot)) else {
            return;
        };
        if let Some(entry) = held
            .levels
            .as_mut()
            .and_then(|levels| levels.get_mut(index))
        {
            *entry = level;
            held.dirty = true;
            let (x, y, z) = coordinates(index);
            held.reach |= reach_bits(x, y, z);
        }
    }

    fn push(&mut self, slot: u16, index: usize, level: u8) {
        if let (Some(list), Ok(index)) =
            (self.queue.get_mut(usize::from(level)), u16::try_from(index))
        {
            list.push((slot, index));
        }
    }
}

impl LightWorld {
    /// Spreads the light of the cells in `buckets` (each at the level of its bucket) in
    /// `channel`, through the window (module doc): the same result as raising one cell at a
    /// time through the chunk map.
    pub(super) fn increase_windowed(
        &mut self,
        source: &mut impl super::CellSource,
        channel: usize,
        buckets: &mut Buckets,
    ) {
        let mut window = Window {
            slots: Vec::new(),
            queue: Default::default(),
        };
        for (level, bucket) in buckets.iter_mut().enumerate() {
            for pos in bucket.drain(..) {
                let (chunk, local) = pos.split();
                let slot = window.slot(self, chunk, channel);
                let level = u8::try_from(level).unwrap_or(0);
                window.push(slot, local.index(), level);
            }
        }
        for level in (1..=MAX_LIGHT_LEVEL).rev() {
            while let Some((slot, index)) =
                window.queue.get_mut(usize::from(level)).and_then(Vec::pop)
            {
                let index = usize::from(index);
                if window.level(slot, index) != Some(level) {
                    continue;
                }
                let Some(cell) = window.cell(source, slot, index) else {
                    continue;
                };
                let (x, y, z) = coordinates(index);
                for face in Face::ALL {
                    let (next, inside) = step(face, x, y, z);
                    let next_slot = if inside {
                        slot
                    } else {
                        window.across(self, slot, face, channel)
                    };
                    let Some(there) = window.level(next_slot, next) else {
                        continue;
                    };
                    // The most it could send: its level falling (15, or between capped cells),
                    // one less elsewhere.
                    let most = if channel == SKY && face == Face::NegY {
                        level
                    } else {
                        level - 1
                    };
                    if there >= most {
                        continue;
                    }
                    let Some(next_cell) = window.cell(source, next_slot, next) else {
                        continue;
                    };
                    let sent = sent(cell, next_cell, face, channel, level);
                    if sent > there {
                        window.set(next_slot, next, sent);
                        window.push(next_slot, next, sent);
                    }
                }
            }
        }
        self.write_back(window, channel);
    }

    /// From each cell of `removal` (cleared, with the level it had), clears the neighbours
    /// whose light could have come from it and their own seed does not explain (their seed
    /// put back and queued), queueing the others in `buckets` to flood back: `clear_from`'s
    /// rule, through the window.
    pub(super) fn decrease_windowed(
        &mut self,
        source: &mut impl super::CellSource,
        channel: usize,
        removal: Vec<(BlockPos, u8)>,
        buckets: &mut Buckets,
    ) {
        let mut window = Window {
            slots: Vec::new(),
            queue: Default::default(),
        };
        let mut stack: Vec<(u16, u16, u8)> = removal
            .into_iter()
            .filter_map(|(pos, level)| {
                let (chunk, local) = pos.split();
                let slot = window.slot(self, chunk, channel);
                Some((slot, u16::try_from(local.index()).ok()?, level))
            })
            .collect();
        while let Some((slot, index, level)) = stack.pop() {
            let index = usize::from(index);
            let Some(cell) = window.cell(source, slot, index) else {
                continue;
            };
            let (x, y, z) = coordinates(index);
            for face in Face::ALL {
                let (next, inside) = step(face, x, y, z);
                let next_slot = if inside {
                    slot
                } else {
                    window.across(self, slot, face, channel)
                };
                let Some(there) = window.level(next_slot, next) else {
                    continue;
                };
                let Some(next_cell) = window.cell(source, next_slot, next) else {
                    continue;
                };
                if there == 0 {
                    continue;
                }
                let Some(next_pos) = window.pos(next_slot, next) else {
                    continue;
                };
                let seed = self.seed(next_pos, next_cell, channel);
                let could = sent(cell, next_cell, face, channel, level);
                if seed < there && could > 0 && there <= could {
                    window.set(next_slot, next, 0);
                    if let Ok(queued) = u16::try_from(next) {
                        stack.push((next_slot, queued, there));
                    }
                    if seed > 0 {
                        window.set(next_slot, next, seed);
                        push_pos(buckets, next_pos, seed);
                    }
                } else {
                    push_pos(buckets, next_pos, there);
                }
            }
        }
        self.write_back(window, channel);
    }

    /// The emitters of chunk `pos` (just arrived, dark), whose cells are `cells`, light their
    /// own cells in `channel`, all levels set at once; only those that can raise a neighbour
    /// go into `buckets` (a cell inside the chunk whose six neighbours already emit at least
    /// one level less than it sends nothing: levels only grow), so a chunk of emitters spreads
    /// from its border, not from its 32,768 cells.
    pub(super) fn seed_chunk(
        &mut self,
        pos: ChunkPos,
        cells: &ChunkLightCells,
        channel: usize,
        buckets: &mut Buckets,
    ) {
        let seed = |index: usize| {
            cells
                .get(index)
                .map_or(0, |cell| emission_channel(cell.emission, channel))
        };
        let seeds: Vec<u8> = (0..CHUNK_VOLUME).map(seed).collect();
        if seeds.iter().all(|&level| level == 0) {
            return;
        }
        if let Some(held) = self
            .chunks
            .get_mut(&pos)
            .and_then(|light| Arc::make_mut(light).channels.get_mut(channel))
        {
            *held = Channel::from_levels(&seeds);
        }
        self.touched.insert(pos);
        let mut reach = 0;
        for (index, &level) in seeds.iter().enumerate() {
            if level == 0 {
                continue;
            }
            let (x, y, z) = coordinates(index);
            reach |= reach_bits(x, y, z);
            let raises = Face::ALL.into_iter().any(|face| {
                let (next, inside) = step(face, x, y, z);
                !inside || seeds.get(next).is_none_or(|&there| there < level - 1)
            });
            if raises && let Some(local) = u16::try_from(index).ok().and_then(LocalPos::from_index)
            {
                push_pos(buckets, pos.block(local), level);
            }
        }
        self.mark_changed(pos, reach);
    }

    /// Writes each changed chunk's levels back, once, and records the meshes they change.
    fn write_back(&mut self, window: Window, channel: usize) {
        for slot in window.slots {
            let (true, Some(levels)) = (slot.dirty, slot.levels) else {
                continue;
            };
            if let Some(held) = self
                .chunks
                .get_mut(&slot.pos)
                .and_then(|light| Arc::make_mut(light).channels.get_mut(channel))
            {
                *held = Channel::from_levels(&levels);
                self.touched.insert(slot.pos);
            }
            self.mark_changed(slot.pos, slot.reach);
        }
    }

    /// Records the meshes whose padded sample holds a changed cell of chunk `pos` (`reach`:
    /// [`Slot::reach`]'s bits).
    fn mark_changed(&mut self, pos: ChunkPos, reach: u32) {
        for dy in -1..=1_i32 {
            for dz in -1..=1_i32 {
                for dx in -1..=1_i32 {
                    let bit = (dx + 1) + 3 * (dz + 1) + 9 * (dy + 1);
                    if reach & (1 << bit) != 0 {
                        self.changed.insert(pos.offset(dx, dy, dz));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The index arithmetic agrees with `LocalPos` and `Face::neighbor`, across borders too.
    #[test]
    fn a_step_is_the_neighbouring_cell() {
        let pos = ChunkPos::new(-1, 2, 0);
        for local in [
            LocalPos::new(0, 0, 0),
            LocalPos::new(31, 31, 31),
            LocalPos::new(5, 0, 31),
            LocalPos::new(17, 9, 3),
        ]
        .into_iter()
        .flatten()
        {
            let (x, y, z) = coordinates(local.index());
            assert_eq!(
                (x, y, z),
                (
                    usize::from(local.x()),
                    usize::from(local.y()),
                    usize::from(local.z())
                )
            );
            for face in Face::ALL {
                let (index, inside) = step(face, x, y, z);
                let expected = face.neighbor(pos.block(local));
                let (chunk, there) = expected.split();
                assert_eq!(index, there.index(), "{local:?} {face:?}");
                assert_eq!(inside, chunk == pos, "{local:?} {face:?}");
                if !inside {
                    assert_eq!(chunk, pos.adjacent(face));
                }
            }
        }
    }

    /// A changed cell marks its own chunk and those across each border it lies on.
    #[test]
    fn a_corner_cell_reaches_eight_chunks() {
        assert_eq!(reach_bits(5, 5, 5).count_ones(), 1);
        assert_eq!(reach_bits(0, 5, 5).count_ones(), 2);
        assert_eq!(reach_bits(0, 31, 5).count_ones(), 4);
        assert_eq!(reach_bits(31, 0, 0).count_ones(), 8);
        assert_eq!(reach_bits(5, 5, 5), 1 << 13, "the centre bit");
    }
}
