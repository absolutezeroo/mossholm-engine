//! Under what the columns around the camera are ([`Covers`], ADR 0081): what falls from the sky stops
//! at the highest cell a body stops at, or a fluid. Not at the sky's light, which goes through what
//! lets it through: a clear roof keeps dry as any other.
//!
//! The client looks for that cell in the chunks it holds, up from the camera's until one is missing.
//! What is above is not known; the server said which columns light reaches there ([`SkyAbove`]), and
//! the others are covered.
//!
//! A map of a column of chunks is made again when one of its chunks is not the one it was made of. It
//! keeps them (they are shared), so a chunk that is written is another one: no edit is missed, and
//! nothing has to say it.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;
use game_protocol::SkyMask;
use game_sim::VoxelWorld;
use game_voxel::chunk::ColumnMask;
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos};

/// The columns light reaches above each chunk held, as the server says them; not those it reaches
/// all.
#[derive(Resource, Default, Debug)]
pub struct SkyAbove(HashMap<ChunkPos, Box<SkyMask>>);

impl SkyAbove {
    pub(crate) fn set(&mut self, pos: ChunkPos, sky: SkyMask) {
        if sky == SkyMask::Open {
            self.0.remove(&pos);
        } else {
            self.0.insert(pos, Box::new(sky));
        }
    }

    pub(crate) fn forget(&mut self, pos: ChunkPos) {
        self.0.remove(&pos);
    }

    fn over(&self, pos: ChunkPos) -> ColumnMask {
        (self.0.get(&pos)).map_or(ColumnMask::FULL, |sky| sky.columns())
    }
}

/// The columns of a chunk, `x + 32 z`.
const COLUMNS: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;

/// What the cells of one chunk hold.
#[derive(Clone, Debug)]
struct Layers {
    blocks: Arc<ChunkStorage>,
    seconds: Option<Arc<ChunkStorage>>,
    fluids: Option<Arc<ChunkStorage>>,
}

impl Layers {
    fn of(world: &VoxelWorld, pos: ChunkPos) -> Option<Self> {
        Some(Self {
            blocks: world.shared_chunk(pos)?.clone(),
            seconds: world.second_layer(pos).cloned(),
            fluids: world.fluid_layer(pos).cloned(),
        })
    }

    fn is(&self, other: &Self) -> bool {
        let same = |a: &Option<Arc<ChunkStorage>>, b: &Option<Arc<ChunkStorage>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        Arc::ptr_eq(&self.blocks, &other.blocks)
            && same(&self.seconds, &other.seconds)
            && same(&self.fluids, &other.fluids)
    }

    fn all(&self) -> impl Iterator<Item = &ChunkStorage> {
        std::iter::once(&self.blocks)
            .chain(&self.seconds)
            .chain(&self.fluids)
            .map(|layer| &**layer)
    }

    /// Whether one of its cells may stop what falls: most chunks above the land hold none.
    fn may_stop(&self, blocks: &BlockRegistry) -> bool {
        let may = |layer: &ChunkStorage| {
            let ids = layer.palette();
            ids.is_none_or(|ids| ids.iter().any(|id| top(blocks, *id).is_some()))
        };
        self.all().any(may)
    }

    /// How high what falls stops in a cell, in sixteenths; `None` if it goes through.
    fn stops_at(&self, local: LocalPos, blocks: &BlockRegistry) -> Option<i16> {
        self.all()
            .filter_map(|layer| top(blocks, layer.get(local)))
            .max()
    }
}

/// The top of what a body stops at in a cell that holds `id`, or of its fluid, in sixteenths.
fn top(blocks: &BlockRegistry, id: BlockId) -> Option<i16> {
    let boxes = blocks.collision(id).boxes().iter();
    let fluid = blocks.fluid(id).map(|_| FLUID_TOP);
    let highest = boxes.map(|one| i16::from(one.max[1]).min(16)).max();
    highest.max(fluid)
}

/// About where the surface of a fluid is drawn in its cell.
const FLUID_TOP: i16 = 14;

/// A column under something unknown, or known to be covered higher than what is held.
const COVERED: i16 = i16::MAX;
/// A column with nothing down to the lowest chunk looked at.
const OPEN: i16 = i16::MIN;

