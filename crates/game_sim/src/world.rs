//! Voxel world as seen by the simulation.

mod chunks;
mod fields;

use std::sync::Arc;

use bevy::prelude::{Deref, Resource};
use game_content::{
    gauges::GaugeTable, items::ItemRegistry, recipes::RecipeTable, skies::PackSkies,
};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, LandEdge, LocalPos,
};

use chunks::{Chunks, LoadedChunk};
use fields::FieldCells;
pub use fields::{MOST_FIELDS, within_field};

/// The block registry as a simulation resource: every block property the simulation reads
/// (solid, breakable, placeable) comes from here, never from hard-coded ids.
///
/// `SimPlugin` does not insert it: the app provides the registry built from its content
/// packs (server) or received from the server (client) before the first tick.
#[derive(Resource, Deref, Clone, PartialEq, Eq, Debug)]
pub struct Blocks(pub BlockRegistry);

/// The item types (ADR 0023), from the same source as [`Blocks`] and inserted with it.
#[derive(Resource, Deref, Clone, PartialEq, Eq, Default, Debug)]
pub struct Items(pub ItemRegistry);

/// The rules of the skies (ADR 0080), from the same source as [`Blocks`] and inserted with it: the
/// day's hours, on both sides.
#[derive(Resource, Deref, Clone, PartialEq, Eq, Default, Debug)]
pub struct Skies(pub PackSkies);

/// The names and the bounds of the gauges (ADR 0086), from the same source as [`Blocks`] and inserted
/// with it: what both sides number them by.
#[derive(Resource, Deref, Clone, PartialEq, Eq, Default, Debug)]
pub struct GaugeNames(pub GaugeTable);

/// The recipes and the kinds of places they are made in (ADR 0092), from the same source as [`Blocks`] and
/// inserted with it: what both sides number them by.
#[derive(Resource, Deref, Clone, PartialEq, Eq, Default, Debug)]
pub struct Recipes(pub RecipeTable);

/// Loaded chunks. A missing chunk is *unknown*, never air: the controller freezes entities there.
///
/// A chunk is one entry of a hash table, with all its layers, so that a cell costs one lookup. Its
/// order never shows (INV-05): [`Self::chunk_positions`] sorts.
///
/// Each chunk is behind an `Arc`, so work that needs a snapshot (a client mesh task, later a
/// server save or compression task) shares it for the cost of a reference count instead of
/// copying up to 64 KiB. An edit goes through [`Arc::make_mut`]: the chunk is written in
/// place when nothing else holds it, and copied first otherwise (copy-on-write), so a running
/// task keeps the snapshot it started from. Sharing changes no result: equality compares the
/// blocks, and a `Clone` shares the chunks until either side edits one (which copies it).
///
/// A cell may hold a second part (ADR 0036 amendment: the half of another block in a
/// half-cell block's empty half), kept in a second layer of its chunk, created with the first
/// mixed cell and absent otherwise: [`Self::cell`] reads both, [`Self::block`] the first part
/// only.
///
/// A cell may also hold a fluid (ADR 0047), kept in a third, fluid layer of its chunk, created
/// with its first fluid and absent in a dry chunk; a sea chunk's is one uniform fluid. The
/// layers are written apart: a block write leaves the fluid, a fluid write leaves the blocks,
/// and the writer keeps ADR 0047's pair rule (`BlockRegistry::fits_fluid`), as the world holds
/// no registry.
///
/// It also knows where its fields are (ADR 0093), once told which blocks have one
/// ([`Self::follow_fields`]).
#[derive(Resource, Clone, PartialEq, Eq, Debug, Default)]
pub struct VoxelWorld {
    chunks: Chunks,
    /// The blocks that draw or push away what is around them, of the first parts alone.
    fields: FieldCells,
    edge: LandEdge,
    /// Which land it is, of a server that has several; 0 for the main one.
    number: u32,
}

impl VoxelWorld {
    /// Where its land ends, sideways: as far as the world does unless it is told otherwise ([`Self::set_edge`]). Chunks beyond
    /// it may be loaded, as any: it is a wall to bodies and to who builds, not to what reads cells.
    #[must_use]
    pub fn edge(&self) -> LandEdge {
        self.edge
    }

