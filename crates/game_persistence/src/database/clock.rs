//! The world's clock in `world_meta` (step K7, ADR 0052): the game ticks the world has run for,
//! written with every tick committed, so that no time stored in the database is ever ahead of it,
//! and read when the world opens.

use sqlx::{Sqlite, Transaction};

use crate::{DbError, MetaKey, TickBatch};

#[cfg(test)]
mod tests;

/// The latest time a world's clock may hold: what an SQLite integer holds, so a time read from the
/// clock can be stored anywhere. Thirty ticks a second take billions of years to get there.
pub const MAX_WORLD_CLOCK: u64 = i64::MAX.unsigned_abs();

/// Checked before anything is written, as the rest of the batch.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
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
