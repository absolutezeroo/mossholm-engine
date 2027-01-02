//! A scene laid by hand in a new world: flat ground around the spawn and, on it, stations read from
//! a file (`perf/scenes/*.ron`), each a small pattern of blocks copied many times. A
//! benchmark then finds the same machines, flows and shapes at each run, which no generated land
//! gives. A benchmark fixture for `bench_world` (an example of the `game` crate), never called by the server.
//!
//! The scene replaces the generated land of its chunks, saved as if somebody had built it (at
//! revision 1): what moves in it begins as its chunks load. The land beyond stays the generator's.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use anyhow::{Context, bail, ensure};
use game_content::items::ItemRegistry;
use game_persistence::{
    Checkpoint, ChunkKey, ItemOp, ItemOwner, ItemSlot, LyingPlace, LyingWrite, MAX_LYING_STACKS,
    RealmId, Request, Stack, TickBatch,
};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, Cell, ChunkPos, ChunkRevision, ChunkStorage,
    LocalPos, SUB_BLOCK_UNITS, SubBlockPos, registry::StateKey,
};
use serde::Deserialize;

use crate::ItemIds;
use crate::opening::LoadedWorld;
use crate::world::save::checkpoint_from;
use crate::world::{ChunkCells, chunk_data_at, spawn_feet};

/// The largest `size` and `height` of a scene, in chunks: 16 × 16 × 4 chunks replaced at most.
const MAX_SIZE: i32 = 8;
/// The furthest its centre is from the spawn, in chunks.
const MAX_AWAY: i32 = 16;
const MAX_HEIGHT: i32 = 4;
/// Copies of one station, at most.
const MAX_COPIES: i32 = 4096;
/// Checkpoints per committed tick.
const BATCH: usize = 64;

/// A scene file. Positions are in blocks from the corner of its centre's chunk, x to the east and z to
/// the south; a height of 0 stands on the ground.
#[derive(Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// The block the ground is made of.
    pub ground: String,
    /// How far the scene goes, in chunks each way from the corner of its centre's chunk: 0 leaves the
    /// generated land as it is, in a world that keeps the settings it was made with.
    pub size: i32,
    /// How many chunks above the ground it clears.
    pub height: i32,
    /// Where its centre is, in chunks from the spawn's, (x, z): `(0, -6)` puts a scene of size 4 wholly
    /// north of the spawn, two chunks away, where a player who comes looks.
    #[serde(default)]
    pub centre: (i32, i32),
    /// What each character of the patterns stands for: a block, with the values of its state that
    /// are not its default ones (`ns:block[facing=east]`). `.` is air.
    pub blocks: BTreeMap<char, String>,
    /// What the others stand for: a stack that lies on the bottom of that cell, for ever (ADR 0091).
    #[serde(default)]
    pub stacks: BTreeMap<char, LaidStack>,
    pub stations: Vec<Station>,
}

/// A stack of items that lies in the scene.
#[derive(Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct LaidStack {
    /// `pack:name`.
    pub item: String,
    pub count: NonZeroU16,
}

/// A pattern and where its copies go.
#[derive(Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Station {
    /// Said in errors, and by who reads the scene.
    pub name: String,
    /// Where the first copy's corner is, (x, z).
    pub at: (i32, i32),
    /// How many copies, along x and along z.
    pub copies: (i32, i32),
    /// From one copy to the next.
    pub step: (i32, i32),
    /// From the ground up; each layer's rows from north to south, their characters from west to
    /// east.
    pub layers: Vec<Vec<String>>,
}

/// What [`lay_scene`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Laid {
    /// The corner the scene's positions start from, on its ground.
    pub origin: BlockPos,
    /// Chunks written.
    pub chunks: usize,
    /// Blocks its stations set.
    pub blocks: usize,
    /// Stacks of items they lay.
    pub stacks: usize,
}

/// The stacks of each chunk, in the order of their slots: where each lies, and what it is.
type StacksByChunk<'a> = BTreeMap<ChunkPos, Vec<(SubBlockPos, &'a LaidStack)>>;

/// The state a scene's `text` names: its block's default one, but for the values it gives.
fn state_of(registry: &BlockRegistry, text: &str) -> anyhow::Result<BlockId> {
    let key = StateKey::parse(text)?;
    let block = registry
        .type_of(key.block())
        .with_context(|| format!("no block `{}`", key.block()))?;
    let mut id = registry
        .default_state(block)
        .context("a block without a state")?;
    for (name, value) in key.properties() {
        let property = registry
            .property_id(block, name)
            .with_context(|| format!("`{text}`: no property `{name}`"))?;
        let value = registry
            .properties(block)
            .get(usize::from(property.0))
            .and_then(|def| def.values.iter().position(|known| known == value))
            .and_then(|index| u16::try_from(index).ok())
            .with_context(|| format!("`{text}`: `{name}` has no value `{value}`"))?;
        id = registry
            .with_property(id, property, value)
            .with_context(|| format!("`{text}` is no state"))?;
    }
    Ok(id)
}

