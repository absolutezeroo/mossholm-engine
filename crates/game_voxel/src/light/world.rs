//! The client's light, kept per chunk (ADR 0042 and its amendments of 2026-12-20): computed
//! once when a chunk arrives and changed only where blocks or the sky change, always equal to
//! [`flood_light`] over the loaded chunks (a cell of a chunk not loaded counts as
//! [`LightCell::BLOCKING`]) with the sky's sources.
//!
//! A cell's **seed** is what it holds before anything spreads: its emission in the block
//! channels; in the sky channel, 15 (or the cell's `sky_cap`) for a top cell of a held
//! chunk whose chunk above is not held, in a column its open mask (the server's, step L5) says
//! the sky reaches, unless the cell hides its top face. Below the top of a held stack the sky
//! falls without loss at 15, or from one capped cell into another.
//!
//! Events: [`LightWorld::arrive`] (the chunk's seeds and its neighbours' border light flood
//! in; the sky falls down each open column at once, then only its shadow edges spread; the
//! chunk below stops being a stack top), [`LightWorld::change`] (one cell changed: every cell
//! whose light could have come through it is cleared, then the light that remains floods
//! back, Starlight's decrease then increase), [`LightWorld::set_sky`] (a chunk's open mask
//! changed: its top cells are seeded again) and [`LightWorld::leave`] (its cells become
//! unknown: the light its neighbours received through it is cleared, and the chunk below
//! becomes a stack top). A cell whose own seed explains its light is never cleared, so a
//! stack top that takes over a column's sky costs nothing.
//!
//! [`flood_light`]: super::flood_light

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::MAX_LIGHT_LEVEL;
use super::region::{Light, LightCell, SKY, emission_channel, sent};
use crate::Cell;
use crate::chunk::columns::ColumnMask;
use crate::chunk::storage::{BlockId, ChunkStorage};
use crate::registry::BlockRegistry;
use crate::spatial::coords::{BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, LocalPos};
use crate::spatial::raycast::Face;

/// The channels: red, green, blue block light, then the sky.
const CHANNELS: usize = 4;

/// A chunk's side, in cells.
const SIDE: usize = CHUNK_SIZE as usize;

/// The highest local coordinate.
const LAST: u16 = (CHUNK_SIZE - 1) as u16;

/// A cell's top face bit and bottom face bit.
const UP: u8 = 1 << Face::PosY as u8;
const DOWN: u8 = 1 << Face::NegY as u8;

/// Where the engine reads cells, one at a time: what light needs of each, `None` for a cell of
/// a chunk not loaded. Tests and benches give cells directly; the game gives its chunks
/// ([`ChunkSource`]) and the engine reads them a chunk at a time.
pub trait CellSource {
    fn cell(&mut self, pos: BlockPos) -> Option<LightCell>;

    /// Every cell of chunk `pos`; `None` when it is not loaded. Read one at a time unless the
    /// source knows better.
    fn chunk_cells(&mut self, pos: ChunkPos) -> Option<ChunkLightCells> {
        LocalPos::all()
            .map(|local| self.cell(pos.block(local)))
            .collect::<Option<Vec<_>>>()
            .map(ChunkLightCells::Each)
    }
}

/// What light needs of every cell of a chunk: one cell everywhere, or each in storage order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ChunkLightCells {
    Uniform(LightCell),
    Each(Vec<LightCell>),
}

impl ChunkLightCells {
    /// The cell at storage index `index`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<LightCell> {
        match self {
            Self::Uniform(cell) => (index < CHUNK_VOLUME).then_some(*cell),
            Self::Each(cells) => cells.get(index).copied(),
        }
    }

    /// The one cell of a uniform chunk.
    #[must_use]
    pub const fn uniform(&self) -> Option<LightCell> {
        match self {
            Self::Uniform(cell) => Some(*cell),
            Self::Each(_) => None,
        }
    }
}

/// The blocks of a chunk as the engine reads them: its first layer, its second if any (mixed
/// cells), and its fluid layer if any (ADR 0047: a fluid's light and sky cap count in its
/// cell).
#[derive(Clone, Copy)]
pub struct ChunkCells<'a> {
    pub blocks: &'a ChunkStorage,
    pub seconds: Option<&'a ChunkStorage>,
    pub fluids: Option<&'a ChunkStorage>,
}

impl ChunkCells<'_> {
    /// The fluid at `local`, air when the chunk has no fluid layer.
    fn fluid(&self, local: LocalPos) -> BlockId {
        self.fluids.map_or(BlockId::AIR, |fluids| fluids.get(local))
    }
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

    fn found(&mut self, chunk: ChunkPos) -> Option<ChunkCells<'a>> {
        match self.cache.iter().find(|(at, _)| *at == chunk) {
            Some((_, found)) => *found,
            None => {
                let found = self.chunks.chunk(chunk);
                self.cache.push((chunk, found));
                found
            }
        }
    }
}

