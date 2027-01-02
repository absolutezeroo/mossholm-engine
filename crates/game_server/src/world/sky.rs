//! What the server knows of the open sky (ADR 0042, amendment of the open sky).
//!
//! A chunk's **blockers** are its columns holding a cell the sky cannot fall through
//! (`game_voxel::light::blocker_columns`, computed off the tick by the acquire task). A chunk's
//! **open mask** is the columns with no blocker in any layer above it, to the world's top. The
//! server knows each layer above a chunk one of three ways:
//!
//! - **loaded**: its own blockers, kept in step with every changed cell;
//! - **stored**: a chunk not loaded whose blockers an edit changed from the generated ones
//!   (the `chunk_sky` table: written in the tick's batch with that edit, read by the acquire
//!   task for its chunk's column, and kept here for the run once known);
//! - **predicted**: any other, from the generator's column tops: a column whose top solid
//!   block is at or above the layer's bottom blocks it. The prediction is monotone (a layer's
//!   predicted blockers hold those of every layer above it), so the union over the unknown
//!   layers above a chunk is the prediction of the lowest of them, one precomputed mask per
//!   layer. Exact for untouched terrain; conservative (darker) for a column dug out above an
//!   unknown layer hollow there.
//!
//! A chunk's cached `ChunkData` carries its mask. When a chunk arrives, or the frame's changed
//! cells change a loaded chunk's blockers, every loaded chunk below it in its chunk column gets
//! its mask again in one walk down to the world's bottom (unloaded layers skipped, never a
//! stop), and the clients holding one whose mask changed a `SkyChanged`
//! ([`send_sky_changes`]). Never a sweep: the cost follows arrivals and edits (ADR 0029), at
//! most one walk of 32 layers per arrival and per changed chunk column a frame.

use crate::realm::{InRealm, MainState as _, Realms};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::*;
use game_net::WorldChannel;
use game_persistence::SkyRow;
use game_protocol::{SkyMask, WorldToClient};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockPos, BlockRegistry, CHUNK_SIZE, Cell, ChunkPos, ChunkStorage, Face, LocalPos, WORLD_MAX_Y,
    WORLD_MIN_Y, chunk::ColumnMask, light::is_sky_blocker,
};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, MessageSender};

use super::ChunkMessages;
use crate::schedule::{ServerSet, Step};
use crate::streaming::ChunkStream;

/// The generator's top solid block of each column of a chunk column, indexed `x + 32 z`.
pub type ColumnTops = Arc<[i32]>;

/// The predicted blockers of each layer of a chunk column, from the world's bottom layer up
/// ([`predicted_layers`]).
pub type PredictedLayers = Arc<[ColumnMask]>;

/// What an acquired chunk brings for the sky, computed off the tick.
#[derive(Clone, Debug, Default)]
pub struct SkyFacts {
    /// Its blockers; `None` when the acquire had no registry (tests: computed on the tick
    /// from `Blocks` then).
    pub blockers: Option<ColumnMask>,
    /// Those it had before time changed its cells; `None`: the same.
    pub was: Option<ColumnMask>,
    /// Its chunk column's predicted layers (`None` with a stand-in generator without tops).
    pub predicted: Option<PredictedLayers>,
    /// The stored sky rows of its column from it up (`chunk_sky`), bottom first.
    pub rows: Vec<(ChunkPos, SkyRow)>,
}

/// One chunk column with a loaded chunk.
#[derive(Debug, Default)]
struct Column {
    predicted: Option<PredictedLayers>,
    /// The layer of its lowest generated top ([`ground_layer`]), from `predicted`.
    ground: Option<i32>,
    loaded: usize,
}

/// The chunk layer holding the lowest top of a chunk column's 1,024 block columns, from its
/// predicted layers (the highest layer every column reaches): what the streaming reaches down
/// to under a player flying high (ADR 0014 amendment of 2026-12-20). `None` when some column
/// reaches no layer.
fn ground_layer(predicted: &[ColumnMask]) -> Option<i32> {
    let (bottom, _) = layers();
    let index = predicted
        .iter()
        .rposition(|mask| *mask == ColumnMask::FULL)?;
    bottom.checked_add(i32::try_from(index).ok()?)
}

