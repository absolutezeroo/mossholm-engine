//! The client's light, kept per chunk (ADR 0042 amendment of 2026-12-20): computed once when a
//! chunk arrives and changed only where blocks change, always equal to [`flood_light`] over
//! the loaded chunks (a cell of a chunk not loaded counts as [`LightCell::BLOCKING`]).
//!
//! Three events change it: [`LightWorld::arrive`] (the chunk's emitters flood out, its
//! neighbours' border light floods in: light only grows, since its cells were blocking while
//! unknown), [`LightWorld::change`] (one cell's blocks changed: every cell whose light could
//! have come through it is cleared, then the light that remains floods back, Starlight's
//! decrease then increase), and [`LightWorld::leave`] (its cells become unknown: the light its
//! neighbours received through it is cleared the same way). Only the block channels run until
//! step L5 brings the open sky; the sky channel stays dark.
//!
//! [`flood_light`]: super::flood_light

use std::collections::{BTreeMap, BTreeSet};

use super::MAX_LIGHT_LEVEL;
use super::region::{Light, LightCell, emission_channel, sent};
use crate::spatial::coords::{BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, LocalPos};
use crate::spatial::raycast::Face;

/// The channels the engine runs: red, green, blue (the sky waits for step L5).
const BLOCK_CHANNELS: usize = 3;

/// Where the engine reads cells: what light needs of each, `None` for a cell of a chunk not
/// loaded. The engine never reads past the chunks it holds and their face neighbours.
pub trait LightSource {
    fn cell(&self, pos: BlockPos) -> Option<LightCell>;
}

/// One channel of a chunk: one level for the whole chunk, or a level per cell (two a byte,
/// storage index order, the low nibble first).
#[derive(Clone, PartialEq, Eq, Debug)]
enum Channel {
    Uniform(u8),
    Nibbles(Box<[u8; CHUNK_VOLUME / 2]>),
}

impl Channel {
    fn get(&self, index: usize) -> u8 {
        match self {
            Self::Uniform(level) => *level,
            Self::Nibbles(nibbles) => nibbles.get(index / 2).map_or(0, |byte| {
                if index.is_multiple_of(2) {
                    byte & 0xf
                } else {
                    byte >> 4
                }
            }),
        }
    }

    fn set(&mut self, index: usize, level: u8) {
        if let Self::Uniform(uniform) = *self {
            if uniform == level {
                return;
            }
            *self = Self::Nibbles(Box::new([uniform | uniform << 4; CHUNK_VOLUME / 2]));
        }
        if let Self::Nibbles(nibbles) = self
            && let Some(byte) = nibbles.get_mut(index / 2)
        {
            *byte = if index.is_multiple_of(2) {
                (*byte & 0xf0) | level
            } else {
                (*byte & 0x0f) | level << 4
            };
        }
    }

    /// Back to one level when every cell has the same.
    fn compact(&mut self) {
        if let Self::Nibbles(nibbles) = self
            && let Some(&first) = nibbles.first()
            && first & 0xf == first >> 4
            && nibbles.iter().all(|byte| *byte == first)
        {
            *self = Self::Uniform(first & 0xf);
        }
    }
}

/// A chunk's light: its four channels (red, green, blue, sky).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChunkLight {
    channels: [Channel; 4],
}

impl ChunkLight {
    fn dark() -> Self {
        Self {
            channels: std::array::from_fn(|_| Channel::Uniform(0)),
        }
    }

    /// The light of the cell at `local`.
    #[must_use]
    pub fn get(&self, local: LocalPos) -> Light {
        self.channels
            .each_ref()
            .map(|channel| channel.get(local.index()))
    }

    /// The bytes it keeps for its channels (a uniform one counts as one byte).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.channels
            .iter()
            .map(|channel| match channel {
                Channel::Uniform(_) => 0,
                Channel::Nibbles(_) => CHUNK_VOLUME / 2,
            })
            .sum()
    }
}

/// The light of every loaded chunk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LightWorld {
    chunks: BTreeMap<ChunkPos, ChunkLight>,
    /// The chunks the event in progress changed, compacted when it ends.
    touched: BTreeSet<ChunkPos>,
}

/// Cells to raise, one list per level (drained from 15 down).
type Buckets = [Vec<BlockPos>; 16];

impl LightWorld {
    /// The light of chunk `pos`, if it is held.
    #[must_use]
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkLight> {
        self.chunks.get(&pos)
    }