impl CellSource for Reader<'_> {
    fn cell(&mut self, pos: BlockPos) -> Option<LightCell> {
        let (chunk, local) = pos.split();
        let found = self.found(chunk)?;
        let cell = Cell {
            first: found.blocks.get(local),
            second: found
                .seconds
                .map_or(BlockId::AIR, |seconds| seconds.get(local)),
        };
        Some(light_cell(self.registry, cell, found.fluid(local)))
    }

    /// One registry lookup per distinct block of the chunk (a few, through the palette), not
    /// per cell; a mixed cell is read whole, with its fluid.
    fn chunk_cells(&mut self, pos: ChunkPos) -> Option<ChunkLightCells> {
        let found = self.found(pos)?;
        let registry = self.registry;
        // No fluid, or one fluid everywhere (a sea): the palette paths below.
        let uniform_fluid = match found.fluids {
            None => Some(BlockId::AIR),
            Some(fluids) => match fluids.palette() {
                Some(&[only]) => Some(only),
                _ => None,
            },
        };
        // One block everywhere: one lookup.
        if found.seconds.is_none()
            && let Some(fluid) = uniform_fluid
            && let Some(&[only]) = found.blocks.palette()
        {
            return Some(ChunkLightCells::Uniform(light_cell(
                registry,
                Cell::single(only),
                fluid,
            )));
        }
        // A paletted chunk: one lookup per palette entry, then its indices read in order.
        if found.seconds.is_none()
            && let Some(fluid) = uniform_fluid
            && let ChunkStorage::Paletted(paletted) = found.blocks
        {
            let table: Vec<LightCell> = paletted
                .palette
                .iter()
                .map(|&id| light_cell(registry, Cell::single(id), fluid))
                .collect();
            return Some(ChunkLightCells::Each(
                (0..CHUNK_VOLUME)
                    .map(|i| {
                        table
                            .get(paletted.read(i))
                            .copied()
                            .unwrap_or(LightCell::BLOCKING)
                    })
                    .collect(),
            ));
        }
        let mut memo: Vec<((BlockId, BlockId), LightCell)> = Vec::new();
        Some(ChunkLightCells::Each(
            LocalPos::all()
                .map(|local| {
                    let first = found.blocks.get(local);
                    let fluid = found.fluid(local);
                    let second = found
                        .seconds
                        .map_or(BlockId::AIR, |seconds| seconds.get(local));
                    if second != BlockId::AIR {
                        return light_cell(registry, Cell { first, second }, fluid);
                    }
                    if let Some((_, cell)) = memo.iter().find(|(ids, _)| *ids == (first, fluid)) {
                        return *cell;
                    }
                    let cell = light_cell(registry, Cell::single(first), fluid);
                    memo.push(((first, fluid), cell));
                    cell
                })
                .collect::<Vec<_>>(),
        ))
    }
}

/// What light needs of `cell` holding `fluid` (air for none): the faces its parts hide
/// together (ADR 0042; a fluid hides none, never being opaque), the brightest of their
/// emissions and the fluid's per channel, the darkest of their sky caps (ADR 0047: the
/// flat cap of a fluid first), and the most any of them takes from block light per channel.
#[must_use]
pub fn light_cell(registry: &BlockRegistry, cell: Cell, fluid: BlockId) -> LightCell {
    let blocks = blocks_light_cell(registry, cell);
    if fluid == BlockId::AIR {
        return blocks;
    }
    LightCell {
        occludes: blocks.occludes,
        emission: blocks.emission.brightest(registry.emission(fluid)),
        sky_cap: blocks.sky_cap.min(registry.sky_cap(fluid)),
        dampens: blocks.dampens.most(registry.dampening(fluid)),
    }
}

/// What light needs of `cell`'s block parts alone.
fn blocks_light_cell(registry: &BlockRegistry, cell: Cell) -> LightCell {
    let first = registry.emission(cell.first);
    if !cell.is_mixed() {
        return LightCell {
            occludes: registry.occluded_faces(cell.first),
            emission: first,
            sky_cap: registry.sky_cap(cell.first),
            dampens: registry.dampening(cell.first),
        };
    }
    LightCell {
        occludes: registry.cell_occluded_faces(cell),
        emission: first.brightest(registry.emission(cell.second)),
        // The darker part's: a capped half shades the cell.
        sky_cap: registry
            .sky_cap(cell.first)
            .min(registry.sky_cap(cell.second)),
        dampens: registry
            .dampening(cell.first)
            .most(registry.dampening(cell.second)),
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
    /// The channel of these levels, one per cell in storage order: one level when they are
    /// all the same.
    fn from_levels(levels: &[u8]) -> Self {
        let first = levels.first().copied().unwrap_or(0);
        if levels.iter().all(|&level| level == first) {
            return Self::Uniform(first);
        }
        let mut nibbles = Box::new([0_u8; CHUNK_VOLUME / 2]);
        for (byte, pair) in nibbles.iter_mut().zip(levels.chunks(2)) {
            let low = pair.first().copied().unwrap_or(0);
            let high = pair.get(1).copied().unwrap_or(0);
            *byte = low | high << 4;
        }
        Self::Nibbles(nibbles)
    }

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

    /// The levels from cell `first` on, one for each of `row`.
    fn write_row<'a>(&self, first: usize, row: impl Iterator<Item = &'a mut u8>) {
        match self {
            Self::Uniform(level) => row.for_each(|cell| *cell = *level),
            Self::Nibbles(_) => {
                for (index, cell) in (first..).zip(row) {
                    *cell = self.get(index);
                }
            }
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

    /// Whether every cell is at `level` or above (only known of a uniform channel).
    fn at_least(&self, level: u8) -> bool {
        matches!(self, Self::Uniform(uniform) if *uniform >= level)
    }
}

/// The cells of a chunk that a larger cube holds, on one axis: `len` of them from `first`, at `at`
/// in the cube.
#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    first: usize,
    at: usize,
    len: usize,
}

impl Part {
    pub(super) const fn new(first: usize, at: usize, len: usize) -> Self {
        Self { first, at, len }
    }
}

/// A chunk's light: its four channels (red, green, blue, sky).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChunkLight {
    channels: [Channel; CHANNELS],
}

impl ChunkLight {
    fn dark() -> Self {
        Self::even([0; 4])
    }