/// The server's sky (module doc).
#[derive(Component, Default, Debug)]
pub struct ServerSky {
    /// Each loaded chunk's blockers.
    blockers: BTreeMap<ChunkPos, ColumnMask>,
    /// Each loaded chunk's generated blockers (its stored row's `generated`, else what it
    /// arrived with): its row exists while its blockers differ from them.
    generated: BTreeMap<ChunkPos, ColumnMask>,
    /// Stored rows' blockers of chunks not loaded, in the columns with a loaded chunk (and the
    /// `idle` ones for a moment).
    stored: BTreeMap<ChunkPos, ColumnMask>,
    columns: BTreeMap<(i32, i32), Column>,
    /// Columns whose last loaded chunk left, for [`Self::forget_idle_columns`].
    idle: BTreeSet<(i32, i32)>,
    /// Loaded chunks whose blockers changed this frame, walked down from by [`Self::flush`].
    dirty: BTreeSet<ChunkPos>,
    /// Stored rows to write, for the tick's batch ([`Self::take_rows`]).
    rows: BTreeMap<ChunkPos, Option<SkyRow>>,
    /// Chunks whose row this run wrote or deleted: once unloaded their blockers stay known as
    /// long as their column is (an acquire may have read the row before that write committed).
    written: BTreeSet<ChunkPos>,
    /// Masks changed since [`Self::take_changes`], for the clients holding those chunks.
    changes: BTreeMap<ChunkPos, SkyMask>,
    /// The columns of loaded chunks that something above them opened or closed since
    /// [`Self::take_turned`].
    turned: BTreeMap<ChunkPos, ColumnMask>,
}

/// A cell's top and bottom faces: a blocker hides one of them.
const FALL: u8 = (1 << Face::PosY as u8) | (1 << Face::NegY as u8);

/// The lowest and highest chunk layers inside the world.
fn layers() -> (i32, i32) {
    (
        BlockPos::new(0, WORLD_MIN_Y, 0).split().0.y,
        BlockPos::new(0, WORLD_MAX_Y - 1, 0).split().0.y,
    )
}

/// The predicted blockers of each layer of a chunk column from its `tops`, bottom layer first:
/// a column whose top is at or above the layer's bottom. Off the tick (the acquire task).
#[must_use]
pub fn predicted_layers(tops: &[i32]) -> PredictedLayers {
    let (bottom, top) = layers();
    let side = CHUNK_SIZE as u16;
    (bottom..=top)
        .map(|y| {
            let floor = ChunkPos::new(0, y, 0).block(LocalPos::default()).y;
            let mut blocked = ColumnMask::EMPTY;
            for z in 0..side {
                for x in 0..side {
                    let column_top = tops
                        .get(usize::from(x + z * side))
                        .copied()
                        .unwrap_or(i32::MIN);
                    if column_top >= floor {
                        blocked.insert(x, z);
                    }
                }
            }
            blocked
        })
        .collect()
}

/// The mask a cached `ChunkData` carries.
fn message_sky(messages: &mut ChunkMessages, pos: ChunkPos) -> Option<&mut SkyMask> {
    match messages.0.get_mut(&pos) {
        Some(WorldToClient::ChunkData { sky, .. }) => Some(sky),
        _ => None,
    }
}

/// The union of a column's layers walked from the top down: the known layers' blockers, and
/// the lowest unknown layer met so far (its prediction stands for every unknown one above).
#[derive(Clone, Copy, Default)]
struct Above {
    known: ColumnMask,
    lowest_unknown: Option<i32>,
}

