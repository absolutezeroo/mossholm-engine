//! Chunks in a tick's transaction: the batch's chunk rows checked before anything
//! is written, then its journal rows, its checkpoints, its sky columns, its surfaces and the records
//! of the cells time changes, written by the tick commit (`tick.rs`).

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{ChunkRevision, LocalPos};
use sqlx::{Sqlite, Transaction};

use crate::chunk::{
    CellWrite, Checkpoint, ChunkBlob, ChunkKey, FluidWrite, JournalEdit, MAX_CELL_DATA_LEN,
    MAX_FLUID_NAME_LEN, MAX_WORK_NAME_LEN, SkyWrite, SurfaceWrite, TimedRelease, TimedWrite,
    WorkWrite, check_entries, entries_to_db, mask_to_db, record_to_db, time_to_db, work_to_db,
};
use crate::{DbError, TickBatch};

#[cfg(test)]
mod tests;

/// What the server promises about a batch, checked before anything is written: a chunk has
/// at most one sky write, one release and one checkpoint, a chunk column at most one surface write
/// with valid entries, a cell at most one record, and a checkpoint of a chunk edited in this batch is at the revision
/// of its last edit (its bytes are the chunk at the end of the tick). Otherwise the checkpoint
/// would delete journal rows its bytes do not contain, or report a revision that is not the
/// one on disk.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    let mut last_edit = BTreeMap::<ChunkKey, ChunkRevision>::new();
    for edit in &batch.edits {
        last_edit.insert(edit.chunk, edit.revision);
    }
    let mut skies = BTreeSet::new();
    for write in &batch.sky {
        if !skies.insert(write.chunk) {
            return Err(DbError::InvalidBatch(format!(
                "two sky writes of chunk {:?} in one tick",
                write.chunk.pos()
            )));
        }
    }
    let mut surfaces = BTreeSet::new();
    for write in &batch.surface {
        let (x, z) = (write.column.x(), write.column.z());
        if !surfaces.insert(write.column) {
            return Err(DbError::InvalidBatch(format!(
                "two surface writes of chunk column ({x}, {z}) in one tick"
            )));
        }
        check_entries(&write.entries).map_err(|detail| {
            DbError::InvalidBatch(format!("surface of chunk column ({x}, {z}): {detail}"))
        })?;
    }
    let mut cells = BTreeSet::new();
    for write in &batch.timed {
        if !cells.insert((write.chunk, write.local)) {
            return Err(DbError::InvalidBatch(format!(
                "two records of cell {:?} of chunk {:?} in one tick",
                write.local,
                write.chunk.pos()
            )));
        }
    }
    let mut written = BTreeSet::new();
    for write in &batch.data {
        let too_large = (write.data.as_ref())
            .is_some_and(|data| data.is_empty() || data.len() > MAX_CELL_DATA_LEN);
        if too_large || !written.insert((write.chunk, write.local)) {
            return Err(DbError::InvalidBatch(format!(
                "data of cell {:?} of chunk {:?}: twice in one tick, empty or too large",
                write.local,
                write.chunk.pos()
            )));
        }
    }
    let mut worked = BTreeSet::new();
    for write in &batch.work {
        let too_long =
            (write.work.as_ref()).is_some_and(|work| work.recipe.len() > MAX_WORK_NAME_LEN);
        if too_long || !worked.insert((write.chunk, write.local)) {
            return Err(DbError::InvalidBatch(format!(
                "work of cell {:?} of chunk {:?}: twice in one tick, or a name too long",
                write.local,
                write.chunk.pos()
            )));
        }
    }
    let mut filled = BTreeSet::new();
    for write in &batch.fluids {
        let named = 1..=MAX_FLUID_NAME_LEN;
        let misnamed = (write.held.as_ref()).is_some_and(|held| !named.contains(&held.fluid.len()));
        if misnamed || !filled.insert((write.chunk, write.local)) {
            return Err(DbError::InvalidBatch(format!(
                "fluid of cell {:?} of chunk {:?}: twice in one tick, or a name empty or too long",
                write.local,
                write.chunk.pos()
            )));
        }
    }
    let mut releases = BTreeSet::new();
    for release in &batch.released {
        if !releases.insert(release.chunk) {
            return Err(DbError::InvalidBatch(format!(
                "two releases of chunk {:?} in one tick",
                release.chunk.pos()
            )));
        }
    }
    let mut checkpointed = BTreeSet::new();
    for checkpoint in &batch.checkpoints {
        if !checkpointed.insert(checkpoint.chunk) {
            return Err(DbError::InvalidBatch(format!(
                "two checkpoints of chunk {:?} in one tick",
                checkpoint.chunk.pos()
            )));
        }
        if let Some(&revision) = last_edit.get(&checkpoint.chunk)
            && revision != checkpoint.revision
        {
            return Err(DbError::InvalidBatch(format!(
                "checkpoint of chunk {:?} at revision {} while the tick's last edit made {}",
                checkpoint.chunk.pos(),
                checkpoint.revision.0,
                revision.0
            )));
        }
    }
    Ok(())
}

