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
use std::sync::Arc;

use super::region::{Light, LightCell, emission_channel, sent};
use super::{Emission, MAX_LIGHT_LEVEL};
use crate::Cell;
use crate::chunk::storage::ChunkStorage;
use crate::registry::BlockRegistry;
use crate::spatial::coords::{BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, LocalPos};
use crate::spatial::raycast::Face;

/// The channels the engine runs: red, green, blue (the sky waits for step L5).
const BLOCK_CHANNELS: usize = 3;

/// Where the engine reads cells, one at a time: what light needs of each, `None` for a cell of
/// a chunk not loaded. Tests and benches give cells directly; the game gives its chunks
/// ([`ChunkSource`]) and the engine reads them a chunk at a time.
pub trait CellSource {
    fn cell(&mut self, pos: BlockPos) -> Option<LightCell>;
}

/// The blocks of a chunk as the engine reads them: its first layer and its second, if any
/// (mixed cells).
#[derive(Clone, Copy)]
pub struct ChunkCells<'a> {
    pub blocks: &'a ChunkStorage,
    pub seconds: Option<&'a ChunkStorage>,
}

/// Where the game's chunks are: `None` for a chunk not loaded.
pub trait ChunkSource {
    fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>>;
}

/// Reads cells from a [`ChunkSource`], keeping each chunk it looked up (an event reads at most
/// the 27 chunks around its own), what light needs of each cell from `registry`.
struct Reader<'a> {
    chunks: &'a dyn ChunkSource,
    registry: &'a BlockRegistry,
    cache: Vec<(ChunkPos, Option<ChunkCells<'a>>)>,
}

impl<'a> Reader<'a> {
    fn new(chunks: &'a dyn ChunkSource, registry: &'a BlockRegistry) -> Self {
        Self {
            chunks,
            registry,
            cache: Vec::with_capacity(27),
        }
    }
}

impl CellSource for Reader<'_> {
    fn cell(&mut self, pos: BlockPos) -> Option<LightCell> {
        let (chunk, local) = pos.split();
        let found = match self.cache.iter().find(|(at, _)| *at == chunk) {
            Some((_, found)) => *found,
            None => {
                let found = self.chunks.chunk(chunk);
                self.cache.push((chunk, found));
                found
            }
        }?;
        let cell = Cell {
            first: found.blocks.get(local),
            second: found
                .seconds
                .map_or(crate::BlockId::AIR, |seconds| seconds.get(local)),
        };
        Some(light_cell(self.registry, cell))
    }
}