impl Scene {
    /// Every chunk of the scene whose corner is at `origin`, that of a chunk: the ground's under
    /// it, then what stands on it. Refused: a station out of the scene, two in one cell, a block the
    /// world does not have.
    pub(crate) fn chunks(
        &self,
        registry: &BlockRegistry,
        origin: ChunkPos,
    ) -> anyhow::Result<(BTreeMap<ChunkPos, ChunkCells>, usize)> {
        ensure!(
            (0..=MAX_SIZE).contains(&self.size) && (1..=MAX_HEIGHT).contains(&self.height),
            "a scene goes from 0 to {MAX_SIZE} chunks each way and is 1 to {MAX_HEIGHT} high"
        );
        let ground = state_of(registry, &self.ground).context("ground")?;
        let mut states = BTreeMap::from([('.', BlockId::AIR)]);
        for (&letter, text) in &self.blocks {
            let id = state_of(registry, text).with_context(|| format!("blocks, `{letter}`"))?;
            ensure!(
                states.insert(letter, id).is_none(),
                "blocks: `{letter}` is always air"
            );
        }
        let mut cells: BTreeMap<ChunkPos, BTreeMap<usize, BlockId>> = BTreeMap::new();
        let mut set = 0;
        for station in &self.stations {
            let mut lay = |x: i32, y: i32, z: i32, letter: char| -> anyhow::Result<()> {
                if self.stacks.contains_key(&letter) {
                    return Ok(());
                }
                let id = *states
                    .get(&letter)
                    .with_context(|| format!("no block for `{letter}`"))?;
                if id == BlockId::AIR {
                    return Ok(());
                }
                let (chunk, local) = self.cell(origin, (x, y, z))?.split();
                let taken = cells.entry(chunk).or_default().insert(local.index(), id);
                ensure!(taken.is_none(), "({x}, {y}, {z}) is set twice");
                set += 1;
                Ok(())
            };
            station
                .each(&mut lay)
                .with_context(|| format!("station `{}`", station.name))?;
        }
        let mut chunks = BTreeMap::new();
        for x in -self.size..self.size {
            for z in -self.size..self.size {
                chunks.insert(
                    origin.offset(x, -1, z),
                    ChunkStorage::Uniform(ground).into(),
                );
                for y in 0..self.height {
                    let pos = origin.offset(x, y, z);
                    let laid = cells.get(&pos);
                    let layer = |fluid: bool| {
                        ChunkStorage::from_fn(|local| {
                            laid.and_then(|laid| laid.get(&local.index()).copied())
                                .filter(|&id| registry.fluid(id).is_some() == fluid)
                                .unwrap_or(BlockId::AIR)
                        })
                    };
                    let fluids = layer(true);
                    let mut chunk = ChunkCells::from(layer(false));
                    chunk.fluids =
                        (fluids != ChunkStorage::Uniform(BlockId::AIR)).then_some(fluids);
                    chunks.insert(pos, chunk);
                }
            }
        }
        for (pos, laid) in &cells {
            for &id in laid.values() {
                ensure!(
                    registry.fluid(id).is_some() || registry.is_normal_cell(Cell::single(id)),
                    "chunk {pos:?}: a block that cannot be alone in its cell"
                );
            }
        }
        Ok((chunks, set))
    }

    /// Every stack of the scene whose corner is at `origin`. Refused: one out of the scene, of no item
    /// the content has or of more than one holds, or whose character is a block's too.
    pub(crate) fn stacks_of(
        &self,
        items: &ItemRegistry,
        origin: ChunkPos,
    ) -> anyhow::Result<StacksByChunk<'_>> {
        for (letter, LaidStack { item, count }) in &self.stacks {
            ensure!(
                *letter != '.' && !self.blocks.contains_key(letter),
                "stacks: `{letter}` is a block already"
            );
            let most = (items.id_of(item).and_then(|id| items.get(id)))
                .with_context(|| format!("stacks, `{letter}`: no item `{item}`"))?
                .max_stack;
            ensure!(
                count.get() <= most,
                "stacks, `{letter}`: {count} of `{item}`, {most} at most"
            );
        }
        let mut stacks = StacksByChunk::new();
        for station in &self.stations {
            let mut lay = |x: i32, y: i32, z: i32, letter: char| -> anyhow::Result<()> {
                let Some(stack) = self.stacks.get(&letter) else {
                    return Ok(());
                };
                let cell = self.cell(origin, (x, y, z))?;
                let mut at = SubBlockPos::from_block(cell);
                at.x += SUB_BLOCK_UNITS / 2;
                at.z += SUB_BLOCK_UNITS / 2;
                let here = stacks.entry(cell.chunk()).or_default();
                ensure!(
                    here.len() < MAX_LYING_STACKS,
                    "more than {MAX_LYING_STACKS} stacks in one chunk"
                );
                here.push((at, stack));
                Ok(())
            };
            station
                .each(&mut lay)
                .with_context(|| format!("station `{}`", station.name))?;
        }
        Ok(stacks)
    }

    /// The cell of the world at (x, y, z) in the scene whose corner is at `origin`.
    fn cell(&self, origin: ChunkPos, (x, y, z): (i32, i32, i32)) -> anyhow::Result<BlockPos> {
        let (reach, top) = (self.size * CHUNK_SIZE, self.height * CHUNK_SIZE);
        ensure!(
            (-reach..reach).contains(&x) && (-reach..reach).contains(&z) && y < top,
            "({x}, {y}, {z}) is out of the scene"
        );
        let corner = origin.block(LocalPos::default());
        Ok(BlockPos::new(corner.x + x, corner.y + y, corner.z + z))
    }
}