    /// Each cell's light from `light_of`, a channel that comes out even kept as one level.
    #[cfg(test)]
    pub(super) fn from_fn(light_of: impl Fn(LocalPos) -> Light) -> Self {
        let mut chunk = Self::dark();
        for local in LocalPos::all() {
            for (channel, level) in chunk.channels.iter_mut().zip(light_of(local)) {
                channel.set(local.index(), level);
            }
        }
        chunk.channels.iter_mut().for_each(Channel::compact);
        chunk
    }

    /// Every cell at `light`.
    pub(super) fn even(light: Light) -> Self {
        Self {
            channels: light.map(Channel::Uniform),
        }
    }

    /// Writes the cells of `parts` (x, y, z) into `out`, a cube of `side` cells that holds zeros
    /// there, x fastest, then z, then y.
    pub(super) fn write(&self, parts: [Part; 3], side: usize, out: &mut [Light]) {
        let [x, y, z] = parts;
        for (channel, levels) in self.channels.iter().enumerate() {
            if matches!(levels, Channel::Uniform(0)) {
                continue;
            }
            for dy in 0..y.len {
                for dz in 0..z.len {
                    let at = x.at + (z.at + dz) * side + (y.at + dy) * side * side;
                    let first = index(x.first, y.first + dy, z.first + dz);
                    let row = out.get_mut(at..at + x.len).unwrap_or_default();
                    levels.write_row(first, row.iter_mut().map(|cell| &mut cell[channel]));
                }
            }
        }
    }

    /// The light of the cell at `local`.
    #[must_use]
    pub fn get(&self, local: LocalPos) -> Light {
        self.channels
            .each_ref()
            .map(|channel| channel.get(local.index()))
    }

    /// The bytes it keeps for its channels (a uniform one counts as none).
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
    /// Each held chunk's open mask: the columns the sky reaches above its top (step L5).
    skies: BTreeMap<ChunkPos, ColumnMask>,
    /// Each held chunk's shields: per face (`Face as usize`), its border cells that hide that
    /// face, so no light enters them from across it (`face_uv` coordinates). A face shielded
    /// whole is skipped at once.
    shields: BTreeMap<ChunkPos, [ColumnMask; 6]>,
    /// The chunks the event in progress changed, compacted when it ends.
    touched: BTreeSet<ChunkPos>,
    /// The chunks whose padded sample (the chunk and one cell beyond) holds a cell whose light
    /// changed since [`Self::take_changed`]: the meshes to rebuild.
    changed: BTreeSet<ChunkPos>,
}

/// Cells to raise, one list per level (drained from 15 down).
type Buckets = [Vec<BlockPos>; 16];

/// The storage index of local cell (x, y, z).
const fn index(x: usize, y: usize, z: usize) -> usize {
    x + z * SIDE + y * SIDE * SIDE
}

/// A border cell's place on face `face`, as two coordinates of a [`ColumnMask`].
const fn face_uv(face: Face, local: LocalPos) -> (u16, u16) {
    match face {
        Face::NegX | Face::PosX => (local.z(), local.y()),
        Face::NegY | Face::PosY => (local.x(), local.z()),
        Face::NegZ | Face::PosZ => (local.x(), local.y()),
    }
}

/// Whether `local` lies on face `face` of its chunk.
const fn on_face(face: Face, local: LocalPos) -> bool {
    match face {
        Face::NegX => local.x() == 0,
        Face::PosX => local.x() == LAST,
        Face::NegY => local.y() == 0,
        Face::PosY => local.y() == LAST,
        Face::NegZ => local.z() == 0,
        Face::PosZ => local.z() == LAST,
    }
}

/// The cell of the neighbouring chunk across `face` that touches border cell `local`.
fn across(face: Face, local: LocalPos) -> LocalPos {
    let (x, y, z) = (local.x(), local.y(), local.z());
    let (x, y, z) = match face {
        Face::NegX => (LAST, y, z),
        Face::PosX => (0, y, z),
        Face::NegY => (x, LAST, z),
        Face::PosY => (x, 0, z),
        Face::NegZ => (x, y, LAST),
        Face::PosZ => (x, y, 0),
    };
    LocalPos::new(x, y, z).unwrap_or(local)
}

/// The most a cell at `level` sends across `face` in `channel`: 15 falling in the sky, one
/// less otherwise.
const fn most_sent(channel: usize, face: Face, level: u8) -> u8 {
    // Falling, the sky may keep its level (at 15, or between capped cells).
    if channel == SKY && matches!(face, Face::NegY) {
        level
    } else {
        level.saturating_sub(1)
    }
}

