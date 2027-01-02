//! A land laid out room by room (ADR 0109), from a plan that a pack draws (`game_content::realms::RealmPlan`): each room where it is
//! laid, a later one over the others, and air elsewhere. Nothing of it is computed by column nor remembered: a chunk is the rooms
//! that reach it.

use game_content::realms::{PlanRoom, RealmPlan};
use game_voxel::{BlockId, BlockPos, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos};

/// The rooms, where they are: generates chunks as [`crate::WorldGenerator`] does, on any thread. Cheap to clone.
#[derive(Clone, PartialEq, Debug)]
pub struct LaidLand(RealmPlan);

/// How many cells a chunk has each way, for an index.
const SIDE: usize = CHUNK_SIZE as usize;

impl LaidLand {
    #[must_use]
    pub const fn new(plan: RealmPlan) -> Self {
        Self(plan)
    }

    /// The rooms in the order they are laid, and where the lowest north-west cell of each is.
    fn laid(&self) -> impl DoubleEndedIterator<Item = (&PlanRoom, BlockPos)> {
        let lays = self.0.lays.iter();
        lays.filter_map(|&(room, at)| Some((self.0.rooms.get(room)?, at)))
    }

    /// The block at `pos`.
    #[must_use]
    pub fn block_at(&self, pos: BlockPos) -> BlockId {
        self.top_of(self.laid().rev(), pos)
    }

    /// What the first of `rooms` that has something at `pos` has there, air if none does.
    fn top_of<'a>(
        &self,
        mut rooms: impl Iterator<Item = (&'a PlanRoom, BlockPos)>,
        pos: BlockPos,
    ) -> BlockId {
        let found = rooms.find_map(|(room, from)| {
            self.0
                .block(room, [pos.x - from.x, pos.y - from.y, pos.z - from.z])
        });
        found.unwrap_or(BlockId::AIR)
    }

    /// The chunk at `pos`, compacted. Chunks outside the world are air.
    #[must_use]
    pub fn generate_chunk(&self, pos: ChunkPos) -> ChunkStorage {
        if !pos.is_in_world() {
            return ChunkStorage::Uniform(BlockId::AIR);
        }
        let corner = pos.block(LocalPos::default());
        let mut cells: Option<Vec<BlockId>> = None;
        for (room, from) in self.laid() {
            // The cells of the room that are in the chunk.
            let [wide, tall, deep] = room.size;
            let along = |corner: i32, from: i32, side: i32| {
                (corner - from).max(0)..(corner + CHUNK_SIZE - from).min(side)
            };
            let (xs, ys, zs) = (
                along(corner.x, from.x, wide),
                along(corner.y, from.y, tall),
                along(corner.z, from.z, deep),
            );
            if xs.is_empty() || ys.is_empty() || zs.is_empty() {
                continue;
            }
            let cells = cells.get_or_insert_with(|| vec![BlockId::AIR; SIDE * SIDE * SIDE]);
            for y in ys {
                for z in zs.clone() {
                    for x in xs.clone() {
                        let at = BlockPos::new(from.x + x, from.y + y, from.z + z);
                        let (_, local) = at.split();
                        if let Some(block) = self.0.block(room, [x, y, z])
                            && let Some(cell) = cells.get_mut(local.index())
                        {
                            *cell = block;
                        }
                    }
                }
            }
        }
        let Some(cells) = cells else {
            return ChunkStorage::Uniform(BlockId::AIR);
        };
        let mut chunk = ChunkStorage::from_fn(|local| {
            let cell = cells.get(local.index());
            cell.copied().unwrap_or(BlockId::AIR)
        });
        chunk.compact();
        chunk
    }

    /// The highest cell of the column `(x, z)` whose block `is` what is looked for, and that block; `None` where there is none.
    #[must_use]
    pub fn highest(&self, x: i32, z: i32, is: impl Fn(BlockId) -> bool) -> Option<(i32, BlockId)> {
        // Few of a plan's: the others are not asked at each cell.
        let here = self.laid().filter(|(room, from)| {
            let [wide, _, deep] = room.size;
            (from.x..from.x + wide).contains(&x) && (from.z..from.z + deep).contains(&z)
        });
        let here: Vec<_> = here.collect();
        let (lowest, past) = here
            .iter()
            .fold((i32::MAX, i32::MIN), |(lowest, past), (room, from)| {
                (lowest.min(from.y), past.max(from.y + room.size[1]))
            });
        (lowest..past).rev().find_map(|y| {
            let block = self.top_of(here.iter().rev().copied(), BlockPos::new(x, y, z));
            is(block).then_some((y, block))
        })
    }
}

#[cfg(test)]
mod tests;
