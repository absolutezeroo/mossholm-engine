//! The world's clock in `world_meta` (ADR 0052): the game ticks the world has run for,
//! written with every tick committed, so that no time stored in the database is ever ahead of it,
//! and read when the world opens. Beside it, what a tick changes of what is counted from it
//! ([`TickBatch::meta`]).

use sqlx::{Sqlite, Transaction};

use crate::{DbError, MetaChange, MetaKey, TickBatch};

#[cfg(test)]
mod tests;

/// The latest time a world's clock may hold: what an SQLite integer holds, so a time read from the
/// clock can be stored anywhere. Thirty ticks a second take billions of years to get there.
pub const MAX_WORLD_CLOCK: u64 = i64::MAX.unsigned_abs();

/// The most bytes of what a tick keeps beside the clock, by key.
pub const MAX_TICK_META_BYTES: usize = 64 * 1024;

/// Whether the ticks write `key`: the others are written when the world opens, or have a write of
/// their own.
const fn of_the_ticks(key: MetaKey) -> bool {
    match key {
        MetaKey::DayAnchor | MetaKey::Weather | MetaKey::PlayersHarmPlayers | MetaKey::Danger => {
            true
        }
        MetaKey::ContentHash
        | MetaKey::CheatsUsed
        | MetaKey::ContentRemoval
        | MetaKey::RemovedBlocks
        | MetaKey::WorldClock
        | MetaKey::ChunkRepairs
        | MetaKey::CreationContentHash
        | MetaKey::FluidRestHash
        | MetaKey::LandVersion => false,
    }
}

/// Checked before anything is written, as the rest of the batch.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    for (index, MetaChange { key, value }) in batch.meta.iter().enumerate() {
        let name = key.as_str();
        let refused = if !of_the_ticks(*key) {
            "no tick writes it"
        } else if batch
            .meta
            .iter()
            .skip(index + 1)
            .any(|other| other.key == *key)
        {
            "written twice"
        } else if value
            .as_ref()
            .is_some_and(|text| text.len() > MAX_TICK_META_BYTES)
        {
            "too long"
        } else {
            continue;
        };
        return Err(DbError::InvalidBatch(format!("`{name}`: {refused}")));
    }
    match batch.clock {
        Some(clock) if clock > MAX_WORLD_CLOCK => Err(DbError::InvalidBatch(format!(
            "the world's clock at {clock}, past {MAX_WORLD_CLOCK}"
        ))),
        _ => Ok(()),
    }
}

/// Writes the clock at the end of the tick, when the batch has one. Never back: every time stored
/// so far would then be ahead of it ([`DbError::ClockBack`], which halts the journal). The same
/// time twice is no error: two batches may be sent between two ticks.
pub(super) async fn write(
    tx: &mut Transaction<'static, Sqlite>,
    clock: Option<u64>,
) -> Result<(), DbError> {
    let Some(clock) = clock else {
        return Ok(());
    };
    let written = sqlx::query(
        "INSERT INTO world_meta (key, value) VALUES (?1, ?2) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value \
         WHERE CAST(world_meta.value AS INTEGER) <= CAST(excluded.value AS INTEGER)",
    )
    .bind(MetaKey::WorldClock.as_str())
    .bind(clock.to_string())
    .execute(&mut **tx)
    .await?;
    if written.rows_affected() == 1 {
        Ok(())
    } else {
        Err(DbError::ClockBack { clock })
    }
}

/// Writes what the tick keeps beside the clock.
pub(super) async fn write_meta(
    tx: &mut Transaction<'static, Sqlite>,
    changes: &[MetaChange],
) -> Result<(), DbError> {
    for MetaChange { key, value } in changes {
        let query = match value {
            Some(value) => sqlx::query(
                "INSERT INTO world_meta (key, value) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            )
            .bind(key.as_str())
            .bind(value.as_str()),
            None => sqlx::query("DELETE FROM world_meta WHERE key = ?1").bind(key.as_str()),
        };
        query.execute(&mut **tx).await?;
    }
    Ok(())
}

/// The clock `stored` in `world_meta`: 0 for a world that has none yet. Anything but what
/// [`write()`] writes is [`DbError::Corrupt`], never taken for 0, which would put every stored
/// time in the future.
pub(crate) fn from_db(stored: Option<&str>) -> Result<u64, DbError> {
    let Some(text) = stored else {
        return Ok(0);
    };
    text.parse::<u64>()
        .ok()
        .filter(|clock| *clock <= MAX_WORLD_CLOCK && clock.to_string() == text)
        .ok_or_else(|| {
            DbError::corrupt(
                "world_meta",
                format!("{} is not a number of ticks", MetaKey::WorldClock.as_str()),
            )
        })
}