    pub fn set_edge(&mut self, edge: LandEdge) {
        self.edge = edge;
    }

    /// The number of its land, 0 for the main one and wherever there is one alone ([`Self::set_number`]): for whoever is given a
    /// world and tells somebody of a place in it.
    #[must_use]
    pub const fn number(&self) -> u32 {
        self.number
    }

    pub fn set_number(&mut self, number: u32) {
        self.number = number;
    }

    /// Whether `cell` is of its land, loaded or not.
    #[must_use]
    pub fn holds(&self, cell: BlockPos) -> bool {
        self.edge.holds(cell)
    }

    /// Block at `pos`, or `None` if its chunk is not loaded.
    pub fn block(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get(chunk).map(|c| c.blocks.get(local))
    }

    /// The second part of the cell at `pos`, if it holds one.
    pub fn second(&self, pos: BlockPos) -> Option<BlockId> {
        self.cell(pos)
            .map(|cell| cell.second)
            .filter(|second| *second != BlockId::AIR)
    }

    /// The cell at `pos` (its block, and its second part when mixed), or `None` if its chunk
    /// is not loaded.
    pub fn cell(&self, pos: BlockPos) -> Option<Cell> {
        let (chunk, local) = pos.split();
        self.chunks.get(chunk).map(|c| c.cell(local))
    }

    /// Writes `cell` at `pos` (both parts; `cell` normalized by the caller,
    /// `BlockRegistry::normalize_cell`) and returns the previous cell, or `None` (writing
    /// nothing) if its chunk is not loaded. The second layer is created with the first mixed
    /// cell of the chunk.
    pub fn set_cell(&mut self, pos: BlockPos, cell: Cell) -> Option<Cell> {
        self.write_parts(pos, cell).map(|(old, ..)| old)
    }

    /// [`Self::set_cell`], then the one rule of a block written where a fluid lies (ADR 0047):
    /// the fluid stays if the new cell can hold it (`BlockRegistry::fits_fluid`), else it is
    /// displaced. Returns the previous cell and the cell's fluid before and after (air for none),
    /// or `None` (writing nothing) if the chunk is not loaded.
    pub fn write_cell(
        &mut self,
        registry: &BlockRegistry,
        pos: BlockPos,
        cell: Cell,
    ) -> Option<(Cell, [BlockId; 2])> {
        let (old, chunk, local) = self.write_parts(pos, cell)?;
        let fluid = chunk.fluid(local);
        if registry.fits_fluid(cell, fluid) {
            return Some((old, [fluid; 2]));
        }
        chunk.set_fluid(local, BlockId::AIR);
        Some((old, [fluid, BlockId::AIR]))
    }

    /// Writes `block` at `pos`, the whole cell (a second part there goes), and returns the
    /// previous block, or `None` (and writes nothing) if its chunk is not loaded. Copies the
    /// chunk first only if a snapshot of it is still shared ([`Self::shared_chunk`]) and the
    /// block actually changes.
    pub fn set_block(&mut self, pos: BlockPos, block: BlockId) -> Option<BlockId> {
        self.set_cell(pos, Cell::single(block)).map(|old| old.first)
    }

    /// Writes both parts of the cell at `pos`, leaving its fluid: the previous cell, and where it lies for
    /// who has more to write there.
    fn write_parts(
        &mut self,
        pos: BlockPos,
        cell: Cell,
    ) -> Option<(Cell, &mut LoadedChunk, LocalPos)> {
        let (chunk, local) = pos.split();
        let chunk = self.chunks.get_mut(chunk)?;
        let old = chunk.cell(local);
        chunk.set_first(local, cell.first);
        chunk.set_second(local, cell.second);
        if cell.first != old.first {
            self.fields.written(pos, cell.first);
        }
        Some((old, chunk, local))
    }

    /// The fluid at `pos` (ADR 0047): air when its cell holds none, `None` if its chunk is not
    /// loaded.
    pub fn fluid(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get(chunk).map(|c| c.fluid(local))
    }

