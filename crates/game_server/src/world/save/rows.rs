//! What a tick changed and has not handed to the writer yet, but for the players' rows
//! (`players.rs`) and the clock (`clock.rs`).
//!
//! Every list here takes [`TickRows`] apart without `..`: a kind of row more does not compile
//! until each of them says what becomes of it.

use std::collections::{BTreeMap, BTreeSet};

use game_persistence::{
    CellWrite, ChunkKey, ColumnKey, CreatureKey, CreatureWrite, FluidRecord, FluidWrite,
    JournalEdit, LandGiven, LandLack, LyingPlace, LyingWrite, MetaChange, ModSpace, ModWrite,
    OwedChunk, OwedGive, SkyRow, SkyWrite, SurfaceWrite, TickBatch, TimedRelease, TimedWrite,
    WorkRecord, WorkWrite,
};
use game_protocol::ItemId;
use game_voxel::{ChunkPos, LocalPos};

use super::record::creature_chunks;
use crate::mechanisms::TimedRows;

#[derive(Debug, Default)]
pub(super) struct TickRows {
    /// The tick's journal rows, in the order the edits were applied.
    pub(super) edits: Vec<JournalEdit>,
    /// The tick's stored sky rows (ADR 0042): each chunk's latest, `None` to delete.
    /// Each comes from an edit of its chunk in the same tick, so it is confirmed with it.
    pub(super) sky: BTreeMap<ChunkPos, Option<SkyRow>>,
    /// The tick's stored surface rows (ADR 0046): each chunk column's latest. Derived
    /// data like the sky rows: a lost row only makes the far view show the generated land
    /// there, so it keeps no chunk unconfirmed.
    pub(super) surface: BTreeMap<ColumnKey, SurfaceWrite>,
    /// The tick's rows of cells that change with time (ADR 0053): each cell's latest,
    /// `None` to delete.
    pub(super) timed: TimedRows,
    /// When chunks with such cells left the loaded world, `None` for one that is back: each one's
    /// latest.
    pub(super) released: BTreeMap<ChunkPos, Option<u64>>,
    /// Where the stacks that lie in the world came to be (ADR 0091): each one's chunk and latest place.
    pub(super) lying: BTreeMap<ItemId, (ChunkPos, LyingPlace)>,
    /// What the blocks gone from a chunk are to leave still (ADR 0092): each chunk's latest list. It is read at
    /// start-up alone, never with its chunk, so it keeps none unconfirmed.
    pub(super) owed: BTreeMap<ChunkPos, Vec<OwedGive>>,
    /// The creatures that came, moved or are no more (ADR 0096): each one's latest.
    pub(super) creatures: BTreeMap<CreatureKey, CreatureWrite>,
    /// The land that was given its creatures.
    pub(super) land_given: Vec<LandGiven>,
    /// What is missing in the regions of land (ADR 0105), by the file that brings them: each one's latest.
    pub(super) land_lacks: BTreeMap<(String, ColumnKey), LandLack>,
    /// What mods keep on blocks, set or gone: each cell's latest.
    pub(super) data: BTreeMap<(ChunkPos, LocalPos), Option<Vec<u8>>>,
    /// What the blocks that work alone are at (ADR 0092), set or gone: each cell's latest.
    pub(super) work: BTreeMap<(ChunkPos, LocalPos), Option<WorkRecord>>,
    /// The fluids blocks hold (ADR 0098), set or gone: each cell's latest.
    pub(super) fluids: BTreeMap<(ChunkPos, LocalPos), Option<FluidRecord>>,
    /// What the world keeps beside its clock, changed and not sent yet: each key's latest.
    pub(super) meta: Vec<MetaChange>,
    /// What mods changed of what they keep (ADR 0050), not sent yet: each key's latest.
    pub(super) mod_data: BTreeMap<(String, ModSpace, String), Option<Vec<u8>>>,
}