impl ServerSky {
    /// Chunk `pos` entered the loaded world with its `blockers` and `facts` (its column's
    /// prediction and stored rows); its cached message (in `messages`) gets its mask, and the
    /// loaded chunks below it theirs.
    pub fn integrate(
        &mut self,
        pos: ChunkPos,
        blockers: ColumnMask,
        facts: SkyFacts,
        messages: &mut ChunkMessages,
    ) {
        let mut generated = facts.was.unwrap_or(blockers);
        for (chunk, row) in facts.rows {
            if chunk == pos {
                generated = row.generated;
            } else if !self.blockers.contains_key(&chunk) {
                // What this run knows is newer than what the acquire read.
                self.stored.entry(chunk).or_insert(row.columns);
            }
        }
        self.stored.remove(&pos);
        if facts.was.is_some_and(|was| was != blockers) {
            // As for an edit ([`Self::cell_changed`]).
            self.write_row(pos, blockers, generated);
        }
        if self.blockers.insert(pos, blockers).is_none() {
            let column = self.columns.entry((pos.x, pos.z)).or_default();
            column.loaded = column.loaded.saturating_add(1);
            if column.predicted.is_none() {
                column.ground = facts.predicted.as_deref().and_then(ground_layer);
                column.predicted = facts.predicted;
            }
        }
        self.generated.entry(pos).or_insert(generated);
        let mask = SkyMask::of(self.open_mask(pos));
        if let Some(sky) = message_sky(messages, pos) {
            *sky = mask;
        }
        self.refresh_below(pos, messages);
    }

    /// Chunk `pos` left the loaded world. A chunk whose blockers differ from its generated
    /// ones has its row on disk (written with the edit that changed them, confirmed before any
    /// unload): kept as stored, as is one whose row this run wrote or deleted. The masks below
    /// are kept: the blocks above did not change.
    pub fn unloaded(&mut self, pos: ChunkPos) {
        let Some(blockers) = self.blockers.remove(&pos) else {
            return;
        };
        let generated = self.generated.remove(&pos).unwrap_or(blockers);
        if blockers != generated || self.written.contains(&pos) {
            self.stored.insert(pos, blockers);
        }
        let column = (pos.x, pos.z);
        if let Some(entry) = self.columns.get_mut(&column) {
            entry.loaded = entry.loaded.saturating_sub(1);
            if entry.loaded == 0 {
                self.columns.remove(&column);
                self.idle.insert(column);
            }
        }
        self.dirty.remove(&pos);
        self.changes.remove(&pos);
        self.turned.remove(&pos);
    }

    /// The columns with no loaded chunk any more forget their rows, so the memory follows the
    /// loaded columns: the next acquire there reads them again, from a database that holds
    /// every write (a chunk unloads only once confirmed). A column with rows this run wrote
    /// waits while one of its chunks is `acquiring`: that acquire may have read before the last
    /// of them committed, and what this run knows is newer.
    pub(crate) fn forget_idle_columns(&mut self, acquiring: impl Fn(ChunkPos) -> bool) {
        let (bottom, top) = layers();
        for (x, z) in std::mem::take(&mut self.idle) {
            if self.columns.contains_key(&(x, z)) {
                continue;
            }
            let chunks = (bottom..=top).map(move |y| ChunkPos::new(x, y, z));
            let written = chunks.clone().any(|chunk| self.written.contains(&chunk));
            if written && chunks.clone().any(&acquiring) {
                self.idle.insert((x, z));
                continue;
            }
            for chunk in chunks {
                self.stored.remove(&chunk);
                if written {
                    self.written.remove(&chunk);
                }
            }
        }
    }

    /// The cell at `pos` changed in `world`: its column of its chunk is judged again. When it
    /// starts or stops holding a blocker, the chunk's stored row is set (or deleted, back to
    /// its generated blockers) and the chunk is walked down from at the next [`Self::flush`].
    pub fn cell_changed(&mut self, world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) {
        let (chunk, local) = pos.split();
        let Some(&before) = self.blockers.get(&chunk) else {
            return;
        };
        let (x, z) = (local.x(), local.z());
        let blocked = column_blocked(world, registry, chunk, x, z);
        if blocked == before.contains(x, z) {
            return;
        }
        let mut after = before;
        if blocked {
            after.insert(x, z);
        } else {
            after.remove(x, z);
        }
        self.blockers.insert(chunk, after);
        let generated = self.generated.get(&chunk).copied().unwrap_or(before);
        self.write_row(chunk, after, generated);
        self.dirty.insert(chunk);
    }