    /// Writes `fluid` (air for none) at `pos`, leaving the blocks, and returns the previous
    /// fluid, or `None` (writing nothing) if its chunk is not loaded. The fluid layer is created
    /// with the chunk's first fluid; a write of the fluid already there copies no shared layer.
    pub fn set_fluid(&mut self, pos: BlockPos, fluid: BlockId) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        let chunk = self.chunks.get_mut(chunk)?;
        Some(chunk.set_fluid(local, fluid))
    }

    /// The fluid layer of chunk `pos`, if one of its cells holds (or held) a fluid: what a
    /// chunk's encoding, meshing and light read.
    pub fn fluid_layer(&self, pos: ChunkPos) -> Option<&Arc<ChunkStorage>> {
        self.chunks.get(pos)?.fluids.as_ref()
    }

    /// Gives the loaded chunk `pos` its fluid layer (a uniform air layer removes it), or
    /// returns `false` and keeps nothing if the chunk is not loaded. Called after the chunk's
    /// [`insert_chunk`](Self::insert_chunk), which drops the fluids it had.
    pub fn insert_fluid_layer(
        &mut self,
        pos: ChunkPos,
        fluids: impl Into<Arc<ChunkStorage>>,
    ) -> bool {
        let Some(chunk) = self.chunks.get_mut(pos) else {
            return false;
        };
        let fluids = fluids.into();
        chunk.fluids = (*fluids != ChunkStorage::Uniform(BlockId::AIR)).then_some(fluids);
        true
    }

    /// The second layer of chunk `pos`, if one of its cells is (or was) mixed: what a chunk's
    /// encoding and meshing read.
    pub fn second_layer(&self, pos: ChunkPos) -> Option<&Arc<ChunkStorage>> {
        self.chunks.get(pos)?.seconds.as_ref()
    }

    /// Chunk `pos`, or `None` if it is not loaded.
    pub fn chunk(&self, pos: ChunkPos) -> Option<&ChunkStorage> {
        self.shared_chunk(pos).map(Arc::as_ref)
    }

    /// Chunk `pos` as a shared snapshot (clone the `Arc` to keep it), or `None` if it is not
    /// loaded: what an off-thread job takes instead of a copy. A later edit of the chunk copies
    /// it rather than change the snapshot.
    pub fn shared_chunk(&self, pos: ChunkPos) -> Option<&Arc<ChunkStorage>> {
        self.chunks.get(pos).map(|chunk| &chunk.blocks)
    }

    /// Loads a chunk (a `ChunkStorage` or an already shared `Arc`), returning the one it
    /// replaces.
    pub fn insert_chunk(
        &mut self,
        pos: ChunkPos,
        chunk: impl Into<Arc<ChunkStorage>>,
    ) -> Option<Arc<ChunkStorage>> {
        // A chunk loaded whole has no second parts (one with them comes with its layer:
        // `insert_chunk_with_parts`) and no fluids (`insert_fluid_layer` follows).
        self.load(pos, LoadedChunk::of_blocks(chunk.into()))
    }

    /// Loads a chunk and its second layer (a chunk holding mixed cells).
    pub fn insert_chunk_with_parts(
        &mut self,
        pos: ChunkPos,
        chunk: impl Into<Arc<ChunkStorage>>,
        seconds: impl Into<Arc<ChunkStorage>>,
    ) -> Option<Arc<ChunkStorage>> {
        let mut loaded = LoadedChunk::of_blocks(chunk.into());
        loaded.seconds = Some(seconds.into());
        self.load(pos, loaded)
    }

    /// Puts `chunk` at `pos` with the fields of its blocks, and returns the blocks it replaces.
    fn load(&mut self, pos: ChunkPos, chunk: LoadedChunk) -> Option<Arc<ChunkStorage>> {
        self.fields.loaded(pos, &chunk.blocks);
        self.chunks.insert(pos, chunk).map(|old| old.blocks)
    }

    /// Unloads a chunk: its blocks become unknown.
    pub fn remove_chunk(&mut self, pos: ChunkPos) -> Option<Arc<ChunkStorage>> {
        self.fields.unloaded(pos);
        self.chunks.remove(pos).map(|old| old.blocks)
    }

    /// Positions of the loaded chunks, in `ChunkPos` order: sorted at each call, so never each frame.
    pub fn chunk_positions(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.chunks.sorted().map(|(pos, _)| pos)
    }

    /// Number of loaded chunks, in constant time (the table keeps its length): what a
    /// per-frame diagnostic reads, never `chunk_positions().count()` (a walk of every chunk).
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// No chunk loaded.
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STONE: BlockId = BlockId(1);

    /// ADR 0047: a block written into a fluid keeps it when it can hold it, displaces
    /// it when it cannot, whole or mixed; a block broken leaves it.
    #[test]
    fn a_block_written_into_a_fluid_shares_or_displaces() {
        let registry = fluid_registry();
        let id = |name: &str| registry.id_of(name).unwrap();
        let (solid, sharing, fluid) = (
            id("t:solid"),
            id("t:sharing"),
            id("t:fluid[fluid_falling=false,fluid_level=0]"),
        );
        let (chunk, pos) = (ChunkPos::new(0, -1, 0), BlockPos::new(3, -5, 7));
        let mut world = VoxelWorld::default();
        let air = Cell::single(BlockId::AIR);
        assert_eq!(world.write_cell(&registry, pos, air), None, "not loaded");
        world.insert_chunk(chunk, ChunkStorage::default());
        world.insert_fluid_layer(chunk, ChunkStorage::Uniform(fluid));
        let none = BlockId::AIR;
        let mut write = |cell: Cell| {
            let (old, fluids) = world.write_cell(&registry, pos, cell).unwrap();
            assert_eq!(world.fluid(pos), Some(fluids[1]));
            (old, fluids)
        };
        let share = Cell::single(sharing);
        assert_eq!(write(share), (air, [fluid, fluid]));
        assert_eq!(write(air), (share, [fluid, fluid]), "the broken block's");
        let full = Cell::single(solid);
        assert_eq!(write(full), (air, [fluid, none]));
        assert_eq!(write(air), (full, [none, none]), "gone for good");
        let beside = BlockPos::new(4, -5, 7);
        assert_eq!(world.fluid(beside), Some(fluid), "its neighbours stay");
    }

    /// A full block, one sharing its cell with a fluid, and a fluid.
    fn fluid_registry() -> BlockRegistry {
        use game_voxel::{
            AIR_NAME, BlockFlags,
            fluid::{FLUID_FALLING, FLUID_LEVEL, FluidMotion, MAX_FLUID_LEVEL},
            registry::{BlockDef, BlockTypeDef, PropertyDef},
        };
        let block = |name: String, flags| BlockDef {
            name,
            flags,
            color: [0; 3],
        };
        let full = BlockFlags::SOLID.union(BlockFlags::OPAQUE);
        let mut defs = vec![
            block(AIR_NAME.into(), BlockFlags::default()),
            block("t:solid".into(), full),
            block("t:sharing".into(), BlockFlags::default()),
        ];
        let plain = |name: &str, holds_fluid| BlockTypeDef {
            name: name.into(),
            holds_fluid,
            ..BlockTypeDef::default()
        };
        let mut types = vec![
            plain(AIR_NAME, false),
            plain("t:solid", false),
            plain("t:sharing", true),
        ];
        for falling in [false, true] {
            for level in 0..=MAX_FLUID_LEVEL {
                let state = format!("t:fluid[{FLUID_FALLING}={falling},{FLUID_LEVEL}={level}]");
                defs.push(block(state, BlockFlags::LIQUID));
            }
        }
        let property = |name: &str, values: Vec<String>| PropertyDef {
            name: name.into(),
            values,
        };
        types.push(BlockTypeDef {
            name: "t:fluid".into(),
            properties: vec![
                property(FLUID_FALLING, vec!["false".into(), "true".into()]),
                property(
                    FLUID_LEVEL,
                    (0..=MAX_FLUID_LEVEL).map(|l| l.to_string()).collect(),
                ),
            ],
            default: vec![0, 0],
            fluid: Some(FluidMotion {
                half_life_ms: 100,
                sprint_half_life_ms: 100,
                ..FluidMotion::default()
            }),
            ..BlockTypeDef::default()
        });
        BlockRegistry::with_types(defs, types).unwrap()
    }

    /// A cell's second part lives in the second layer, read by `cell` and
    /// `second`, never by `block`; writing a whole block clears it; loading or unloading the
    /// chunk drops it; a snapshot of the layer is copied on write, never changed.
    #[test]
    fn a_cell_holds_a_second_part_in_its_own_layer() {
        const TOP: BlockId = BlockId(2);
        let mut world = VoxelWorld::default();
        let chunk = ChunkPos::new(0, 0, 0);
        world.insert_chunk(chunk, ChunkStorage::default());
        let pos = BlockPos::new(3, 4, 5);
        let mixed = Cell {
            first: STONE,
            second: TOP,
        };
        assert_eq!(
            world.second_layer(chunk),
            None,
            "no layer before a mixed cell"
        );
        assert_eq!(world.set_cell(pos, mixed), Some(Cell::single(BlockId::AIR)));
        assert_eq!(world.cell(pos), Some(mixed));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(world.second(pos), Some(TOP));
        assert_eq!(world.second(BlockPos::new(4, 4, 5)), None);
        let snapshot = Arc::clone(world.second_layer(chunk).unwrap());
        // A whole block replaces the cell; the snapshot keeps what it saw.
        assert_eq!(world.set_block(pos, STONE), Some(STONE));
        assert_eq!(world.cell(pos), Some(Cell::single(STONE)));
        assert_eq!(snapshot.get(pos.split().1), TOP);
        // Setting a single cell clears the second part too.
        world.set_cell(pos, mixed);
        world.set_cell(pos, Cell::single(TOP));
        assert_eq!(world.cell(pos), Some(Cell::single(TOP)));
        // A chunk loaded whole has no second parts; unloaded, nothing is known.
        world.set_cell(pos, mixed);
        world.insert_chunk(chunk, ChunkStorage::default());
        assert_eq!(world.cell(pos), Some(Cell::single(BlockId::AIR)));
        let mut layer = ChunkStorage::default();
        layer.set(pos.split().1, TOP);
        world.insert_chunk_with_parts(chunk, ChunkStorage::default(), layer);
        assert_eq!(world.second(pos), Some(TOP));
        world.remove_chunk(chunk);
        assert_eq!((world.cell(pos), world.second_layer(chunk)), (None, None));
    }

    /// ADR 0047: a fluid lives in its own layer, created with the chunk's first fluid; block
    /// writes leave it and fluid writes leave the blocks; a snapshot of the layer is copied on
    /// write; reloading or unloading the chunk drops it; an unloaded chunk's fluid is unknown.
    #[test]
    fn a_cell_holds_a_fluid_in_its_own_layer() {
        const FLUID: BlockId = BlockId(7);
        let mut world = VoxelWorld::default();
        let chunk = ChunkPos::new(0, 0, 0);
        let pos = BlockPos::new(3, 4, 5);
        assert_eq!(world.fluid(pos), None, "unknown before the chunk loads");
        assert_eq!(world.set_fluid(pos, FLUID), None);
        assert!(!world.insert_fluid_layer(chunk, ChunkStorage::Uniform(FLUID)));
        world.insert_chunk(chunk, ChunkStorage::default());
        assert_eq!(world.fluid(pos), Some(BlockId::AIR));
        assert_eq!(world.fluid_layer(chunk), None, "a dry chunk has no layer");
        assert_eq!(world.set_fluid(pos, BlockId::AIR), Some(BlockId::AIR));
        assert_eq!(
            world.fluid_layer(chunk),
            None,
            "writing no fluid creates none"
        );
        assert_eq!(world.set_fluid(pos, FLUID), Some(BlockId::AIR));
        assert_eq!(world.fluid(pos), Some(FLUID));
        // Block writes leave the fluid, fluid writes leave the blocks.
        world.set_block(pos, STONE);
        world.set_cell(pos, Cell::single(STONE));
        assert_eq!(world.fluid(pos), Some(FLUID));
        let snapshot = Arc::clone(world.fluid_layer(chunk).unwrap());
        assert_eq!(world.set_fluid(pos, BlockId::AIR), Some(FLUID));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(
            snapshot.get(pos.split().1),
            FLUID,
            "the snapshot keeps what it saw"
        );
        // Reloaded whole, unloaded: no fluid; a uniform air layer is no layer.
        world.set_fluid(pos, FLUID);
        world.insert_chunk(chunk, ChunkStorage::default());
        assert_eq!(world.fluid(pos), Some(BlockId::AIR));
        assert!(world.insert_fluid_layer(chunk, ChunkStorage::Uniform(FLUID)));
        assert_eq!(world.fluid(BlockPos::new(31, 31, 31)), Some(FLUID));
        assert!(world.insert_fluid_layer(chunk, ChunkStorage::default()));
        assert_eq!(world.fluid_layer(chunk), None);
        world.insert_fluid_layer(chunk, ChunkStorage::Uniform(FLUID));
        world.remove_chunk(chunk);
        assert_eq!((world.fluid(pos), world.fluid_layer(chunk)), (None, None));
    }

    /// ADR 0047's memory claim: a sea chunk (a uniform fluid over uniform air) holds nothing
    /// on the heap beyond its two layers' `Arc`s, where a mixed coast chunk holds a palette.
    #[test]
    fn a_sea_chunk_costs_two_uniform_layers() {
        const FLUID: BlockId = BlockId(7);
        let mut world = VoxelWorld::default();
        let chunk = ChunkPos::new(0, -1, 0);
        world.insert_chunk(chunk, ChunkStorage::default());
        world.insert_fluid_layer(chunk, ChunkStorage::Uniform(FLUID));
        let heap = |layer: Option<&Arc<ChunkStorage>>| layer.map(|layer| layer.heap_bytes());
        assert_eq!(heap(world.shared_chunk(chunk)), Some(0));
        assert_eq!(heap(world.fluid_layer(chunk)), Some(0));
        world.set_fluid(BlockPos::new(0, -32, 0), BlockId::AIR);
        assert!(heap(world.fluid_layer(chunk)).is_some_and(|bytes| bytes > 0));
    }

    /// INV-05: what was loaded and unloaded before, and in which order, never shows: not in the order the
    /// chunks are walked in, nor in a comparison, nor in what is printed.
    #[test]
    fn the_order_chunks_were_loaded_in_never_shows() {
        let mut area: Vec<_> = (-3..3)
            .flat_map(|x| (-3..3).map(move |y| ChunkPos::new(x, y, -x)))
            .collect();
        area.sort_unstable();
        let load = |world: &mut VoxelWorld, pos| {
            world.insert_chunk(pos, ChunkStorage::Uniform(STONE));
        };
        let mut straight = VoxelWorld::default();
        for &pos in &area {
            load(&mut straight, pos);
        }
        // Backwards, in a table that grew with a thousand chunks since gone.
        let mut wandered = VoxelWorld::default();
        let gone = (0..1000).map(|x| ChunkPos::new(x, 9, x));
        for pos in gone.clone().chain(area.iter().rev().copied()) {
            load(&mut wandered, pos);
        }
        for pos in gone {
            wandered.remove_chunk(pos);
        }
        for world in [&straight, &wandered] {
            assert_eq!(world.chunk_positions().collect::<Vec<_>>(), area);
        }
        assert_eq!(straight, wandered);
        assert_eq!(format!("{straight:?}"), format!("{wandered:?}"));
    }

    #[test]
    fn missing_chunk_is_unknown_not_air() {
        let mut world = VoxelWorld::default();
        let pos = BlockPos::new(3, 4, 5);
        assert_eq!(world.block(pos), None);
        assert_eq!(world.set_block(pos, STONE), None);
        assert_eq!(
            world.block(pos),
            None,
            "set on a missing chunk must not load it"
        );
    }

    #[test]
    fn get_set_in_loaded_chunk() {
        let mut world = VoxelWorld::default();
        assert!(world.is_empty());
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        assert_eq!((world.len(), world.is_empty()), (1, false));
        let pos = BlockPos::new(31, 0, 7);
        assert_eq!(world.block(pos), Some(BlockId::AIR));
        assert_eq!(world.set_block(pos, STONE), Some(BlockId::AIR));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(
            world.block(BlockPos::new(32, 0, 7)),
            None,
            "next chunk not loaded"
        );
    }

    #[test]
    fn negative_coordinates_hit_the_right_chunk() {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(-1, -1, -1), ChunkStorage::default());
        // -1 is the last block of chunk -1, 0 is the first block of chunk 0.
        let pos = BlockPos::new(-1, -32, -17);
        assert_eq!(world.set_block(pos, STONE), Some(BlockId::AIR));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(world.block(BlockPos::new(-2, -32, -17)), Some(BlockId::AIR));
        assert_eq!(world.block(BlockPos::new(0, -32, -17)), None);
        assert_eq!(world.block(BlockPos::new(-1, -33, -17)), None);
    }

    #[test]
    fn removed_chunk_becomes_unknown() {
        let mut world = VoxelWorld::default();
        let chunk = ChunkPos::new(2, -3, 4);
        assert_eq!(
            world.insert_chunk(chunk, ChunkStorage::Uniform(STONE)),
            None
        );
        let pos = BlockPos::new(64, -96, 128);
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(
            world.remove_chunk(chunk).as_deref(),
            Some(&ChunkStorage::Uniform(STONE))
        );
        assert_eq!(world.block(pos), None);
    }

    /// A snapshot taken before an edit keeps the old blocks; the world sees the edit.
    #[test]
    fn an_edit_copies_a_shared_chunk_and_leaves_the_snapshot_alone() {
        let mut world = VoxelWorld::default();
        let origin = ChunkPos::new(0, 0, 0);
        world.insert_chunk(origin, ChunkStorage::default());
        let snapshot = Arc::clone(world.shared_chunk(origin).unwrap());
        let pos = BlockPos::new(1, 2, 3);
        assert_eq!(world.set_block(pos, STONE), Some(BlockId::AIR));
        assert_eq!(world.block(pos), Some(STONE));
        assert_eq!(
            *snapshot,
            ChunkStorage::default(),
            "the snapshot is unchanged"
        );
        assert!(!Arc::ptr_eq(&snapshot, world.shared_chunk(origin).unwrap()));
    }

    /// Nothing else holds the chunk: written in place, no copy.
    #[test]
    fn an_edit_of_an_unshared_chunk_writes_in_place() {
        let mut world = VoxelWorld::default();
        let origin = ChunkPos::new(0, 0, 0);
        world.insert_chunk(origin, ChunkStorage::default());
        let before = Arc::as_ptr(world.shared_chunk(origin).unwrap());
        world.set_block(BlockPos::new(1, 2, 3), STONE);
        assert_eq!(Arc::as_ptr(world.shared_chunk(origin).unwrap()), before);
    }

    /// Writing the block already there changes nothing, so a shared chunk is not copied.
    #[test]
    fn a_no_op_edit_does_not_copy_a_shared_chunk() {
        let mut world = VoxelWorld::default();
        let origin = ChunkPos::new(0, 0, 0);
        world.insert_chunk(origin, ChunkStorage::Uniform(STONE));
        let snapshot = Arc::clone(world.shared_chunk(origin).unwrap());
        assert_eq!(world.set_block(BlockPos::new(4, 5, 6), STONE), Some(STONE));
        assert!(Arc::ptr_eq(&snapshot, world.shared_chunk(origin).unwrap()));
        assert_eq!(world.chunk(origin), Some(&ChunkStorage::Uniform(STONE)));
    }

    /// Sharing changes no comparison: worlds with equal blocks are equal, shared or not.
    #[test]
    fn equality_compares_blocks_not_sharing() {
        let origin = ChunkPos::new(0, 0, 0);
        let mut a = VoxelWorld::default();
        a.insert_chunk(origin, ChunkStorage::default());
        let mut b = a.clone();
        assert_eq!(a, b);
        a.set_block(BlockPos::new(0, 0, 0), STONE);
        assert_ne!(a, b);
        b.insert_chunk(origin, a.chunk(origin).unwrap().clone());
        assert_eq!(a, b);
    }
}