    /// The light of cell `pos`; `None` when its chunk is not held.
    #[must_use]
    pub fn light(&self, pos: BlockPos) -> Option<Light> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk).map(|light| light.get(local))
    }

    /// How many chunks it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// Whether it holds no chunk.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    fn level(&self, pos: BlockPos, channel: usize) -> Option<u8> {
        let (chunk, local) = pos.split();
        let light = self.chunks.get(&chunk)?;
        light.channels.get(channel).map(|c| c.get(local.index()))
    }

    fn set_level(&mut self, pos: BlockPos, channel: usize, level: u8) {
        let (chunk, local) = pos.split();
        if let Some(c) = self
            .chunks
            .get_mut(&chunk)
            .and_then(|light| light.channels.get_mut(channel))
        {
            c.set(local.index(), level);
            self.touched.insert(chunk);
        }
    }

    /// Compacts every chunk the event changed.
    fn compact_touched(&mut self) {
        for pos in std::mem::take(&mut self.touched) {
            if let Some(light) = self.chunks.get_mut(&pos) {
                for channel in &mut light.channels {
                    channel.compact();
                }
            }
        }
    }

    /// Chunk `pos` arrived, its blocks readable through `source`: its light flows out, its
    /// neighbours' flows in. Already held: nothing.
    pub fn arrive(&mut self, pos: ChunkPos, source: &impl LightSource) {
        if self.chunks.contains_key(&pos) {
            return;
        }
        self.chunks.insert(pos, ChunkLight::dark());
        for channel in 0..BLOCK_CHANNELS {
            let mut buckets = Buckets::default();
            for local in LocalPos::all() {
                let cell = pos.block(local);
                let seed = source
                    .cell(cell)
                    .map_or(0, |c| emission_channel(c.emission, channel));
                if seed > 0 {
                    self.set_level(cell, channel, seed);
                    push(&mut buckets, cell, seed);
                }
            }
            // The border cells of held neighbours send their light in.
            for face in Face::ALL {
                for cell in face_cells(pos, face) {
                    let beyond = face.neighbor(cell);
                    if let Some(level) = self.level(beyond, channel)
                        && level > 0
                    {
                        push(&mut buckets, beyond, level);
                    }
                }
            }
            self.increase(source, channel, &mut buckets);
        }
        self.compact_touched();
    }

    /// The cell at `pos` changed from `old` to what `source` now reads there: every cell
    /// whose light could have come through it is cleared, then the light that remains, and
    /// the cell's own, floods back. Outside the held chunks: nothing.
    pub fn change(&mut self, pos: BlockPos, old: LightCell, source: &impl LightSource) {
        if self.level(pos, 0).is_none() {
            return;
        }
        let new = source.cell(pos).unwrap_or(LightCell::BLOCKING);
        for channel in 0..BLOCK_CHANNELS {
            let mut buckets = Buckets::default();
            let mut removal = Vec::new();
            let before = self.level(pos, channel).unwrap_or(0);
            self.set_level(pos, channel, 0);
            self.clear_around(
                pos,
                old,
                before,
                channel,
                source,
                &mut removal,
                &mut buckets,
            );
            self.decrease(source, channel, removal, &mut buckets);
            // Its own light, and its neighbours' into it.
            let seed = emission_channel(new.emission, channel);
            if seed > self.level(pos, channel).unwrap_or(0) {
                self.set_level(pos, channel, seed);
                push(&mut buckets, pos, seed);
            }
            for face in Face::ALL {
                let next = face.neighbor(pos);
                if let Some(level) = self.level(next, channel)
                    && level > 0
                {
                    push(&mut buckets, next, level);
                }
            }
            self.increase(source, channel, &mut buckets);
        }
        self.compact_touched();
    }

    /// Chunk `pos` leaves; call it while `source` still reads its blocks. The light its
    /// neighbours received through it is cleared and what remains floods back.
    pub fn leave(&mut self, pos: ChunkPos, source: &impl LightSource) {
        if !self.chunks.contains_key(&pos) {
            return;
        }
        let mut removals: Vec<(usize, Vec<(BlockPos, u8)>)> = Vec::new();
        let mut all_buckets: Vec<Buckets> = Vec::new();
        for channel in 0..BLOCK_CHANNELS {
            let mut removal = Vec::new();
            let mut buckets = Buckets::default();
            for face in Face::ALL {
                for cell in face_cells(pos, face) {
                    let (Some(inside), Some(level)) =
                        (source.cell(cell), self.level(cell, channel))
                    else {
                        continue;
                    };
                    self.clear_from(
                        cell,
                        inside,
                        level,
                        face,
                        channel,
                        source,
                        &mut removal,
                        &mut buckets,
                    );
                }
            }
            removals.push((channel, removal));
            all_buckets.push(buckets);
        }
        self.chunks.remove(&pos);
        for ((channel, removal), mut buckets) in removals.into_iter().zip(all_buckets) {
            self.decrease(source, channel, removal, &mut buckets);
            self.increase(source, channel, &mut buckets);
        }
        self.touched.remove(&pos);
        self.compact_touched();
    }

    /// Clears every face neighbour of `pos` whose light could have come from it (`cell`,
    /// at `level`), queueing it for removal; the others are queued to flood back.
    #[expect(
        clippy::too_many_arguments,
        reason = "one step of the decrease, kept in one place"
    )]
    fn clear_around(
        &mut self,
        pos: BlockPos,
        cell: LightCell,
        level: u8,
        channel: usize,
        source: &impl LightSource,
        removal: &mut Vec<(BlockPos, u8)>,
        buckets: &mut Buckets,
    ) {
        for face in Face::ALL {
            self.clear_from(pos, cell, level, face, channel, source, removal, buckets);
        }
    }

    /// The neighbour of `pos` across `face`: cleared and queued for removal when its light
    /// could have come from `pos` (`cell` at `level`), else queued to flood back. Its own
    /// emission is put back at once.
    #[expect(
        clippy::too_many_arguments,
        reason = "one step of the decrease, kept in one place"
    )]
    fn clear_from(
        &mut self,
        pos: BlockPos,
        cell: LightCell,
        level: u8,
        face: Face,
        channel: usize,
        source: &impl LightSource,
        removal: &mut Vec<(BlockPos, u8)>,
        buckets: &mut Buckets,
    ) {
        let next = face.neighbor(pos);
        let (Some(there), Some(next_cell)) = (self.level(next, channel), source.cell(next)) else {
            return;
        };
        if there == 0 {
            return;
        }
        let could = sent(cell, next_cell, face, channel, level);
        if could > 0 && there <= could {
            self.set_level(next, channel, 0);
            removal.push((next, there));
            let seed = emission_channel(next_cell.emission, channel);
            if seed > 0 {
                self.set_level(next, channel, seed);
                push(buckets, next, seed);
            }
        } else {
            push(buckets, next, there);
        }
    }

    /// Clears, from each cleared cell, the neighbours whose light could have come from it.
    fn decrease(
        &mut self,
        source: &impl LightSource,
        channel: usize,
        mut removal: Vec<(BlockPos, u8)>,
        buckets: &mut Buckets,
    ) {
        while let Some((pos, level)) = removal.pop() {
            let Some(cell) = source.cell(pos) else {
                continue;
            };
            self.clear_around(pos, cell, level, channel, source, &mut removal, buckets);
        }
    }

    /// Floods the queued cells' light out, brightest first.
    fn increase(&mut self, source: &impl LightSource, channel: usize, buckets: &mut Buckets) {
        for level in (1..=MAX_LIGHT_LEVEL).rev() {
            while let Some(pos) = buckets.get_mut(usize::from(level)).and_then(Vec::pop) {
                if self.level(pos, channel) != Some(level) {
                    continue;
                }
                let Some(cell) = source.cell(pos) else {
                    continue;
                };
                for face in Face::ALL {
                    let next = face.neighbor(pos);
                    let (Some(there), Some(next_cell)) =
                        (self.level(next, channel), source.cell(next))
                    else {
                        continue;
                    };
                    let level = sent(cell, next_cell, face, channel, level);
                    if level > there {
                        self.set_level(next, channel, level);
                        push(buckets, next, level);
                    }
                }
            }
        }
    }
}

fn push(buckets: &mut Buckets, pos: BlockPos, level: u8) {
    if let Some(bucket) = buckets.get_mut(usize::from(level)) {
        bucket.push(pos);
    }
}

/// The cells of chunk `pos` on its face `face`.
fn face_cells(pos: ChunkPos, face: Face) -> impl Iterator<Item = BlockPos> {
    let last = (CHUNK_SIZE - 1) as u16;
    let fixed = match face {
        Face::NegX | Face::NegY | Face::NegZ => 0,
        Face::PosX | Face::PosY | Face::PosZ => last,
    };
    (0..=last).flat_map(move |a| {
        (0..=last).filter_map(move |b| {
            let (x, y, z) = match face {
                Face::NegX | Face::PosX => (fixed, a, b),
                Face::NegY | Face::PosY => (a, fixed, b),
                Face::NegZ | Face::PosZ => (a, b, fixed),
            };
            LocalPos::new(x, y, z).map(|local| pos.block(local))
        })
    })
}

#[cfg(test)]
mod tests;
