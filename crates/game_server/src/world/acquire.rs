//! Acquire a chunk: load it from the world database, else generate it (step S4b-5c of
//! `reports/Chunk existence index.md`; ADR 0006 amendment of 2026-12-10 "chunk persistence
//! design"). The generation task became this: it runs on the server's generation pool, awaits
//! its own load answer there (never the tick), then decodes and replays the saved chunk, or
//! generates it when the database has never seen it.
//!
//! [`decide`] is the whole rule, pure: a chunk the database answered `None` for is generated;
//! a saved one is decoded; **a failed load is never generated over** (that would replace a
//! saved chunk with fresh terrain): a corrupt row is quarantined (the chunk is never loaded
//! this run), any other error is retried later.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use game_persistence::{
    ChunkBlob, ChunkKey, ChunkLoads, DbError, LoadAnswer, SkyAnswer, SkyRow, StoredChunk,
};
use game_protocol::WorldToClient;
use game_voxel::{
    BlockId, BlockRegistry, Cell, ChunkPos, ChunkRevision, ChunkStorage, FluidLayerError, LocalPos,
    SupportNeeds, SupportScan, blocker_columns, check_fluid_layers, scan_supports,
};
use game_worldgen::Generated;

use super::generation::{GenerationError, generate};
use super::sky::{SkyFacts, predicted_layers};
use super::{ChunkGenerator, ChunkPayloadError, chunk_data_at};
use crate::edit::{FallRules, FlowRules, Layers, PushRules, ResponseRules, RevertRules};

/// What to do with a load's answer.
#[derive(Debug)]
pub(crate) enum Next {
    /// Never saved (or no database): generate it.
    Generate,
    /// Saved: decode its checkpoint and replay its journal.
    Decode(StoredChunk),
    /// Unreadable (a row this build cannot read, a broken journal): never loaded this run.
    Quarantine(DbError),
    /// Not answered (a busy lock, an I/O error, the database closing): try again later.
    Retry(DbError),
}

/// The rule. `None`: no world database (tests, a server without one).
pub(crate) fn decide(lookup: Option<LoadAnswer>) -> Next {
    match lookup {
        None | Some(Ok(None)) => Next::Generate,
        Some(Ok(Some(stored))) => Next::Decode(stored),
        Some(Err(error @ DbError::Corrupt { .. })) => Next::Quarantine(error),
        Some(Err(error)) => Next::Retry(error),
    }
}

/// Why a saved chunk read from the database cannot be restored (the file is untrusted).
#[derive(Debug, thiserror::Error)]
pub enum RestoreError {
    /// Its checkpoint's bytes do not decode.
    #[error("undecodable checkpoint: {0}")]
    Undecodable(DbError),
    /// It holds a block id the world's registry does not have.
    #[error("block id {0} is not one of the world's")]
    UnknownBlock(u16),
    /// A cell and its second part make no cell (`BlockRegistry::is_normal_cell`, step M5).
    #[error("a cell holds two parts that make no cell")]
    InvalidCell,
    /// Its layers break the fluid rules (`game_voxel::check_fluid_layers`, ADR 0047).
    #[error(transparent)]
    Fluids(FluidLayerError),
    /// The restored chunk does not become a `ChunkData` payload (a bug).
    #[error("the restored chunk does not encode: {0}")]
    Encode(ChunkPayloadError),
}

/// Why a saved chunk is quarantined: never loaded this run, never generated over.
#[derive(Debug, thiserror::Error)]
pub enum UnreadableChunk {
    /// The database cannot read its rows (`DbError::Corrupt`).
    #[error(transparent)]
    Row(DbError),
    /// Its rows read, but the chunk cannot be restored from them.
    #[error(transparent)]
    Restore(RestoreError),
}

