//! What the blocks that went are to leave on the ground still (ADR 0092): the items drawn that are no stack
//! yet, and the containers whose stacks are to come out. [`super::give_blocks`] alone fills it and settles it.
//!
//! What is not settled in the tick that drew it is written in that tick's batch, with the change of the block,
//! and written again, shorter, with the stacks that are made of it: a stop of the server neither loses it nor
//! gives it twice, and nothing is drawn again. A chunk that left memory keeps what it is owed until it is back,
//! in this run or another.
//!
//! What a chunk out of memory is owed is an entry of a list, looked at once a tick, not a cost of the world:
//! there is one only where a block went and its chunk left within a few ticks.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::items::ItemRegistry;
use game_persistence::{DbClient, DbError, OwedChunk, OwedGive, OwedWhat};
use game_sim::{TICK_HZ, VoxelWorld};
use game_voxel::{BlockPos, ChunkPos, ItemTypeId};

use crate::world::ChunkSaves;

/// What goes within a cube of so many cells is one pile: a part of a chunk, never of two.
const PILE_CELLS: i32 = 4;
/// The most piles owed at once in the chunks in memory, and the ticks one waits there for its chunk's stacks to
/// be read.
const MAX_OWED: usize = 4096;
const OWED_FOR: u32 = 30 * TICK_HZ;
/// The tick a container that cannot be read is tried again at: never in this stay of its chunk in memory.
pub(super) const NEVER: u32 = u32::MAX;

/// So many of an item, to lie in a cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Pile {
    /// Where the first of the blocks it comes from was.
    pub cell: BlockPos,
    pub count: u32,
    /// The tick it is given up at.
    pub until: u32,
}

/// The cube of the blocks, the item, and its data.
type PileKey = ([i32; 3], ItemTypeId, Option<Arc<[u8]>>);

/// What one chunk is owed.
#[derive(Default, Debug)]
pub(super) struct OfChunk {
    /// By the cube their blocks were in, and what their items carry.
    pub piles: BTreeMap<PileKey, Pile>,
    /// The cells whose container went before its stacks came out of it, and the tick each is tried again at.
    pub spilling: BTreeMap<BlockPos, u32>,
    /// Items of types the content lost: kept as they were written, for the day it has them again.
    unknown: Vec<OwedGive>,
    /// Whether the chunk was in memory when it was last looked at.
    pub here: bool,
    /// Whether the world database holds a list for it, or will once what is recorded is written.
    written: bool,
    /// Whether the list is another than what was recorded last.
    pub changed: bool,
}

/// What the operator was told, once in a run each: of a full chunk, and of items that were lost.
#[derive(Default, Debug)]
pub(super) struct Told {
    pub full: bool,
    lost: bool,
}

/// By chunk, all that is owed.
#[derive(Resource, Default, Debug)]
pub struct OwedGives {
    pub(super) chunks: BTreeMap<ChunkPos, OfChunk>,
    pub(super) told: Told,
    /// The piles of the chunks in memory.
    near: usize,
}

impl Told {
    /// Says once in a run that what blocks give was not made.
    pub fn lost(&mut self, why: &str) {
        if !std::mem::replace(&mut self.lost, true) {
            warn!(why, "items that blocks gave are lost");
        }
    }
}

impl OwedGives {
    /// What the last run of the world `client` serves left owed, none of it settled yet. Start-up only: it
    /// blocks.
    pub fn saved(client: &mut DbClient, items: &ItemRegistry) -> Result<Self, DbError> {
        Ok(Self::stored_in(client.owed_blocking()?, items))
    }

    pub(super) fn stored_in(stored: Vec<OwedChunk>, items: &ItemRegistry) -> Self {
        let mut owed = Self::default();
        for OwedChunk { chunk, list } in stored {
            let pos = chunk.pos();
            let mut of = OfChunk {
                written: true,
                ..OfChunk::default()
            };
            for give in list {
                let cell = pos.block(give.local);
                match &give.what {
                    OwedWhat::Container => {
                        of.spilling.insert(cell, 0);
                    }
                    OwedWhat::Items { name, count, data } => match items.id_of(name) {
                        Some(item) => {
                            let data = data.as_deref().map(Arc::from);
                            // Its time begins once its chunk is in memory.
                            of.add(cell, (item, data), count.get(), 0);
                        }
                        None => of.unknown.push(give),
                    },
                }
            }
            owed.chunks.insert(pos, of);
        }
        owed
    }