    /// The blockers of `chunk` changed to `after`: its stored row is set, or deleted when they are
    /// those it was `generated` with.
    fn write_row(&mut self, chunk: ChunkPos, after: ColumnMask, generated: ColumnMask) {
        let row = (after != generated).then_some(SkyRow {
            columns: after,
            generated,
        });
        self.rows.insert(chunk, row);
        self.written.insert(chunk);
    }

    /// Walks down once from the highest changed chunk of each chunk column (its walk covers
    /// the changed chunks below it).
    pub fn flush(&mut self, messages: &mut ChunkMessages) {
        let mut highest = BTreeMap::<(i32, i32), ChunkPos>::new();
        for pos in std::mem::take(&mut self.dirty) {
            highest
                .entry((pos.x, pos.z))
                .and_modify(|top| {
                    if pos.y > top.y {
                        *top = pos;
                    }
                })
                .or_insert(pos);
        }
        for pos in highest.into_values() {
            self.refresh_below(pos, messages);
        }
    }

    /// The stored rows to write in this tick's batch, by chunk (`None`: deleted).
    pub fn take_rows(&mut self) -> BTreeMap<ChunkPos, Option<SkyRow>> {
        std::mem::take(&mut self.rows)
    }

    /// The masks changed since the last call, by chunk (a chunk changed twice sends its last).
    pub fn take_changes(&mut self) -> BTreeMap<ChunkPos, SkyMask> {
        std::mem::take(&mut self.changes)
    }

    /// The columns of the loaded chunks that a chunk above theirs opened to the sky or closed since
    /// the last call: what stands there and looks at the sky may see another one. Of a
    /// change in their own chunk, they are told by the change.
    pub(crate) fn take_turned(&mut self) -> BTreeMap<ChunkPos, ColumnMask> {
        std::mem::take(&mut self.turned)
    }

    /// The lowest ground layer of chunk column `(x, z)` and its eight neighbours, among those
    /// with a loaded chunk and a prediction (the generated terrain: what the streaming
    /// reaches down to, ADR 0014 amendment of 2026-12-20); `None` when none is known.
    /// Nine map lookups.
    pub fn ground_near(&self, x: i32, z: i32) -> Option<i32> {
        (-1..=1)
            .flat_map(|dz| (-1..=1).map(move |dx| (dx, dz)))
            .filter_map(|(dx, dz)| {
                let key = (x.checked_add(dx)?, z.checked_add(dz)?);
                self.columns.get(&key)?.ground
            })
            .min()
    }

    /// The open mask of chunk `pos`: the columns no layer above it blocks.
    #[must_use]
    pub fn open_mask(&self, pos: ChunkPos) -> ColumnMask {
        self.blocked(pos, self.above(pos)).complement()
    }

    /// Whether a layer above `pos` blocks its column `(x, z)`: what [`Self::open_mask`] says of one
    /// column, without the masks of the others.
    fn column_covered(&self, pos: ChunkPos, x: u16, z: u16) -> bool {
        let (_, top) = layers();
        let mut lowest_unknown = None;
        for y in pos.y.saturating_add(1)..=top {
            match self.known(ChunkPos::new(pos.x, y, pos.z)) {
                Some(blockers) if blockers.contains(x, z) => return true,
                Some(_) => {}
                None => lowest_unknown = lowest_unknown.or(Some(y)),
            }
        }
        self.predicted(pos, lowest_unknown)
            .is_some_and(|predicted| predicted.contains(x, z))
    }