/// What a saved chunk may hold (the file is untrusted): the world's block ids and the cells
/// its registry allows, or anything (no registry: tests); with the registry, the faces its
/// blocks need a support across (ADR 0038: the checks an acquired chunk owes).
#[derive(Clone, Debug)]
pub enum SavedBlocks {
    Any,
    Of {
        registry: Arc<BlockRegistry>,
        needs: Arc<SupportNeeds>,
        /// Judge a generated chunk's interior too: the content changed since the world was
        /// last opened (a pack may have narrowed a rule the generator's blocks follow), so its
        /// blocks are no longer the generator's promise alone. Without a defect it costs no
        /// save.
        judge_generated: bool,
        /// How the world's fluids flow (ADR 0047), for the turns a saved chunk is owed.
        flow: Arc<FlowRules>,
        /// The states owed a change back (ADR 0041), for what a chunk is owed.
        reverts: Arc<RevertRules>,
        /// The blocks that come down when nothing is under them (ADR 0045), for those a saved
        /// chunk still holds in the air.
        falls: Arc<FallRules>,
        /// The blocks that push (ADR 0057), for those a chunk holds that are not where they want
        /// to be.
        pushes: Arc<PushRules>,
        /// What blocks answer to what happens to them (ADR 0058), for those that answer their
        /// chunk's coming.
        responds: Arc<ResponseRules>,
    },
}

impl SavedBlocks {
    /// The world's registry, with its support needs computed once.
    #[must_use]
    pub fn of(registry: Arc<BlockRegistry>) -> Self {
        let needs = Arc::new(SupportNeeds::of(&registry));
        Self::Of {
            registry,
            needs,
            judge_generated: false,
            flow: Arc::default(),
            reverts: Arc::default(),
            falls: Arc::default(),
            pushes: Arc::default(),
            responds: Arc::default(),
        }
    }

    /// Whether the content changed since the world was last opened
    /// ([`Self::judging_generated`]).
    pub(crate) fn judges_generated(&self) -> bool {
        matches!(
            self,
            Self::Of {
                judge_generated: true,
                ..
            }
        )
    }

    /// The same, with the world's fluids.
    #[must_use]
    pub fn flowing(mut self, rules: Arc<FlowRules>) -> Self {
        if let Self::Of { flow, .. } = &mut self {
            *flow = rules;
        }
        self
    }

    /// The same, with the states owed a change back (ADR 0041).
    #[must_use]
    pub fn reverting(mut self, rules: Arc<RevertRules>) -> Self {
        if let Self::Of { reverts, .. } = &mut self {
            *reverts = rules;
        }
        self
    }

    /// The same, with the blocks that come down (ADR 0045).
    #[must_use]
    pub fn falling(mut self, rules: Arc<FallRules>) -> Self {
        if let Self::Of { falls, .. } = &mut self {
            *falls = rules;
        }
        self
    }

    /// The same, with the blocks that push (ADR 0057).
    #[must_use]
    pub fn pushing(mut self, rules: Arc<PushRules>) -> Self {
        if let Self::Of { pushes, .. } = &mut self {
            *pushes = rules;
        }
        self
    }

    /// The same, with what blocks answer (ADR 0058).
    #[must_use]
    pub fn answering(mut self, rules: Arc<ResponseRules>) -> Self {
        if let Self::Of { responds, .. } = &mut self {
            *responds = rules;
        }
        self
    }

    /// The same, judging generated chunks' interiors too when `content_changed` (ADR 0038:
    /// the world's content hash changed at its open).
    #[must_use]
    pub fn judging_generated(mut self, content_changed: bool) -> Self {
        if let Self::Of {
            judge_generated, ..
        } = &mut self
        {
            *judge_generated = content_changed;
        }
        self
    }

    /// The open sky's facts of `cells` in chunk `pos` (ADR 0042 step L5): its blocker
    /// columns (only with a registry: without one, computed on the tick), its chunk column's
    /// predicted layers from `generator`'s tops, and the stored `rows` of its column.
    pub(crate) fn sky(
        &self,
        cells: &ChunkCells,
        pos: ChunkPos,
        generator: &ChunkGenerator,
        rows: Vec<(ChunkPos, SkyRow)>,
    ) -> SkyFacts {
        SkyFacts {
            blockers: match self {
                Self::Any => None,
                Self::Of { registry, .. } => Some(blocker_columns(
                    &cells.blocks,
                    cells.parts.as_ref(),
                    registry,
                )),
            },
            predicted: generator
                .tops(pos.x, pos.z)
                .map(|tops| predicted_layers(&tops)),
            rows,
        }
    }

    fn known(&self, block: BlockId) -> bool {
        match self {
            Self::Any => true,
            Self::Of { registry, .. } => registry.contains(block),
        }
    }

