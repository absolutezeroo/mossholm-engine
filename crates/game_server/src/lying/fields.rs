//! The stacks at rest that a field reaches (ADR 0093) move again when it comes, goes or is another: a block
//! switched on or off, set, broken or pushed, and one whose chunk came or left the memory. Only the chunks
//! where a cell changed are looked at, and what they had is compared with what they have: a field at rest costs
//! nothing (INV-30).

use std::collections::BTreeSet;

use bevy::log::warn;
use game_sim::{MOST_FIELDS, VoxelWorld, within_field};
use game_voxel::{BlockPos, ChunkPos, motion::Field};

use super::Lying;

/// Past this many fields changed in one tick, every stack of the chunks they reach wakes, instead of those
/// each of them does.
const MOST_LOOKED_FROM: usize = 64;

impl Lying {
    /// The cells `changed` did, in `world`: those that rest where a field came, went or became another are
    /// stepped again. To be called at every tick, for the chunks that came and went.
    pub(crate) fn wake_drawn(
        &mut self,
        world: &VoxelWorld,
        changed: impl IntoIterator<Item = BlockPos>,
    ) {
        let mut chunks = std::mem::take(&mut self.came_or_went);
        if !world.has_fields() && self.fields.is_empty() {
            return;
        }
        chunks.extend(changed.into_iter().map(BlockPos::chunk));
        let mut others: Vec<(BlockPos, Field)> = Vec::new();
        for chunk in chunks {
            let now: Vec<_> = world.acting_fields(chunk).collect();
            let before = self.fields.remove(&chunk).unwrap_or_default();
            others.extend(before.iter().filter(|field| !now.contains(field)));
            others.extend(now.iter().filter(|field| !before.contains(field)));
            if !now.is_empty() {
                self.fields.insert(chunk, now);
            }
            if !self.crowded && world.fields_in(chunk) > MOST_FIELDS {
                self.crowded = true;
                warn!(
                    ?chunk,
                    "a chunk holds more than {MOST_FIELDS} blocks with a `field`: the others do nothing \
                     (said once)"
                );
            }
        }
        for id in self.reached_by(&others) {
            self.wake(id);
        }
    }

    /// The stacks that `fields` reach, and more past [`MOST_LOOKED_FROM`] of them.
    fn reached_by(&self, fields: &[(BlockPos, Field)]) -> BTreeSet<game_protocol::LyingId> {
        let mut found = BTreeSet::new();
        let mut whole = BTreeSet::new();
        for (index, (cell, field)) in fields.iter().enumerate() {
            let chunks = self.chunks_from(chunks_around(*cell, field.reach));
            if index >= MOST_LOOKED_FROM {
                whole.extend(chunks);
                continue;
            }
            for (_, id) in chunks.flat_map(|chunk| self.in_chunk(chunk)) {
                let middle = self.stacks.get(&id).map(|lies| lies.body.middle());
                if middle.is_some_and(|middle| within_field(*cell, field, middle).is_some()) {
                    found.insert(id);
                }
            }
        }
        for chunk in whole {
            found.extend(self.in_chunk(chunk).map(|(_, id)| id));
        }
        found
    }
}

/// The lowest and the highest chunk that something at `reach` blocks of `cell` may be in.
fn chunks_around(cell: BlockPos, reach: u8) -> (ChunkPos, ChunkPos) {
    let corner = |by: i32| {
        BlockPos::new(
            cell.x.saturating_add(by),
            cell.y.saturating_add(by),
            cell.z.saturating_add(by),
        )
        .chunk()
    };
    let reach = i32::from(reach);
    (corner(-reach), corner(reach))
}