    /// The highest block of the column `(x, z)` that stops the sky's fall; `None` when it is in no chunk of
    /// `world`, as far as the server knows.
    pub(crate) fn top_of(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        (x, z): (i32, i32),
    ) -> Option<i32> {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        let (bottom, top) = layers();
        let pos = (bottom..=top)
            .rev()
            .map(|y| ChunkPos::new(chunk.x, y, chunk.z))
            .find(|pos| {
                (self.blockers.get(pos)).is_some_and(|there| there.contains(local.x(), local.z()))
            })?;
        if self.column_covered(pos, local.x(), local.z()) {
            return None;
        }
        let floor = pos.block(LocalPos::default()).y;
        (floor..floor + CHUNK_SIZE).rev().find(|&y| {
            (world.cell(BlockPos::new(x, y, z))).is_some_and(|cell| cell_blocks(registry, cell))
        })
    }

    /// Whether the sky falls down to the cell `at` of `world`: nothing over it stops it.
    pub(crate) fn falls_to(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        at: BlockPos,
    ) -> bool {
        let (chunk, local) = at.split();
        let top = chunk.block(LocalPos::default()).y + CHUNK_SIZE;
        let stops = |y| {
            (world.cell(BlockPos::new(at.x, y, at.z)))
                .is_some_and(|cell| cell_blocks(registry, cell))
        };
        !self.column_covered(chunk, local.x(), local.z()) && !(at.y + 1..top).any(stops)
    }

    /// The chunks it knows as loaded (tests).
    #[cfg(test)]
    pub(crate) fn loaded(&self) -> usize {
        self.blockers.len()
    }

    /// The rows it keeps for chunks not loaded, and the chunks whose row it wrote (tests).
    #[cfg(test)]
    pub(crate) fn kept(&self) -> (usize, usize) {
        (self.stored.len(), self.written.len())
    }

    /// A layer's blockers when known: loaded, else stored.
    fn known(&self, pos: ChunkPos) -> Option<ColumnMask> {
        self.blockers
            .get(&pos)
            .or_else(|| self.stored.get(&pos))
            .copied()
    }

    /// The chunks of the chunk column `(x, z)` loaded in `world`, from the highest down, each with
    /// its hidden columns: those where a layer above it that is not loaded stops the sky's fall, as
    /// far as the server knows. Something stands there that no walk down the loaded chunks has seen.
    /// One walk, what is above carried down.
    pub(crate) fn loaded_down<'w>(
        &self,
        world: &'w VoxelWorld,
        (x, z): (i32, i32),
    ) -> Vec<(ChunkPos, &'w ChunkStorage, ColumnMask)> {
        let (bottom, top) = layers();
        let mut above = Above::default();
        let mut loaded = Vec::new();
        for y in (bottom..=top).rev() {
            let pos = ChunkPos::new(x, y, z);
            match world.chunk(pos) {
                Some(blocks) => loaded.push((pos, blocks, self.blocked(pos, above))),
                None => self.add(&mut above, pos),
            }
        }
        loaded
    }

    /// The layers strictly above `pos` to the world's top.
    fn above(&self, pos: ChunkPos) -> Above {
        let (_, top) = layers();
        let mut above = Above::default();
        for y in (pos.y.saturating_add(1)..=top).rev() {
            self.add(&mut above, ChunkPos::new(pos.x, y, pos.z));
        }
        above
    }

    /// Adds layer `pos` (the one below those `above` holds) to `above`.
    fn add(&self, above: &mut Above, pos: ChunkPos) {
        match self.known(pos) {
            Some(blockers) => above.known = above.known.union(blockers),
            None => above.lowest_unknown = Some(pos.y),
        }
    }

    /// The columns `above` blocks over chunk column `pos`'s layer.
    fn blocked(&self, pos: ChunkPos, above: Above) -> ColumnMask {
        self.predicted(pos, above.lowest_unknown)
            .map_or(above.known, |predicted| above.known.union(predicted))
    }

    /// What the generator puts from layer `lowest_unknown` of chunk column `pos` up.
    fn predicted(&self, pos: ChunkPos, lowest_unknown: Option<i32>) -> Option<ColumnMask> {
        let (bottom, _) = layers();
        let index = usize::try_from(lowest_unknown?.checked_sub(bottom)?).ok()?;
        let column = self.columns.get(&(pos.x, pos.z))?;
        column.predicted.as_ref()?.get(index).copied()
    }

    /// Every loaded chunk below `pos` to the world's bottom (layers not loaded are skipped,
    /// never a stop) gets its mask again, recorded as a change when it differs: one walk,
    /// the union carried down.
    fn refresh_below(&mut self, pos: ChunkPos, messages: &mut ChunkMessages) {
        let (bottom, _) = layers();
        let mut above = self.above(pos);
        self.add(&mut above, pos);
        for y in (bottom..pos.y).rev() {
            let below = ChunkPos::new(pos.x, y, pos.z);
            if self.blockers.contains_key(&below) {
                let mask = SkyMask::of(self.blocked(below, above).complement());
                if let Some(sky) = message_sky(messages, below)
                    && *sky != mask
                {
                    let [before, after] = [*sky, mask].map(|mask| mask.columns().rows());
                    let turned = std::array::from_fn(|z| before[z] ^ after[z]);
                    let known = self.turned.entry(below).or_default();
                    *known = known.union(ColumnMask::from_rows(turned));
                    *sky = mask;
                    self.changes.insert(below, mask);
                }
            }
            self.add(&mut above, below);
        }
    }
}