    fn is_cell(&self, cell: Cell) -> bool {
        match self {
            Self::Any => true,
            Self::Of { registry, .. } => registry.is_normal_cell(cell),
        }
    }

    /// The support checks `cells` owes (`game_voxel::scan_supports`; nothing without a
    /// registry). A `generated` chunk's interior is not judged (ADR 0038: a generator writing
    /// an unsupported block is a generator bug, tested in `game_worldgen`), unless the content
    /// changed at the world's open (`judging_generated`). With them, generated or saved, the blocks
    /// that push and are not where they want to be ([`PushRules::scan`]).
    pub(crate) fn scan(&self, cells: &ChunkCells, generated: bool) -> SupportScan {
        match self {
            Self::Any => SupportScan::default(),
            Self::Of {
                registry,
                needs,
                judge_generated,
                pushes,
                ..
            } => {
                let mut scan = scan_supports(
                    &cells.blocks,
                    cells.parts.as_ref(),
                    needs,
                    registry,
                    !generated || *judge_generated,
                );
                pushes.scan(&cells.blocks, cells.parts.as_ref(), &mut scan);
                scan
            }
        }
    }
}

impl SavedBlocks {
    /// The checks the saved chunk `cells` owes ([`Self::scan`]), with its blocks that fall and
    /// hang in the air ([`FallRules::scan`]) when it was `edited` since it was generated: what
    /// the generator left hanging stays until something near it changes.
    fn owed_checks(&self, cells: &ChunkCells, edited: bool) -> SupportScan {
        let mut scan = self.scan(cells, false);
        if edited
            && let Self::Of {
                registry, falls, ..
            } = self
        {
            falls.scan(
                registry,
                &cells.blocks,
                cells.parts.as_ref(),
                cells.fluids.as_ref(),
                &mut scan,
            );
        }
        scan
    }

    /// The cells owed a change back ([`RevertRules::scan`]), generated or saved: one rule.
    pub(crate) fn owed_reverts(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { reverts, .. } => reverts.scan(&cells.blocks, cells.parts.as_ref()),
        }
    }

    /// The cells that answer their chunk's coming ([`ResponseRules::scan`]), generated or saved.
    pub(crate) fn answers(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { responds, .. } => responds.scan(&cells.blocks, cells.parts.as_ref()),
        }
    }

    /// The fluid cells of a saved chunk that a stop or an unload left with something to do
    /// ([`FlowRules::scan`]; nothing generated flows, so a generated chunk is never asked).
    pub(crate) fn owed_flow(&self, pos: ChunkPos, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { registry, flow, .. } => flow.scan(
                registry,
                pos,
                Layers {
                    blocks: &cells.blocks,
                    parts: cells.parts.as_ref(),
                    fluids: cells.fluids.as_ref(),
                },
            ),
        }
    }
}

/// A chunk as the world holds it: its blocks, its second layer when it has mixed cells, and its
/// fluid layer when a cell holds a fluid (ADR 0047).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ChunkCells {
    pub blocks: ChunkStorage,
    pub parts: Option<ChunkStorage>,
    pub fluids: Option<ChunkStorage>,
}

/// Blocks alone.
impl From<ChunkStorage> for ChunkCells {
    fn from(blocks: ChunkStorage) -> Self {
        Self {
            blocks,
            parts: None,
            fluids: None,
        }
    }
}

/// A generated chunk (it has no mixed cell).
impl From<Generated> for ChunkCells {
    fn from(Generated { blocks, fluids }: Generated) -> Self {
        Self {
            blocks,
            parts: None,
            fluids,
        }
    }
}

impl ChunkCells {
    /// Loads the chunk into `world`, with the layers it has.
    pub(crate) fn insert_into(self, world: &mut game_sim::VoxelWorld, pos: ChunkPos) {
        match self.parts {
            Some(parts) => world.insert_chunk_with_parts(pos, self.blocks, parts),
            None => world.insert_chunk(pos, self.blocks),
        };
        if let Some(fluids) = self.fluids {
            world.insert_fluid_layer(pos, fluids);
        }
    }
}