/// One journal row, after the last of its chunk: a load replays a chunk's rows in `seq` order,
/// and the order between chunks means nothing. The last one is found by the key, where the row
/// goes anyway: nothing to keep between two ticks, nor to read back when the world opens.
const INSERT_EDIT: &str = "INSERT INTO chunk_edits \
     (chunk, seq, revision, local, block, second, fluid) \
     VALUES (?1, (SELECT COALESCE(MAX(seq), 0) + 1 FROM chunk_edits WHERE chunk = ?1), \
     ?2, ?3, ?4, ?5, ?6)";

/// The tick's journal rows, in the order the server applied them.
pub(super) async fn write_edits(
    tx: &mut Transaction<'static, Sqlite>,
    edits: &[JournalEdit],
) -> Result<(), DbError> {
    for edit in edits {
        sqlx::query(INSERT_EDIT)
            .bind(edit.chunk.get())
            .bind(i64::from(edit.revision.0))
            .bind(local_index(edit.local))
            .bind(i64::from(edit.block.0))
            .bind(i64::from(edit.second.0))
            .bind(i64::from(edit.fluid.0))
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// `chunk_edits.local` and `timed_cell.local`: the cell's index, below 32³. An index past `i64`
/// cannot exist; the column's `CHECK` would refuse the `i64::MAX` it would be written as.
fn local_index(local: LocalPos) -> i64 {
    i64::try_from(local.index()).unwrap_or(i64::MAX)
}

/// The tick's checkpoints: each replaces its chunk's row and deletes all of the chunk's
/// journal rows, which its bytes contain.
pub(super) async fn write_checkpoints(
    tx: &mut Transaction<'static, Sqlite>,
    checkpoints: &[Checkpoint],
) -> Result<(), DbError> {
    for checkpoint in checkpoints {
        let parts = checkpoint.parts.as_ref();
        let fluids = checkpoint.fluids.as_ref();
        sqlx::query(
            "INSERT INTO chunk (key, format, codec, dict_id, revision, data, parts_codec, parts, \
             fluids_codec, fluids) \
             VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT (key) DO UPDATE SET format = excluded.format, \
             codec = excluded.codec, dict_id = excluded.dict_id, \
             revision = excluded.revision, data = excluded.data, \
             parts_codec = excluded.parts_codec, parts = excluded.parts, \
             fluids_codec = excluded.fluids_codec, fluids = excluded.fluids",
        )
        .bind(checkpoint.chunk.get())
        .bind(i64::from(checkpoint.blob.format()))
        .bind(checkpoint.blob.codec().to_db())
        .bind(i64::from(checkpoint.revision.0))
        .bind(checkpoint.blob.bytes())
        .bind(parts.map(|blob| blob.codec().to_db()))
        .bind(parts.map(ChunkBlob::bytes))
        .bind(fluids.map(|blob| blob.codec().to_db()))
        .bind(fluids.map(ChunkBlob::bytes))
        .execute(&mut **tx)
        .await?;
        // The checkpoint's bytes contain every edit of the chunk so far (checked by
        // `check` for the edits of this batch).
        sqlx::query("DELETE FROM chunk_edits WHERE chunk = ?1")
            .bind(checkpoint.chunk.get())
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// The tick's sky writes (ADR 0042): each chunk's row set (upsert) or deleted.
pub(super) async fn write_sky(
    tx: &mut Transaction<'static, Sqlite>,
    writes: &[SkyWrite],
) -> Result<(), DbError> {
    for write in writes {
        match write.row {
            Some(row) => {
                sqlx::query(
                    "INSERT INTO chunk_sky (key, columns, generated) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (key) DO UPDATE SET columns = excluded.columns, \
                     generated = excluded.generated",
                )
                .bind(write.chunk.get())
                .bind(mask_to_db(row.columns))
                .bind(mask_to_db(row.generated))
                .execute(&mut **tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM chunk_sky WHERE key = ?1")
                    .bind(write.chunk.get())
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    Ok(())
}

/// The tick's surface writes (ADR 0046): each chunk column's row set (upsert) or, with
/// no entries, deleted (its surface is the generator's again). Checked by [`check`].
pub(super) async fn write_surface(
    tx: &mut Transaction<'static, Sqlite>,
    writes: &[SurfaceWrite],
) -> Result<(), DbError> {
    for write in writes {
        if write.entries.is_empty() {
            sqlx::query("DELETE FROM column_surface WHERE key = ?1")
                .bind(write.column.get())
                .execute(&mut **tx)
                .await?;
        } else {
            sqlx::query(
                "INSERT INTO column_surface (key, surface) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET surface = excluded.surface",
            )
            .bind(write.column.get())
            .bind(entries_to_db(&write.entries))
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// The tick's records of the cells time changes (ADR 0053): each cell's row set (upsert) or deleted.
pub(super) async fn write_timed(
    tx: &mut Transaction<'static, Sqlite>,
    writes: &[TimedWrite],
) -> Result<(), DbError> {
    for write in writes {
        let local = local_index(write.local);
        match write.record {
            Some(record) => {
                let (anchor, progress, speed, seed) = record_to_db(record);
                sqlx::query(
                    "INSERT INTO timed_cell (chunk, local, anchor, progress, speed, seed) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                     ON CONFLICT (chunk, local) DO UPDATE SET anchor = excluded.anchor, \
                     progress = excluded.progress, speed = excluded.speed, seed = excluded.seed",
                )
                .bind(write.chunk.get())
                .bind(local)
                .bind(anchor)
                .bind(progress)
                .bind(speed)
                .bind(seed)
                .execute(&mut **tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM timed_cell WHERE chunk = ?1 AND local = ?2")
                    .bind(write.chunk.get())
                    .bind(local)
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    Ok(())
}

/// What mods keep on blocks: each cell's row set, or deleted.
pub(super) async fn write_data(
    tx: &mut Transaction<'static, Sqlite>,
    writes: &[CellWrite],
) -> Result<(), DbError> {
    for write in writes {
        let local = local_index(write.local);
        match &write.data {
            Some(data) => {
                sqlx::query(
                    "INSERT INTO cell_data (chunk, local, data) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (chunk, local) DO UPDATE SET data = excluded.data",
                )
                .bind(write.chunk.get())
                .bind(local)
                .bind(data.as_slice())
                .execute(&mut **tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM cell_data WHERE chunk = ?1 AND local = ?2")
                    .bind(write.chunk.get())
                    .bind(local)
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    Ok(())
}

/// What the blocks that work alone are at: each cell's row set, or deleted.
pub(super) async fn write_work(
    tx: &mut Transaction<'static, Sqlite>,
    writes: &[WorkWrite],
) -> Result<(), DbError> {
    for write in writes {
        let local = local_index(write.local);
        match &write.work {
            Some(work) => {
                let (done, burning, burns, at) = work_to_db(work);
                sqlx::query(
                    "INSERT INTO block_work (chunk, local, recipe, done, burning, burns, at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                     ON CONFLICT (chunk, local) DO UPDATE SET recipe = excluded.recipe, \
                     done = excluded.done, burning = excluded.burning, burns = excluded.burns, \
                     at = excluded.at",
                )
                .bind(write.chunk.get())
                .bind(local)
                .bind(work.recipe.as_str())
                .bind(done)
                .bind(burning)
                .bind(burns)
                .bind(at)
                .execute(&mut **tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM block_work WHERE chunk = ?1 AND local = ?2")
                    .bind(write.chunk.get())
                    .bind(local)
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    Ok(())
}

/// The fluids blocks hold: each cell's row set, or deleted.
pub(super) async fn write_fluids(
    tx: &mut Transaction<'static, Sqlite>,
    writes: &[FluidWrite],
) -> Result<(), DbError> {
    for write in writes {
        let local = local_index(write.local);
        match &write.held {
            Some(held) => {
                sqlx::query(
                    "INSERT INTO block_fluid (chunk, local, fluid, amount) VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT (chunk, local) DO UPDATE SET fluid = excluded.fluid, \
                     amount = excluded.amount",
                )
                .bind(write.chunk.get())
                .bind(local)
                .bind(held.fluid.as_str())
                .bind(i64::from(held.amount.get()))
                .execute(&mut **tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM block_fluid WHERE chunk = ?1 AND local = ?2")
                    .bind(write.chunk.get())
                    .bind(local)
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    Ok(())
}

/// The tick's releases: since when each chunk has been out of the loaded world, or nothing once it
/// is back.
pub(super) async fn write_released(
    tx: &mut Transaction<'static, Sqlite>,
    releases: &[TimedRelease],
) -> Result<(), DbError> {
    for release in releases {
        match release.at {
            Some(at) => {
                sqlx::query(
                    "INSERT INTO timed_chunk (chunk, released) VALUES (?1, ?2) \
                     ON CONFLICT (chunk) DO UPDATE SET released = excluded.released",
                )
                .bind(release.chunk.get())
                .bind(time_to_db(at))
                .execute(&mut **tx)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM timed_chunk WHERE chunk = ?1")
                    .bind(release.chunk.get())
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    Ok(())
}