impl TickRows {
    pub(super) fn is_empty(&self) -> bool {
        let Self {
            edits,
            sky,
            surface,
            timed,
            released,
            lying,
            owed,
            creatures,
            land_given,
            land_lacks,
            data,
            work,
            fluids,
            meta,
            mod_data,
        } = self;
        edits.is_empty()
            && sky.is_empty()
            && surface.is_empty()
            && timed.is_empty()
            && released.is_empty()
            && lying.is_empty()
            && owed.is_empty()
            && creatures.is_empty()
            && land_given.is_empty()
            && land_lacks.is_empty()
            && data.is_empty()
            && work.is_empty()
            && fluids.is_empty()
            && meta.is_empty()
            && mod_data.is_empty()
    }

    /// The chunks with rows recorded while a batch was carried, which that batch does not confirm.
    pub(super) fn chunks_behind(&self) -> BTreeSet<ChunkPos> {
        let Self {
            // Refused while a batch is carried, and the sky with the edit that changes it.
            edits: _,
            sky: _,
            // Confirmed by column.
            surface: _,
            timed,
            released,
            lying,
            // Read at start-up alone.
            owed: _,
            creatures,
            // Of no chunk.
            land_given: _,
            land_lacks: _,
            data,
            work,
            fluids,
            meta: _,
            mod_data: _,
        } = self;
        (timed.keys().map(|&(pos, _)| pos))
            .chain(released.keys().copied())
            .chain(lying.values().map(|&(pos, _)| pos))
            .chain(creatures.values().flat_map(creature_chunks))
            .chain(data.keys().map(|&(pos, _)| pos))
            .chain(work.keys().map(|&(pos, _)| pos))
            .chain(fluids.keys().map(|&(pos, _)| pos))
            .collect()
    }

    /// The batch of these rows. A row outside the saved world is left out: each comes from an edit in it
    /// (`check_and_apply`).
    pub(super) fn into_batch(self) -> TickBatch {
        let Self {
            edits,
            sky,
            surface,
            timed,
            released,
            lying,
            owed,
            creatures,
            land_given,
            land_lacks,
            data,
            work,
            fluids,
            meta,
            mod_data,
        } = self;
        TickBatch {
            edits,
            sky: (sky.into_iter())
                .filter_map(|(pos, row)| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(SkyWrite { chunk, row })
                })
                .collect(),
            surface: surface.into_values().collect(),
            timed: (timed.into_iter())
                .filter_map(|((pos, local), record)| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(TimedWrite {
                        chunk,
                        local,
                        record,
                    })
                })
                .collect(),
            released: (released.into_iter())
                .filter_map(|(pos, at)| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(TimedRelease { chunk, at })
                })
                .collect(),
            data: (data.into_iter())
                .filter_map(|((pos, local), data)| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(CellWrite { chunk, local, data })
                })
                .collect(),
            work: (work.into_iter())
                .filter_map(|((pos, local), work)| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(WorkWrite { chunk, local, work })
                })
                .collect(),
            fluids: (fluids.into_iter())
                .filter_map(|((pos, local), held)| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(FluidWrite { chunk, local, held })
                })
                .collect(),
            lying: (lying.into_iter())
                .filter_map(|(item, (pos, place))| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(LyingWrite { chunk, item, place })
                })
                .collect(),
            owed: (owed.into_iter())
                .filter_map(|(pos, list)| {
                    let chunk = ChunkKey::main(pos)?;
                    Some(OwedChunk { chunk, list })
                })
                .collect(),
            creatures: creatures.into_values().collect(),
            land_given,
            land_lacks: land_lacks.into_values().collect(),
            meta,
            mod_data: (mod_data.into_iter())
                .map(|((pack, space, key), value)| ModWrite {
                    pack,
                    space,
                    key,
                    value,
                })
                .collect(),
            // The players' rows, the checkpoints and the clock are put in beside.
            ..TickBatch::default()
        }
    }
}