/// What an acquire task gives back.
pub(crate) enum Acquired {
    /// Fresh terrain, revision 0.
    Generated {
        chunk: ChunkCells,
        message: WorldToClient,
        /// The support checks it owes across its borders (ADR 0038).
        supports: SupportScan,
        /// The cells it owes a change back (ADR 0041, [`SavedBlocks::owed_reverts`]).
        reverts: Vec<LocalPos>,
        /// The cells that answer its coming (ADR 0058, [`SavedBlocks::answers`]).
        answers: Vec<LocalPos>,
        /// What it tells the sky (ADR 0042 step L5).
        sky: SkyFacts,
    },
    /// Read from the database: its `ChunkData` carries the saved revision.
    Loaded {
        chunk: ChunkCells,
        message: WorldToClient,
        /// The journal rows replayed after its checkpoint.
        journal_rows: usize,
        /// The support checks it owes: its interior cells already unsupported and its
        /// borders (ADR 0038).
        supports: SupportScan,
        /// The fluid cells it owes a turn (ADR 0047, [`SavedBlocks::owed_flow`]).
        flow: Vec<LocalPos>,
        /// The cells it owes a change back (ADR 0041, [`SavedBlocks::owed_reverts`]).
        reverts: Vec<LocalPos>,
        /// The cells that answer its coming (ADR 0058, [`SavedBlocks::answers`]).
        answers: Vec<LocalPos>,
        /// What it tells the sky (ADR 0042 step L5).
        sky: SkyFacts,
    },
    /// The generator panicked or the chunk could not be encoded (bugs): never loaded.
    Failed(GenerationError),
    /// Unreadable in the database: never loaded this run.
    Quarantined(UnreadableChunk),
    /// Not answered: tried again after `chunk_load_retry_ticks`.
    Retry(DbError),
}

/// An acquire's outcome and how long it took (logs and metrics only).
pub(crate) struct Acquire {
    pub outcome: Acquired,
    pub elapsed: Duration,
    /// From the task's start to the world database's answer (see
    /// `ChunkGeneration::lookup_waits`); `None` without a lookup (no database) or when it
    /// failed.
    pub lookup_wait: Option<Duration>,
}

/// The acquire task: load (if there is a database), then decode or generate.
pub(crate) async fn acquire(
    pos: ChunkPos,
    loads: Option<ChunkLoads>,
    generator: ChunkGenerator,
    saved: SavedBlocks,
) -> Acquire {
    let started = Instant::now();
    let lookup = match (&loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => Some(loads.load(key).await),
        // No database, or a chunk outside the world (never saved, never generated anyway).
        _ => None,
    };
    // Answered lookups only (found or not): a failure is counted as a failed load.
    let lookup_wait = matches!(lookup, Some(Ok(_))).then(|| started.elapsed());
    let sky = match (loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => Some(loads.load_sky(key).await),
        _ => None,
    };
    let outcome = finish(pos, decide(lookup), &generator, &saved, sky_rows(pos, sky));
    Acquire {
        outcome,
        elapsed: started.elapsed(),
        lookup_wait,
    }
}

/// The blocking acquire of the start-up spawn area (before the app runs).
pub(crate) fn acquire_blocking(
    pos: ChunkPos,
    loads: Option<&ChunkLoads>,
    generator: &ChunkGenerator,
    saved: &SavedBlocks,
) -> Acquired {
    let (lookup, sky) = match (loads, ChunkKey::of(pos)) {
        (Some(loads), Some(key)) => (
            Some(loads.load_blocking(key)),
            Some(loads.load_sky_blocking(key)),
        ),
        _ => (None, None),
    };
    finish(pos, decide(lookup), generator, saved, sky_rows(pos, sky))
}

/// Whether an unreadable sky row was logged at `warn` this run (later ones at `debug`: one
/// damaged row would otherwise warn at every acquire of its column).
static WARNED_SKY_ROWS: AtomicBool = AtomicBool::new(false);

/// The stored sky rows of `pos`'s column from a sky load's answer: none without a database;
/// an unreadable row is not worth a quarantine (it only darkens or lights the sky): the
/// column's rows are ignored, with one `warn` a run; any other error is transient (acquire
/// again).
fn sky_rows(pos: ChunkPos, answer: Option<SkyAnswer>) -> Result<Vec<(ChunkPos, SkyRow)>, DbError> {
    match answer {
        None => Ok(Vec::new()),
        Some(Ok(rows)) => Ok(rows
            .into_iter()
            .map(|(key, row)| (key.pos(), row))
            .collect()),
        Some(Err(error @ DbError::Corrupt { .. })) => {
            if WARNED_SKY_ROWS.swap(true, Ordering::Relaxed) {
                bevy::log::debug!(?pos, %error, "stored sky rows unreadable");
            } else {
                bevy::log::warn!(
                    ?pos,
                    %error,
                    "stored sky rows unreadable: the generator's sky is used for their columns \
                     (later ones logged at debug)"
                );
            }
            Ok(Vec::new())
        }
        Some(Err(error)) => Err(error),
    }
}