impl crate::mechanisms::OpenSky for ServerSky {
    /// Whether nothing above `pos`, in its chunk of `world` or in those above, stops the sky's fall:
    /// as of the last [`ServerSky::flush`] for the chunks above. `None`: its chunk is not loaded.
    fn sees(&self, world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> Option<bool> {
        let (chunk, local) = pos.split();
        let (x, z) = (local.x(), local.z());
        world.chunk(chunk)?;
        let blocked = (local.y() + 1..CHUNK_SIZE as u16).any(|y| {
            LocalPos::new(x, y, z)
                .and_then(|above| world.cell(chunk.block(above)))
                .is_some_and(|cell| cell_blocks(registry, cell))
        });
        Some(!blocked && !self.column_covered(chunk, x, z))
    }
}

/// Whether column `(x, z)` of loaded chunk `chunk` in `world` holds a blocker (a mixed cell
/// read whole, as `blocker_columns` does).
fn column_blocked(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    chunk: ChunkPos,
    x: u16,
    z: u16,
) -> bool {
    (0..CHUNK_SIZE as u16).any(|y| {
        LocalPos::new(x, y, z)
            .and_then(|local| world.cell(chunk.block(local)))
            .is_some_and(|cell| cell_blocks(registry, cell))
    })
}

/// Whether `cell` stops the sky's fall.
fn cell_blocks(registry: &BlockRegistry, cell: Cell) -> bool {
    if cell.is_mixed() {
        registry.cell_occluded_faces(cell) & FALL != 0
    } else {
        is_sky_blocker(registry, cell.first)
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_main::<ServerSky>().add_systems(
        Update,
        // After the tick's arrivals and edits, the dispatcher (which may edit too) and the
        // command names (both send on the world channel), before the chunk sends.
        send_sky_changes
            .in_set(ServerSet::Send)
            .before(Step::SendChunks)
            .run_if(crate::schedule::running),
    );
}

/// Sends each changed mask to the connected clients holding its chunk (sent or in flight: a
/// queued chunk goes out later with its cached mask). After the tick's arrivals and edits,
/// before the chunk sends.
pub(crate) fn send_sky_changes(
    mut skies: Realms<'_, '_, &'static mut ServerSky>,
    mut senders: Query<
        '_,
        '_,
        (&mut MessageSender<WorldToClient>, &ChunkStream, &InRealm),
        (With<ClientOf>, With<Connected>),
    >,
) {
    for &realm in &*skies.numbers() {
        let changes = skies.get_mut(realm).map(|mut sky| sky.take_changes());
        let Some(changes) = changes.filter(|changes| !changes.is_empty()) else {
            continue;
        };
        for (mut sender, stream, shown) in &mut senders {
            for (&pos, &mask) in &changes {
                if shown.0 == realm && stream.holds(pos) {
                    sender.send::<WorldChannel>(WorldToClient::SkyChanged { pos, sky: mask });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