/// The shields of a chunk whose cells are `cells` (storage order): its border cells only.
fn shields_of(cells: &ChunkLightCells) -> [ColumnMask; 6] {
    if let Some(cell) = cells.uniform() {
        return Face::ALL.map(|face| {
            if cell.occludes & (1 << face as u8) != 0 {
                ColumnMask::FULL
            } else {
                ColumnMask::EMPTY
            }
        });
    }
    let mut shields = [ColumnMask::EMPTY; 6];
    for face in Face::ALL {
        let Some(shield) = shields.get_mut(face as usize) else {
            continue;
        };
        for local in face_locals(face) {
            if cells
                .get(local.index())
                .is_some_and(|cell| cell.occludes & (1 << face as u8) != 0)
            {
                let (u, v) = face_uv(face, local);
                shield.insert(u, v);
            }
        }
    }
    shields
}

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

    /// The open mask chunk `pos` was given, if it is held.
    #[must_use]
    pub fn sky(&self, pos: ChunkPos) -> Option<ColumnMask> {
        self.skies.get(&pos).copied()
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

    fn channel(&self, pos: ChunkPos, channel: usize) -> Option<&Channel> {
        self.chunks.get(&pos)?.channels.get(channel)
    }

    /// Whether held chunk `pos`'s face `face` is shielded whole (no light enters across it).
    fn shielded_whole(&self, pos: ChunkPos, face: Face) -> bool {
        self.shields
            .get(&pos)
            .and_then(|shields| shields.get(face as usize))
            .is_some_and(|shield| *shield == ColumnMask::FULL)
    }

    /// Whether border cell `cell` of a held chunk hides face `face` (light from across it does
    /// not enter).
    fn shielded(&self, cell: BlockPos, face: Face) -> bool {
        let (chunk, local) = cell.split();
        let (u, v) = face_uv(face, local);
        self.shields
            .get(&chunk)
            .and_then(|shields| shields.get(face as usize))
            .is_some_and(|shield| shield.contains(u, v))
    }

    /// Keeps the shields of `pos`'s chunk in step with its cell `cell`.
    fn reshield(&mut self, pos: BlockPos, cell: LightCell) {
        let (chunk, local) = pos.split();
        let Some(shields) = self.shields.get_mut(&chunk) else {
            return;
        };
        for face in Face::ALL {
            if on_face(face, local)
                && let Some(shield) = shields.get_mut(face as usize)
            {
                let (u, v) = face_uv(face, local);
                if cell.occludes & (1 << face as u8) != 0 {
                    shield.insert(u, v);
                } else {
                    shield.remove(u, v);
                }
            }
        }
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
        let reach = |coordinate: u16| match coordinate {
            0 => -1..=0,
            LAST => 0..=1,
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

    /// Records that every cell of chunk `pos` may have changed: its mesh and its 26
    /// neighbours' read it.
    fn changed_whole(&mut self, pos: ChunkPos) {
        self.changed.extend(pos.neighbourhood());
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

    /// What cell `pos` (holding `cell`) holds in `channel` before anything spreads: its
    /// emission; in the sky, 15 or its cap for an open top cell of a stack top (module doc).
    fn seed(&self, pos: BlockPos, cell: LightCell, channel: usize) -> u8 {
        if channel != SKY {
            return emission_channel(cell.emission, channel);
        }
        let (chunk, local) = pos.split();
        let open = local.y() == LAST
            && cell.occludes & UP == 0
            && !self.chunks.contains_key(&chunk.offset(0, 1, 0))
            && self
                .skies
                .get(&chunk)
                .is_some_and(|mask| mask.contains(local.x(), local.z()));
        if open { cell.sky_cap } else { 0 }
    }

    /// Chunk `pos` arrived with open mask `sky`, its blocks readable in `chunks`: its light
    /// flows out, its neighbours' flows in. Already held: nothing. Not generic, so it runs at
    /// this crate's optimisation level whatever the caller's.
    pub fn arrive(
        &mut self,
        pos: ChunkPos,
        sky: ColumnMask,
        chunks: &dyn ChunkSource,
        registry: &BlockRegistry,
    ) {
        // Most chunks hold no emitter: their palettes say so without reading 32,768 cells.
        let emits = |storage: &ChunkStorage| {
            storage
                .palette()
                .is_none_or(|ids| ids.iter().any(|&id| !registry.emission(id).is_none()))
        };
        let scan = chunks.chunk(pos).is_some_and(|found| {
            emits(found.blocks)
                || found.seconds.is_some_and(emits)
                || found.fluids.is_some_and(emits)
        });
        self.arrive_with(pos, sky, &mut Reader::new(chunks, registry), scan);
    }

    /// The cell at `pos` changed from `old`, the chunks now hold the new one
    /// ([`Self::change_cells`]).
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

    /// Chunk `pos`'s open mask is now `sky` ([`Self::set_sky_cells`]).
    pub fn set_sky(
        &mut self,
        pos: ChunkPos,
        sky: ColumnMask,
        chunks: &dyn ChunkSource,
        registry: &BlockRegistry,
    ) {
        self.set_sky_cells(pos, sky, &mut Reader::new(chunks, registry));
    }

    /// [`Self::arrive`] reading cells one at a time (tests, benches).
    pub fn arrive_cells(&mut self, pos: ChunkPos, sky: ColumnMask, source: &mut impl CellSource) {
        self.arrive_with(pos, sky, source, true);
    }

    /// [`Self::arrive_cells`], its cells read for emitters only when `scan` (the caller knows
    /// none emits otherwise).
    fn arrive_with(
        &mut self,
        pos: ChunkPos,
        sky: ColumnMask,
        source: &mut impl CellSource,
        scan: bool,
    ) {
        if self.chunks.contains_key(&pos) {
            return;
        }
        self.chunks.insert(pos, Arc::new(ChunkLight::dark()));
        self.skies.insert(pos, sky);
        let cells = source.chunk_cells(pos);
        if let Some(cells) = &cells {
            self.shields.insert(pos, shields_of(cells));
        }
        for channel in 0..SKY {
            let mut buckets = Buckets::default();
            if scan && let Some(cells) = &cells {
                self.seed_chunk(pos, cells, channel, &mut buckets);
            }
            self.inflow(pos, channel, &mut buckets);
            self.increase(source, channel, &mut buckets);
        }
        if let Some(cells) = cells {
            self.arrive_sky(pos, &cells, source);
        }
        // The chunk below is no longer a stack top: its sources there go, where the sky does
        // not reach it through this chunk as well.
        let below = pos.offset(0, -1, 0);
        // Only a lit chunk below whose mask gave it sources can lose any.
        let may_lose = self.chunks.contains_key(&below)
            && !matches!(self.channel(below, SKY), Some(Channel::Uniform(0)))
            && self.skies.get(&below).is_some_and(|mask| !mask.is_empty());
        if may_lose {
            let lost: Vec<BlockPos> = top_cells(below)
                .filter(|&cell| {
                    let beneath = self.level(cell, SKY).unwrap_or(0);
                    if beneath == 0 {
                        return false;
                    }
                    let above = Face::PosY.neighbor(cell);
                    let still = match (source.cell(above), source.cell(cell)) {
                        (Some(upper), Some(lower)) => sent(
                            upper,
                            lower,
                            Face::NegY,
                            SKY,
                            self.level(above, SKY).unwrap_or(0),
                        ),
                        _ => 0,
                    };
                    still < beneath
                })
                .collect();
            self.reseed(lost, SKY, source);
        }
        self.compact_touched();
    }

    /// The border cells of held neighbours send their light into chunk `pos` (a neighbour dark
    /// in this channel sends nothing; one no brighter than a chunk at one level cannot raise
    /// it: skipped whole).
    fn inflow(&mut self, pos: ChunkPos, channel: usize, buckets: &mut Buckets) {
        let Some(here) = self.chunks.get(&pos).cloned() else {
            return;
        };
        let Some(here_channel) = here.channels.get(channel) else {
            return;
        };
        let shields = self.shields.get(&pos).copied().unwrap_or_default();
        for face in Face::ALL {
            let beyond = pos.adjacent(face);
            let Some(there) = self.chunks.get(&beyond).cloned() else {
                continue;
            };
            let Some(there_channel) = there.channels.get(channel) else {
                continue;
            };
            match there_channel {
                Channel::Uniform(0) => continue,
                Channel::Uniform(level) if here_channel.at_least(*level) => continue,
                _ => {}
            }
            let shield = shields.get(face as usize).copied().unwrap_or_default();
            if shield == ColumnMask::FULL {
                continue;
            }
            // Light coming in crosses the face the other way.
            let inward = face.opposite();
            for local in face_locals(face) {
                let (u, v) = face_uv(face, local);
                if shield.contains(u, v) {
                    continue;
                }
                let from = across(face, local);
                let level = there_channel.get(from.index());
                if level == 0
                    || here_channel.get(local.index()) >= most_sent(channel, inward, level)
                {
                    continue;
                }
                push(buckets, beyond.block(from), level);
            }
        }
    }

    /// The sky of a chunk that just arrived: 15 down every column the sky enters at its top
    /// (from a held chunk above, or its open mask when none is held), and on through the capped
    /// cells below at their even level, in one pass over its cells; then only the shadow edges and the borders spread.
    fn arrive_sky(&mut self, pos: ChunkPos, cells: &ChunkLightCells, source: &mut impl CellSource) {
        let above = pos.offset(0, 1, 0);
        let above_held = self.chunks.contains_key(&above);
        let mask = self.skies.get(&pos).copied().unwrap_or_default();
        // Where the sky enters each column at the top: from the held chunk above (its bottom
        // cell at 15, not hiding its bottom face: its shield says), else from the open mask.
        let upper = above_held
            .then(|| self.chunks.get(&above).cloned())
            .flatten();
        let upper_shield = self
            .shields
            .get(&above)
            .and_then(|shields| shields.get(Face::NegY as usize))
            .copied()
            .unwrap_or_default();
        // The level at which it enters the column's top cell, 0 when it does not: as `sent` has
        // it fall from the cell above, or the open sky.
        let mut entry = |x: usize, z: usize, top: LightCell| -> u8 {
            let (lx, lz) = (x as u16, z as u16);
            if top.occludes & UP != 0 {
                return 0;
            }
            let Some(upper) = &upper else {
                let open = !above_held && mask.contains(lx, lz);
                return if open { top.sky_cap } else { 0 };
            };
            let level = upper.channels.get(SKY).map_or(0, |c| c.get(index(x, 0, z)));
            if level == 0 || upper_shield.contains(lx, lz) {
                return 0;
            }
            let falls = level == MAX_LIGHT_LEVEL
                || (top.caps_sky()
                    && LocalPos::new(lx, 0, lz)
                        .and_then(|local| source.cell(above.block(local)))
                        .is_some_and(LightCell::caps_sky));
            if falls { level.min(top.sky_cap) } else { 0 }
        };
        // One cell everywhere, falling through, the sky entering every column: all at 15.
        let all_enter = cells.uniform().is_some_and(|only| {
            only.occludes & (UP | DOWN) == 0
                && !only.caps_sky()
                && (0..SIDE).all(|z| (0..SIDE).all(|x| entry(x, z, only) == MAX_LIGHT_LEVEL))
        });
        // An array only when not all lit (the edges inside read it).
        let mut sky = if all_enter {
            vec![MAX_LIGHT_LEVEL]
        } else {
            vec![0; CHUNK_VOLUME]
        };
        // Per column (x + 32 z), the lowest cell at 15: `SIDE` when there is none; every cell from
        // there to the top is at 15.
        let mut stops = vec![if all_enter { 0 } else { SIDE }; SIDE * SIDE];
        // Under it, the capped cells the sky falls through at an even level (leaves, a sea):
        // the heights filled, per column that has any.
        let mut capped: Vec<(usize, usize, std::ops::RangeInclusive<usize>)> = Vec::new();
        // Capped cells whose light goes on into an open one below, a level less: the flood's.
        let mut leaks: Vec<(BlockPos, u8)> = Vec::new();
        for z in (0..SIDE).filter(|_| !all_enter) {
            for x in 0..SIDE {
                let Some(mut here) = cells.get(index(x, SIDE - 1, z)) else {
                    continue;
                };
                let mut level = entry(x, z, here);
                if level == 0 {
                    continue;
                }
                let mut y = SIDE - 1;
                let mut first_capped = None;
                loop {
                    if let Some(lit) = sky.get_mut(index(x, y, z)) {
                        *lit = level;
                    }
                    if level < MAX_LIGHT_LEVEL {
                        first_capped = first_capped.or(Some(y));
                    } else if let Some(stop) = stops.get_mut(x + z * SIDE) {
                        *stop = y;
                    }
                    if y == 0 {
                        break;
                    }
                    let Some(below) = cells.get(index(x, y - 1, z)) else {
                        break;
                    };
                    if here.occludes & DOWN != 0 || below.occludes & UP != 0 {
                        break;
                    }
                    if level < MAX_LIGHT_LEVEL && !below.caps_sky() {
                        if let Some(local) = LocalPos::new(x as u16, y as u16, z as u16) {
                            leaks.push((pos.block(local), level));
                        }
                        break;
                    }
                    level = level.min(below.sky_cap);
                    here = below;
                    y -= 1;
                }
                if let Some(highest) = first_capped {
                    capped.push((x, z, y..=highest));
                }
            }
        }
        let filled = if all_enter {
            Channel::Uniform(MAX_LIGHT_LEVEL)
        } else {
            Channel::from_levels(&sky)
        };
        let lit = !matches!(filled, Channel::Uniform(0));
        if let Some(light) = self.chunks.get_mut(&pos) {
            Arc::make_mut(light).channels[SKY] = filled;
        }
        if lit {
            self.changed_whole(pos);
        }
        let mut buckets = Buckets::default();
        for (cell, level) in leaks {
            push(&mut buckets, cell, level);
        }
        // The faces across which light may still raise a held neighbour: one already lit at
        // the most this chunk can send (15 falling down, 14 elsewhere) takes nothing.
        let opens = Face::ALL.map(|face| {
            let most = if face == Face::NegY {
                MAX_LIGHT_LEVEL
            } else {
                MAX_LIGHT_LEVEL - 1
            };
            let beyond = pos.adjacent(face);
            self.channel(beyond, SKY)
                .is_some_and(|there| !there.at_least(most))
                && !self.shielded_whole(beyond, face.opposite())
        });
        let open = |face: Face| opens[face as usize];
        // A chunk lit evenly has no edge inside: only its borders may send light on.
        let even = !matches!(self.channel(pos, SKY), Some(Channel::Nibbles(_)));
        // Across each open face: the neighbour's light there and its shield facing this chunk.
        let beyond: [Option<Arc<ChunkLight>>; 6] =
            Face::ALL.map(|face| self.chunks.get(&pos.adjacent(face)).cloned());
        let beyond_shield: [ColumnMask; 6] = Face::ALL.map(|face| {
            self.shields
                .get(&pos.adjacent(face))
                .and_then(|shields| shields.get(face.opposite() as usize))
                .copied()
                .unwrap_or_default()
        });
        // Whether border cell `local` (at `level`, holding `cell`) may still raise the cell
        // across `face`.
        let sends_out = |face: Face, local: LocalPos, level: u8, cell: LightCell| {
            if !open(face) || cell.occludes & (1 << face as u8) != 0 {
                return false;
            }
            let (u, v) = face_uv(face, local);
            if beyond_shield
                .get(face as usize)
                .is_some_and(|shield| shield.contains(u, v))
            {
                return false;
            }
            let there = beyond
                .get(face as usize)
                .and_then(Option::as_ref)
                .and_then(|light| light.channels.get(SKY))
                .map_or(MAX_LIGHT_LEVEL, |c| c.get(across(face, local).index()));
            there < most_sent(SKY, face, level)
        };
        // Inside: a lit cell beside a dark one that can take its light spreads (the shadow
        // edges): only where a neighbouring column stops higher, under an overhang, so the
        // columns' stops give them without reading every cell.
        let stop = |x: usize, z: usize| stops.get(x + z * SIDE).copied().unwrap_or(SIDE);
        let sideways: [(Face, i32, i32); 4] = [
            (Face::NegX, -1, 0),
            (Face::PosX, 1, 0),
            (Face::NegZ, 0, -1),
            (Face::PosZ, 0, 1),
        ];
        // Whether the cell at `at`, holding `next`, may still take light at `level` from beside.
        let may_rise = |at: usize, next: LightCell, level: u8| {
            sky.get(at)
                .is_some_and(|&there| there < level.saturating_sub(1).min(next.sky_cap))
        };
        for z in (0..SIDE).filter(|_| !even) {
            for x in 0..SIDE {
                let here = stop(x, z);
                for &(face, dx, dz) in &sideways {
                    let (nx, nz) = (x as i32 + dx, z as i32 + dz);
                    if !(0..SIDE as i32).contains(&nx) || !(0..SIDE as i32).contains(&nz) {
                        continue;
                    }
                    let (nx, nz) = (nx as usize, nz as usize);
                    // Lit here, dark there: the heights from this stop to that one.
                    for y in here..stop(nx, nz) {
                        let (Some(cell), Some(next)) =
                            (cells.get(index(x, y, z)), cells.get(index(nx, y, nz)))
                        else {
                            continue;
                        };
                        if cell.occludes & (1 << face as u8) == 0
                            && next.occludes & (1 << face.opposite() as u8) == 0
                            && may_rise(index(nx, y, nz), next, MAX_LIGHT_LEVEL)
                            && let Some(local) = LocalPos::new(x as u16, y as u16, z as u16)
                        {
                            push(&mut buckets, pos.block(local), MAX_LIGHT_LEVEL);
                        }
                    }
                }
            }
        }
        // The capped cells filled above, beside one that can take a level less.
        for (x, z, heights) in capped.into_iter().filter(|_| !even) {
            for &(face, dx, dz) in &sideways {
                let (nx, nz) = (x as i32 + dx, z as i32 + dz);
                if !(0..SIDE as i32).contains(&nx) || !(0..SIDE as i32).contains(&nz) {
                    continue;
                }
                let (nx, nz) = (nx as usize, nz as usize);
                for y in heights.clone() {
                    let level = sky.get(index(x, y, z)).copied().unwrap_or(0);
                    let beside = index(nx, y, nz);
                    // Most stand beside a cell as bright: told without reading any cell.
                    if sky.get(beside).is_none_or(|&there| there + 1 >= level) {
                        continue;
                    }
                    let (Some(cell), Some(next)) = (cells.get(index(x, y, z)), cells.get(beside))
                    else {
                        continue;
                    };
                    if cell.occludes & (1 << face as u8) == 0
                        && next.occludes & (1 << face.opposite() as u8) == 0
                        && may_rise(beside, next, level)
                        && let Some(local) = LocalPos::new(x as u16, y as u16, z as u16)
                    {
                        push(&mut buckets, pos.block(local), level);
                    }
                }
            }
        }
        // On the borders: lit cells toward a neighbour they can still raise.
        for face in Face::ALL.into_iter().filter(|&face| !even && open(face)) {
            for local in face_locals(face) {
                let level = sky.get(local.index()).copied().unwrap_or(0);
                if level > 0
                    && cells
                        .get(local.index())
                        .is_some_and(|cell| sends_out(face, local, level, cell))
                {
                    push(&mut buckets, pos.block(local), level);
                }
            }
        }
        if even && sky.first().is_some_and(|&level| level > 0) {
            let level = sky.first().copied().unwrap_or(0);
            for face in Face::ALL.into_iter().filter(|&face| open(face)) {
                for local in face_locals(face) {
                    if cells
                        .get(local.index())
                        .is_some_and(|cell| sends_out(face, local, level, cell))
                    {
                        push(&mut buckets, pos.block(local), level);
                    }
                }
            }
        }
        // Out of the chunk: what the neighbours send in.
        self.inflow(pos, SKY, &mut buckets);
        self.increase(source, SKY, &mut buckets);
    }

    /// The cell at `pos` changed from `old` to what `source` now reads there: every cell
    /// whose light could have come through it is cleared, then the light that remains, and
    /// the cell's own, floods back. Outside the held chunks: nothing.
    pub fn change_cells(&mut self, pos: BlockPos, old: LightCell, source: &mut impl CellSource) {
        if self.level(pos, 0).is_none() {
            return;
        }
        let new = source.cell(pos).unwrap_or(LightCell::BLOCKING);
        // Light depends on cells only through what light needs of them: one opaque cube for
        // another, or the same block again, changes nothing.
        if new == old {
            return;
        }
        self.reshield(pos, new);
        for channel in 0..CHANNELS {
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
            let seed = self.seed(pos, new, channel);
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

    /// Chunk `pos`'s open mask is now `sky`: its top cells are seeded again, when it is a
    /// stack top (with a held chunk above, the mask seeds nothing). Not held: nothing.
    pub fn set_sky_cells(&mut self, pos: ChunkPos, sky: ColumnMask, source: &mut impl CellSource) {
        let Some(old) = self.skies.get(&pos).copied() else {
            return;
        };
        if old == sky {
            return;
        }
        self.skies.insert(pos, sky);
        if self.chunks.contains_key(&pos.offset(0, 1, 0)) {
            return;
        }
        let differ: Vec<BlockPos> = top_cells(pos)
            .filter(|cell| {
                let (_, local) = cell.split();
                old.contains(local.x(), local.z()) != sky.contains(local.x(), local.z())
            })
            .collect();
        self.reseed(differ, SKY, source);
        self.compact_touched();
    }

    /// Chunk `pos` leaves; call it while `source` still reads its blocks. The light its
    /// neighbours received through it is cleared and what remains floods back; the chunk below
    /// becomes a stack top.
    pub fn leave_cells(&mut self, pos: ChunkPos, source: &mut impl CellSource) {
        // Out first: the seeds the clearing reads are those of the world without it.
        let Some(gone) = self.chunks.remove(&pos) else {
            return;
        };
        self.skies.remove(&pos);
        for channel in 0..CHANNELS {
            // A chunk dark in a channel neither lit nor let through anything there.
            if gone
                .channels
                .get(channel)
                .is_none_or(|c| matches!(c, Channel::Uniform(0)))
            {
                continue;
            }
            let mut removal = Vec::new();
            let mut buckets = Buckets::default();
            for face in Face::ALL {
                let beyond = pos.adjacent(face);
                // Nothing came through to a dark neighbour, nor to one shielded whole, nor to
                // one lit beyond what this chunk could send it (15 falling, 14 elsewhere).
                let most = if channel == SKY && face == Face::NegY {
                    MAX_LIGHT_LEVEL
                } else {
                    MAX_LIGHT_LEVEL - 1
                };
                let untouched = match self.channel(beyond, channel) {
                    None | Some(Channel::Uniform(0)) => true,
                    Some(Channel::Uniform(there)) => *there > most,
                    Some(Channel::Nibbles(_)) => false,
                };
                if untouched || self.shielded_whole(beyond, face.opposite()) {
                    continue;
                }
                for cell in face_cells(pos, face) {
                    let (_, local) = cell.split();
                    let level = gone.get(local)[channel];
                    let next = face.neighbor(cell);
                    if level == 0 || self.shielded(next, face.opposite()) {
                        continue;
                    }
                    let Some(inside) = source.cell(cell) else {
                        continue;
                    };
                    // Only the clearing: what floods back comes from the cleared cells'
                    // other neighbours, pushed by the decrease.
                    let mut ignored = Buckets::default();
                    self.clear_from(
                        cell,
                        inside,
                        level,
                        face,
                        channel,
                        source,
                        &mut removal,
                        &mut ignored,
                    );
                    for (level, cells) in ignored.into_iter().enumerate() {
                        if level > 0 && removal.last().is_some_and(|(at, _)| *at == next) {
                            for cell in cells {
                                push(&mut buckets, cell, u8::try_from(level).unwrap_or(0));
                            }
                        }
                    }
                }
            }
            self.decrease(source, channel, removal, &mut buckets);
            self.increase(source, channel, &mut buckets);
        }
        // The chunk below takes the sky where its mask opens.
        let below = pos.offset(0, -1, 0);
        if self.chunks.contains_key(&below) {
            let gained: Vec<BlockPos> = top_cells(below)
                .filter(|&cell| {
                    let seed = source
                        .cell(cell)
                        .map_or(0, |inside| self.seed(cell, inside, SKY));
                    seed > self.level(cell, SKY).unwrap_or(0)
                })
                .collect();
            self.reseed(gained, SKY, source);
        }
        self.shields.remove(&pos);
        self.touched.remove(&pos);
        self.compact_touched();
    }

    /// The seeds of `cells` changed in `channel` (the cells themselves did not): each one
    /// whose light its old seed explained is cleared with what came through it, then every
    /// seed and what remains flood back.
    fn reseed(&mut self, cells: Vec<BlockPos>, channel: usize, source: &mut impl CellSource) {
        if cells.is_empty() {
            return;
        }
        let mut buckets = Buckets::default();
        let mut removal = Vec::new();
        let mut kept = Vec::with_capacity(cells.len());
        for pos in cells {
            let Some(cell) = source.cell(pos) else {
                continue;
            };
            let before = self.level(pos, channel).unwrap_or(0);
            if before > 0 {
                self.set_level(pos, channel, 0);
                self.clear_around(
                    pos,
                    cell,
                    before,
                    channel,
                    source,
                    &mut removal,
                    &mut buckets,
                );
            }
            kept.push((pos, cell));
        }
        self.decrease(source, channel, removal, &mut buckets);
        for (pos, cell) in kept {
            let seed = self.seed(pos, cell, channel);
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
        }
        self.increase(source, channel, &mut buckets);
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
    /// could have come from `pos` (`cell` at `level`) and its own seed does not explain it,
    /// else queued to flood back. A cleared cell's own seed is put back at once.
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
        let seed = self.seed(next, next_cell, channel);
        let could = sent(cell, next_cell, face, channel, level);
        if seed < there && could > 0 && there <= could {
            self.set_level(next, channel, 0);
            removal.push((next, there));
            if seed > 0 {
                self.set_level(next, channel, seed);
                push(buckets, next, seed);
            }
        } else {
            push(buckets, next, there);
        }
    }

    /// Clears, from each cleared cell, the neighbours whose light could have come from it
    /// (`clear_from`'s rule, through the chunks' levels copied into arrays: `window.rs`).
    fn decrease(
        &mut self,
        source: &mut impl CellSource,
        channel: usize,
        removal: Vec<(BlockPos, u8)>,
        buckets: &mut Buckets,
    ) {
        self.decrease_windowed(source, channel, removal, buckets);
    }

    /// Spreads the light of the cells in `buckets` in `channel`, brightest first, through
    /// the chunks' levels copied into arrays (`window.rs`).
    fn increase(&mut self, source: &mut impl CellSource, channel: usize, buckets: &mut Buckets) {
        self.increase_windowed(source, channel, buckets);
    }
}

fn push(buckets: &mut Buckets, pos: BlockPos, level: u8) {
    if let Some(bucket) = buckets.get_mut(usize::from(level)) {
        bucket.push(pos);
    }
}

/// The cells of chunk `pos` on its face `face`.
fn face_cells(pos: ChunkPos, face: Face) -> impl Iterator<Item = BlockPos> {
    face_locals(face).map(move |local| pos.block(local))
}

/// The local cells of a chunk's face `face`.
fn face_locals(face: Face) -> impl Iterator<Item = LocalPos> {
    let fixed = match face {
        Face::NegX | Face::NegY | Face::NegZ => 0,
        Face::PosX | Face::PosY | Face::PosZ => LAST,
    };
    (0..=LAST).flat_map(move |a| {
        (0..=LAST).filter_map(move |b| {
            let (x, y, z) = match face {
                Face::NegX | Face::PosX => (fixed, a, b),
                Face::NegY | Face::PosY => (a, fixed, b),
                Face::NegZ | Face::PosZ => (a, b, fixed),
            };
            LocalPos::new(x, y, z)
        })
    })
}

/// The top layer of chunk `pos`.
fn top_cells(pos: ChunkPos) -> impl Iterator<Item = BlockPos> {
    face_cells(pos, Face::PosY)
}

mod window;

#[cfg(test)]
mod tests;