fn finish(
    pos: ChunkPos,
    next: Next,
    generator: &ChunkGenerator,
    saved: &SavedBlocks,
    sky: Result<Vec<(ChunkPos, SkyRow)>, DbError>,
) -> Acquired {
    let rows = match (&next, sky) {
        // A load that failed is retried (or quarantined) whatever the sky's answer.
        (Next::Quarantine(_) | Next::Retry(_), _) => Vec::new(),
        (_, Ok(rows)) => rows,
        (_, Err(error)) => return Acquired::Retry(error),
    };
    match next {
        Next::Generate => match generate(generator, pos) {
            Ok((chunk, message)) => {
                let supports = saved.scan(&chunk, true);
                let reverts = saved.owed_reverts(&chunk);
                let answers = saved.answers(&chunk);
                let sky = saved.sky(&chunk, pos, generator, rows);
                Acquired::Generated {
                    chunk,
                    message,
                    supports,
                    reverts,
                    answers,
                    sky,
                }
            }
            Err(error) => Acquired::Failed(error),
        },
        Next::Decode(stored) => {
            let journal_rows = stored.edits.len();
            match restore(pos, stored, saved) {
                Ok((chunk, message)) => {
                    let edited = matches!(
                        &message,
                        WorldToClient::ChunkData { revision, .. }
                            if *revision != ChunkRevision::default()
                    );
                    let supports = saved.owed_checks(&chunk, edited);
                    let flow = saved.owed_flow(pos, &chunk);
                    let reverts = saved.owed_reverts(&chunk);
                    let answers = saved.answers(&chunk);
                    let sky = saved.sky(&chunk, pos, generator, rows);
                    Acquired::Loaded {
                        chunk,
                        message,
                        journal_rows,
                        supports,
                        flow,
                        reverts,
                        answers,
                        sky,
                    }
                }
                Err(error) => Acquired::Quarantined(UnreadableChunk::Restore(error)),
            }
        }
        Next::Quarantine(error) => Acquired::Quarantined(UnreadableChunk::Row(error)),
        Next::Retry(error) => Acquired::Retry(error),
    }
}

/// The saved chunk: its checkpoint decoded (bounded, like a network chunk) with its second
/// layer (step M5) and its fluid layer (ADR 0047), its journal rows replayed in order (both parts
/// and the fluid of each), compacted (a layer of air only is no layer), and its `ChunkData` at the revision of the last row (or of
/// the checkpoint). Every block id must be one of the world's and every mixed cell one its
/// registry allows (`saved`; the file is untrusted): checked here, off the tick (a direct
/// chunk is 32,768 reads, and so is a second layer's cell check, only when it has one). A fluid
/// in a cell that no longer holds one (its block's type changed since: a pack's update) is
/// displaced, as a block placed there would; any other broken fluid rule is corruption.
pub(crate) fn restore(
    pos: ChunkPos,
    stored: StoredChunk,
    saved: &SavedBlocks,
) -> Result<(ChunkCells, WorldToClient), RestoreError> {
    let Replayed {
        mut cells,
        revision,
    } = replay(&stored)?;
    let layers = [cells.parts.as_ref(), cells.fluids.as_ref()];
    for storage in std::iter::once(&cells.blocks).chain(layers.into_iter().flatten()) {
        if let Some(block) = unknown_block(storage, saved) {
            return Err(RestoreError::UnknownBlock(block.0));
        }
    }
    if let Some(layer) = &cells.parts {
        let invalid = LocalPos::all().any(|local| {
            let second = layer.get(local);
            second != BlockId::AIR
                && !saved.is_cell(Cell {
                    first: cells.blocks.get(local),
                    second,
                })
        });
        if invalid {
            return Err(RestoreError::InvalidCell);
        }
    }
    if let SavedBlocks::Of { registry, .. } = saved {
        settle_fluids(&mut cells, registry)?;
    }
    let message = chunk_data_at(pos, &cells, revision).map_err(RestoreError::Encode)?;
    Ok((cells, message))
}