    pub(super) fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// `count` of `item`, with this data, are to lie in `cell`.
    pub(super) fn add(
        &mut self,
        cell: BlockPos,
        what: (ItemTypeId, Option<Arc<[u8]>>),
        count: u32,
        now: u32,
    ) {
        let of = self.chunks.entry(cell.chunk()).or_default();
        let key = (cube_of(cell), what.0, what.1);
        let begins = !of.piles.contains_key(&key);
        if begins && self.near >= MAX_OWED {
            self.told.lost("too many are to be made at once");
            return;
        }
        self.near += usize::from(begins);
        of.add(cell, (key.1, key.2), count, now.saturating_add(OWED_FOR));
        of.changed = true;
    }

    /// The stacks of the container that was in `cell` are to come out.
    pub(super) fn spills(&mut self, cell: BlockPos, now: u32) {
        let of = self.chunks.entry(cell.chunk()).or_default();
        of.spilling.insert(cell, now);
        of.changed = true;
    }

    /// Which chunks are in memory at `now`: the time of what one is owed begins when it comes.
    pub(super) fn look(&mut self, world: &VoxelWorld, now: u32) {
        self.near = 0;
        for (&chunk, of) in &mut self.chunks {
            let came = !std::mem::replace(&mut of.here, world.chunk(chunk).is_some());
            if !of.here {
                continue;
            }
            self.near += of.piles.len();
            if came {
                for pile in of.piles.values_mut() {
                    pile.until = now.saturating_add(OWED_FOR);
                }
                for at in of.spilling.values_mut() {
                    *at = now;
                }
            }
        }
    }

    /// Records what changed, for the tick's batch, and forgets the chunks that are owed nothing more. One owed
    /// and settled between two calls is written nowhere.
    pub(super) fn record(&mut self, items: &ItemRegistry, saves: &mut ChunkSaves) {
        self.chunks.retain(|&chunk, of| {
            if std::mem::take(&mut of.changed) {
                let list = of.list(items);
                let some = !list.is_empty();
                if some || of.written {
                    saves.record_owed(chunk, list);
                    of.written = some;
                }
            }
            !(of.piles.is_empty() && of.spilling.is_empty() && of.unknown.is_empty())
        });
    }
}

impl OfChunk {
    fn add(
        &mut self,
        cell: BlockPos,
        (item, data): (ItemTypeId, Option<Arc<[u8]>>),
        count: u32,
        until: u32,
    ) {
        let key = (cube_of(cell), item, data);
        let pile = self.piles.entry(key).or_insert(Pile {
            cell,
            count: 0,
            until,
        });
        pile.count = pile.count.saturating_add(count);
    }

    /// As the world database holds it.
    fn list(&self, items: &ItemRegistry) -> Vec<OwedGive> {
        let containers = self.spilling.keys().map(|cell| OwedGive {
            local: cell.split().1,
            what: OwedWhat::Container,
        });
        let piles = self.piles.iter().filter_map(|((_, item, data), pile)| {
            Some(OwedGive {
                local: pile.cell.split().1,
                what: OwedWhat::Items {
                    name: items.get(*item)?.name.clone(),
                    count: NonZeroU32::new(pile.count)?,
                    data: data.as_deref().map(<[u8]>::to_vec),
                },
            })
        });
        let unknown = self.unknown.iter().cloned();
        containers.chain(piles).chain(unknown).collect()
    }
}

fn cube_of(cell: BlockPos) -> [i32; 3] {
    [cell.x, cell.y, cell.z].map(|axis| axis.div_euclid(PILE_CELLS))
}
