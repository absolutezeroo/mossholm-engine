//! What light needs of each cell of a chunk, read from the game's blocks or given one at a time.

use crate::chunk::storage::ChunkStorage;
use crate::light::region::LightCell;
use crate::registry::BlockRegistry;
use crate::spatial::coords::{BlockPos, CHUNK_VOLUME, ChunkPos, LocalPos};
use crate::{BlockId, Cell};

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
pub(in crate::light) struct Reader<'a> {
    chunks: &'a dyn ChunkSource,
    registry: &'a BlockRegistry,
    cache: Vec<(ChunkPos, Option<ChunkCells<'a>>)>,
}

impl<'a> Reader<'a> {
    pub(in crate::light) fn new(chunks: &'a dyn ChunkSource, registry: &'a BlockRegistry) -> Self {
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