impl Station {
    /// Every character of every copy, with where it goes.
    fn each(
        &self,
        lay: &mut impl FnMut(i32, i32, i32, char) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let (along, across) = self.copies;
        if along < 1 || across < 1 || along.saturating_mul(across) > MAX_COPIES {
            bail!("1 to {MAX_COPIES} copies");
        }
        for (row, column) in (0..across).flat_map(|z| (0..along).map(move |x| (z, x))) {
            let (x, z) = (
                self.at.0.saturating_add(self.step.0.saturating_mul(column)),
                self.at.1.saturating_add(self.step.1.saturating_mul(row)),
            );
            for (y, layer) in (0..).zip(&self.layers) {
                for (south, line) in (0..).zip(layer) {
                    for (east, letter) in (0..).zip(line.chars()) {
                        lay(x.saturating_add(east), y, z.saturating_add(south), letter)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Writes `scene` in `world`, at its spawn: over the generated land, and over what an earlier run
/// left there, but for stacks of items: a scene that has some is refused where some lie already.
/// Start-up only: it blocks.
pub fn lay_scene(world: &mut LoadedWorld, scene: &Scene) -> anyhow::Result<Laid> {
    let generator = world.generator().context("world generator")?;
    let (along, across) = scene.centre;
    ensure!(
        [along, across]
            .iter()
            .all(|away| (-MAX_AWAY..=MAX_AWAY).contains(away)),
        "centre: at most {MAX_AWAY} chunks away"
    );
    let origin = (spawn_feet(&generator).block().chunk()).offset(along, 0, across);
    let (chunks, blocks) = scene.chunks(&world.registry, origin)?;
    let stacks = scene.stacks_of(&world.content.items, origin)?;
    if let Some((chunk, _)) = stacks.iter().find(|&(&chunk, _)| !world.lying.ready(chunk)) {
        bail!("stacks lie in {chunk:?} already");
    }
    let checkpoints = chunks
        .iter()
        .map(|(&pos, cells)| {
            let message = chunk_data_at(pos, cells, ChunkRevision(1))
                .with_context(|| format!("encoding {pos:?}"))?;
            checkpoint_from(RealmId::MAIN, &message)
                .with_context(|| format!("chunk {pos:?} cannot be saved"))
        })
        .collect::<anyhow::Result<Vec<Checkpoint>>>()?;
    let laid = Laid {
        origin: origin.block(LocalPos::default()),
        chunks: checkpoints.len(),
        blocks,
        stacks: stacks.values().map(Vec::len).sum(),
    };
    for batch in checkpoints.chunks(BATCH) {
        world
            .database
            .0
            .call_blocking(Request::CommitTick(TickBatch {
                checkpoints: batch.to_vec(),
                ..Default::default()
            }))
            .context("committing the scene")?;
    }
    for (chunk, stacks) in stacks {
        let batch = stacks_batch(world, chunk, &stacks)?;
        (world.database.0)
            .call_blocking(Request::CommitTick(batch))
            .with_context(|| format!("committing the stacks of {chunk:?}"))?;
    }
    Ok(laid)
}

/// The tick that makes `stacks` lie in `chunk`, where none does.
fn stacks_batch(
    world: &mut LoadedWorld,
    chunk: ChunkPos,
    stacks: &[(SubBlockPos, &LaidStack)],
) -> anyhow::Result<TickBatch> {
    let key = ChunkKey::main(chunk).with_context(|| format!("{chunk:?} is out of the world"))?;
    let mut batch = TickBatch::default();
    for (slot, &(at, stack)) in (0_u16..).zip(stacks) {
        let item = if let Some(item) = world.item_ids.allocate() {
            item
        } else {
            // The ids reserved at the opening are used up: the next ones, here where waiting is fine.
            world.item_ids = ItemIds::reserve(&mut world.database.0).context("item ids")?;
            world.item_ids.allocate().context("no item id left")?
        };
        batch.items.push(ItemOp::Create {
            stack: Stack {
                item,
                at: ItemSlot {
                    owner: ItemOwner::Lying(RealmId::MAIN, chunk),
                    slot,
                },
                quantity: stack.count,
            },
            name: stack.item.clone(),
        });
        batch.lying.push(LyingWrite {
            chunk: key,
            item,
            place: LyingPlace {
                at,
                left: None,
                gathered: None,
            },
        });
    }
    Ok(batch)
}

#[cfg(test)]
mod tests;