/// What light needs of `cell` (ADR 0042): the faces its parts hide together, and the
/// brightest of their emissions per channel.
#[must_use]
pub fn light_cell(registry: &BlockRegistry, cell: Cell) -> LightCell {
    let first = registry.emission(cell.first);
    if !cell.is_mixed() {
        return LightCell {
            occludes: registry.occluded_faces(cell.first),
            emission: first,
        };
    }
    let (a, b) = (first.channels(), registry.emission(cell.second).channels());
    LightCell {
        occludes: registry.cell_occluded_faces(cell),
        emission: Emission::new(a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])).unwrap_or(first),
    }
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

    /// The one level every cell has, when kept per cell: what [`Self::compact`] keeps.
    fn even_level(&self) -> Option<u8> {
        match self {
            Self::Uniform(_) => None,
            Self::Nibbles(nibbles) => nibbles
                .first()
                .copied()
                .filter(|&first| first & 0xf == first >> 4)
                .filter(|&first| nibbles.iter().all(|byte| *byte == first))
                .map(|first| first & 0xf),
        }
    }

    /// Back to one level when every cell has the same.
    fn compact(&mut self) {
        if let Some(level) = self.even_level() {
            *self = Self::Uniform(level);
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
    /// Shared with the mesh tasks as the blocks are: a write copies a chunk only while a task
    /// holds it (`Arc::make_mut`).
    chunks: BTreeMap<ChunkPos, Arc<ChunkLight>>,
    /// The chunks the event in progress changed, compacted when it ends.
    touched: BTreeSet<ChunkPos>,
    /// The chunks whose padded sample (the chunk and one cell beyond) holds a cell whose light
    /// changed since [`Self::take_changed`]: the meshes to rebuild.
    changed: BTreeSet<ChunkPos>,
}

/// Cells to raise, one list per level (drained from 15 down).
type Buckets = [Vec<BlockPos>; 16];

impl LightWorld {
    /// The light of chunk `pos`, if it is held.
    #[must_use]
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkLight> {
        self.chunks.get(&pos).map(|light| &**light)
    }

    /// The light of chunk `pos`, shared (a reference count), for a mesh task.
    #[must_use]
    pub fn shared_chunk(&self, pos: ChunkPos) -> Option<&Arc<ChunkLight>> {
        self.chunks.get(&pos)
    }

    /// Whether chunk `pos` is held.
    #[must_use]
    pub fn contains(&self, pos: ChunkPos) -> bool {
        self.chunks.contains_key(&pos)
    }

    /// The chunks whose mesh reads a cell whose light changed since the last call (a chunk
    /// reads its own cells and one beyond each face, edge and corner), held or not.
    pub fn take_changed(&mut self) -> BTreeSet<ChunkPos> {
        std::mem::take(&mut self.changed)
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
        // Read first: a chunk a mesh task holds is copied only for a real change.
        if self.level(pos, channel).is_none_or(|now| now == level) {
            return;
        }
        let Some(c) = self
            .chunks
            .get_mut(&chunk)
            .and_then(|light| Arc::make_mut(light).channels.get_mut(channel))
        else {
            return;
        };
        c.set(local.index(), level);
        self.touched.insert(chunk);
        // Every chunk whose padded sample holds the cell: its own, and those across each
        // border it lies on.
        let last = (CHUNK_SIZE - 1) as u16;
        let reach = |coordinate: u16| match coordinate {
            0 => -1..=0,
            c if c == last => 0..=1,
            _ => 0..=0,
        };
        for dy in reach(local.y()) {
            for dz in reach(local.z()) {
                for dx in reach(local.x()) {
                    self.changed.insert(chunk.offset(dx, dy, dz));
                }
            }
        }
    }

    /// Compacts every chunk the event changed.
    fn compact_touched(&mut self) {
        for pos in std::mem::take(&mut self.touched) {
            // Copies a chunk a task holds only when a channel really compacts.
            if let Some(light) = self.chunks.get_mut(&pos)
                && light
                    .channels
                    .iter()
                    .any(|channel| channel.even_level().is_some())
            {
                for channel in &mut Arc::make_mut(light).channels {
                    channel.compact();
                }
            }
        }
    }

    /// Chunk `pos` arrived, its blocks readable in `chunks`: its light flows out, its
    /// neighbours' flows in. Already held: nothing. Not generic, so it runs at this crate's
    /// optimisation level whatever the caller's.
    pub fn arrive(&mut self, pos: ChunkPos, chunks: &dyn ChunkSource, registry: &BlockRegistry) {
        // Most chunks hold no lamp: their palettes say so without reading 32,768 cells.
        let emits = |storage: &ChunkStorage| {
            storage
                .palette()
                .is_none_or(|ids| ids.iter().any(|&id| !registry.emission(id).is_none()))
        };
        let scan = chunks
            .chunk(pos)
            .is_some_and(|found| emits(found.blocks) || found.seconds.is_some_and(emits));
        self.arrive_with(pos, &mut Reader::new(chunks, registry), scan);
    }

    /// The cell at `pos` changed from `old`, the chunks now hold the new one ([`Self::change_cells`]).
    pub fn change(
        &mut self,
        pos: BlockPos,
        old: LightCell,
        chunks: &dyn ChunkSource,
        registry: &BlockRegistry,
    ) {
        self.change_cells(pos, old, &mut Reader::new(chunks, registry));
    }

    /// Chunk `pos` leaves; call it while `chunks` still holds it ([`Self::leave_cells`]).
    pub fn leave(&mut self, pos: ChunkPos, chunks: &dyn ChunkSource, registry: &BlockRegistry) {
        self.leave_cells(pos, &mut Reader::new(chunks, registry));
    }

    /// Whether block channel `channel` of chunk `pos` is dark in every cell (one level, 0);
    /// `None` when the chunk is not held.
    fn dark(&self, pos: ChunkPos, channel: usize) -> Option<bool> {
        let light = self.chunks.get(&pos)?;
        Some(matches!(
            light.channels.get(channel),
            Some(Channel::Uniform(0))
        ))
    }

    /// [`Self::arrive`] reading cells one at a time (tests, benches).
    pub fn arrive_cells(&mut self, pos: ChunkPos, source: &mut impl CellSource) {
        self.arrive_with(pos, source, true);
    }

    /// [`Self::arrive_cells`], its cells read for emitters only when `scan` (the caller knows
    /// none emits otherwise).
    fn arrive_with(&mut self, pos: ChunkPos, source: &mut impl CellSource, scan: bool) {
        if self.chunks.contains_key(&pos) {
            return;
        }
        self.chunks.insert(pos, Arc::new(ChunkLight::dark()));
        for channel in 0..BLOCK_CHANNELS {
            let mut buckets = Buckets::default();
            for local in LocalPos::all().filter(|_| scan) {
                let cell = pos.block(local);
                let seed = source
                    .cell(cell)
                    .map_or(0, |c| emission_channel(c.emission, channel));
                if seed > 0 {
                    self.set_level(cell, channel, seed);
                    push(&mut buckets, cell, seed);
                }
            }
            // The border cells of held neighbours send their light in (a neighbour dark in this
            // channel sends nothing: skipped whole).
            for face in Face::ALL {
                if self.dark(pos.adjacent(face), channel) != Some(false) {
                    continue;
                }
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
    pub fn change_cells(&mut self, pos: BlockPos, old: LightCell, source: &mut impl CellSource) {
        if self.level(pos, 0).is_none() {
            return;
        }
        let new = source.cell(pos).unwrap_or(LightCell::BLOCKING);
        // Light depends on cells only through what light needs of them: stone for dirt, or
        // the same block again, changes nothing.
        if new == old {
            return;
        }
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
    pub fn leave_cells(&mut self, pos: ChunkPos, source: &mut impl CellSource) {
        if !self.chunks.contains_key(&pos) {
            return;
        }
        let mut removals: Vec<(usize, Vec<(BlockPos, u8)>)> = Vec::new();
        let mut all_buckets: Vec<Buckets> = Vec::new();
        for channel in 0..BLOCK_CHANNELS {
            let mut removal = Vec::new();
            let mut buckets = Buckets::default();
            // A chunk dark in this channel neither lit nor let through anything there.
            let dark = self.dark(pos, channel) == Some(true);
            for face in Face::ALL.into_iter().filter(|_| !dark) {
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
        source: &mut impl CellSource,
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
        source: &mut impl CellSource,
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
        source: &mut impl CellSource,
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
    fn increase(&mut self, source: &mut impl CellSource, channel: usize, buckets: &mut Buckets) {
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