/// Checks the fluid rules on `cells` (`check_fluid_layers`), displacing each fluid whose cell
/// cannot hold it.
fn settle_fluids(cells: &mut ChunkCells, registry: &BlockRegistry) -> Result<(), RestoreError> {
    let checked = check_fluid_layers(
        registry,
        &cells.blocks,
        cells.parts.as_ref(),
        cells.fluids.as_ref(),
    );
    match (checked, &cells.fluids) {
        (Ok(()), _) => Ok(()),
        (Err(FluidLayerError::NotHeld), Some(fluids)) => {
            // The check stops at the first cell that breaks a rule: a later one may hold what is
            // no fluid at all.
            let fluid = |local| fluids.get(local) != BlockId::AIR;
            if let Some(bad) = LocalPos::all()
                .filter(|&l| fluid(l))
                .find(|&local| !registry.is(fluids.get(local), game_voxel::BlockFlags::LIQUID))
            {
                bevy::log::debug!(?bad, "a fluid layer holds a block that is no fluid");
                return Err(RestoreError::Fluids(FluidLayerError::NotAFluid));
            }
            let kept = ChunkStorage::from_fn(|local| {
                let cell = Cell {
                    first: cells.blocks.get(local),
                    second: cells
                        .parts
                        .as_ref()
                        .map_or(BlockId::AIR, |parts| parts.get(local)),
                };
                if registry.holds_fluid(cell) {
                    fluids.get(local)
                } else {
                    BlockId::AIR
                }
            });
            cells.fluids = Some(kept).filter(|kept| *kept != ChunkStorage::Uniform(BlockId::AIR));
            Ok(())
        }
        (Err(error), _) => Err(RestoreError::Fluids(error)),
    }
}

/// A saved chunk's layers once its journal is replayed, and the revision of its last row
/// (or of its checkpoint).
pub(crate) struct Replayed {
    pub cells: ChunkCells,
    pub revision: ChunkRevision,
}

/// The saved chunk's checkpoint decoded (bounded, like a network chunk) with its second and
/// fluid layers, its journal rows replayed in order (both parts and the fluid of each), compacted,
/// a layer of air only dropped. Nothing is checked against a registry: [`restore`] does that, and the content
/// removal (`missing_content.rs`) replays the cells it is about to fix.
pub(crate) fn replay(stored: &StoredChunk) -> Result<Replayed, RestoreError> {
    let mut chunk = stored.blob.decode().map_err(RestoreError::Undecodable)?;
    let decode = |layer: &Option<ChunkBlob>| {
        let layer = layer.as_ref().map(ChunkBlob::decode).transpose();
        layer.map_err(RestoreError::Undecodable)
    };
    let mut layers = [decode(&stored.parts)?, decode(&stored.fluids)?];
    let mut revision = stored.revision;
    for edit in &stored.edits {
        chunk.set(edit.local, edit.block);
        for (layer, value) in layers.iter_mut().zip([edit.second, edit.fluid]) {
            if value != BlockId::AIR || layer.is_some() {
                layer
                    .get_or_insert_with(ChunkStorage::default)
                    .set(edit.local, value);
            }
        }
        revision = edit.revision;
    }
    chunk.compact();
    let [parts, fluids] = layers.map(|layer| {
        let mut layer = layer?;
        layer.compact();
        (layer != ChunkStorage::Uniform(BlockId::AIR)).then_some(layer)
    });
    Ok(Replayed {
        cells: ChunkCells {
            blocks: chunk,
            parts,
            fluids,
        },
        revision,
    })
}

/// A block id of `storage` that `saved` does not know, read from its palette (or every cell
/// of a direct chunk).
fn unknown_block(storage: &ChunkStorage, saved: &SavedBlocks) -> Option<BlockId> {
    match storage.palette() {
        Some(palette) => palette.iter().copied().find(|&b| !saved.known(b)),
        None => LocalPos::all()
            .map(|l| storage.get(l))
            .find(|&b| !saved.known(b)),
    }
}

#[cfg(test)]
mod tests;