/// The columns of one column of chunks.
struct Column {
    /// The Y of its highest chunk, and each from there down.
    top: i32,
    made_of: Vec<Layers>,
    open: ColumnMask,
    /// How high each is covered, in sixteenths of a block.
    covers: Box<[i16; COLUMNS]>,
}

impl Column {
    fn new(top: i32, made_of: Vec<Layers>, open: ColumnMask, blocks: &BlockRegistry) -> Self {
        let mut covers = Box::new([OPEN; COLUMNS]);
        let side = CHUNK_SIZE as u16;
        let mut left: Vec<(u16, u16)> = Vec::with_capacity(COLUMNS);
        for (z, x) in (0..side).flat_map(|z| (0..side).map(move |x| (z, x))) {
            if open.contains(x, z) {
                left.push((x, z));
            } else {
                covers[usize::from(z * side + x)] = COVERED;
            }
        }
        for (down, layers) in made_of.iter().enumerate() {
            if left.is_empty() {
                break;
            }
            if !layers.may_stop(blocks) {
                continue;
            }
            let floor = (top - down as i32) * CHUNK_SIZE;
            left.retain(|&(x, z)| {
                let stop = (0..side).rev().find_map(|y| {
                    let high = layers.stops_at(LocalPos::new(x, y, z)?, blocks)?;
                    let stop = (floor + i32::from(y)) * 16 + i32::from(high);
                    Some(stop.clamp(i32::from(OPEN) + 1, i32::from(COVERED) - 1) as i16)
                });
                if let Some(stop) = stop {
                    covers[usize::from(z * side + x)] = stop;
                }
                stop.is_none()
            });
        }
        Self {
            top,
            made_of,
            open,
            covers,
        }
    }
}

/// Under what the columns around the camera are (module doc).
#[derive(Default)]
pub struct Covers {
    columns: HashMap<(i32, i32), Column>,
    /// Changes with them.
    version: u64,
}

impl Covers {
    /// Follows what is held within `reach` blocks of `eye`.
    pub fn follow(
        &mut self,
        eye: BlockPos,
        reach: i32,
        world: &VoxelWorld,
        above: &SkyAbove,
        blocks: &BlockRegistry,
    ) {
        let (low, high) = (
            BlockPos::new(eye.x - reach, eye.y - reach, eye.z - reach).chunk(),
            BlockPos::new(eye.x + reach, eye.y, eye.z + reach).chunk(),
        );
        let before = self.columns.len();
        self.columns
            .retain(|&(x, z), _| (low.x..=high.x).contains(&x) && (low.z..=high.z).contains(&z));
        let mut changed = self.columns.len() != before;
        for x in low.x..=high.x {
            for z in low.z..=high.z {
                let held = |y: i32| Layers::of(world, ChunkPos::new(x, y, z));
                // Up from the camera's as far as they go on, then down to the lowest strip.
                let mut made_of: Vec<Layers> = (high.y..).map_while(held).collect();
                let top = high.y + made_of.len() as i32 - 1;
                made_of.reverse();
                if made_of.is_empty() {
                    changed |= self.columns.remove(&(x, z)).is_some();
                    continue;
                }
                made_of.extend((low.y..high.y).rev().map_while(held));
                let open = above.over(ChunkPos::new(x, top, z));
                let same = self.columns.get(&(x, z)).is_some_and(|known| {
                    known.top == top
                        && known.open == open
                        && known.made_of.len() == made_of.len()
                        && known.made_of.iter().zip(&made_of).all(|(a, b)| a.is(b))
                });
                if !same {
                    let column = Column::new(top, made_of, open, blocks);
                    self.columns.insert((x, z), column);
                    changed = true;
                }
            }
        }
        if changed {
            self.version += 1;
        }
    }

    /// Lets go of the chunks: nothing falls.
    pub fn forget(&mut self) {
        if !self.columns.is_empty() {
            self.columns.clear();
            self.version += 1;
        }
    }

    /// Another number each time one of them changes.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// How high the column `(x, z)` is covered, in blocks: higher than the world where it is not known
    /// to be open, lower than it where nothing was found. `None` where nothing is held.
    #[must_use]
    pub fn at(&self, x: i32, z: i32) -> Option<f32> {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        let column = self.columns.get(&(chunk.x, chunk.z))?;
        let cover = column.covers.get(local.index() % COLUMNS)?;
        Some(f32::from(*cover) / 16.0)
    }
}

#[cfg(test)]
pub(super) mod tests;
