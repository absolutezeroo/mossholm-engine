//! What mods keep in a tick's transaction (ADR 0050), and read whole at start-up.

use std::collections::BTreeSet;

use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::mod_data::{
    MAX_MOD_KEY_LEN, MAX_MOD_PACK_LEN, MAX_MOD_VALUE_LEN, ModEntry, ModSpace, fault,
};
use crate::{DbError, RealmId, TickBatch};

#[cfg(test)]
mod tests;

/// Every write of the batch is one a server could mean, each key once.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    let mut seen = BTreeSet::new();
    for write in &batch.mod_data {
        let refused = fault(&write.pack, &write.key, write.value.as_deref()).or_else(|| {
            let twice = !seen.insert((write.pack.as_str(), write.space, write.key.as_str()));
            twice.then_some("a key written twice")
        });
        if let Some(refused) = refused {
            return Err(DbError::InvalidBatch(format!("mod data: {refused}")));
        }
    }
    Ok(())
}

/// What the tick's scripts changed. A key set and forgotten within one tick has no row to
/// delete: no count of rows is expected.
pub(super) async fn write(
    tx: &mut Transaction<'static, Sqlite>,
    batch: &TickBatch,
) -> Result<(), DbError> {
    for write in &batch.mod_data {
        let query = match &write.value {
            Some(value) => sqlx::query(
                "INSERT INTO mod_data (pack, space, key, value) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (pack, space, key) DO UPDATE SET value = excluded.value",
            )
            .bind(write.pack.as_str())
            .bind(write.space.number())
            .bind(write.key.as_str())
            .bind(value.as_slice()),
            None => sqlx::query("DELETE FROM mod_data WHERE pack = ?1 AND space = ?2 AND key = ?3")
                .bind(write.pack.as_str())
                .bind(write.space.number())
                .bind(write.key.as_str()),
        };
        query.execute(&mut **tx).await?;
    }
    Ok(())
}

/// The areas of `realm` are of no land any more. What is read of an area here is how it says its realm alone
/// ([`ModSpace::Areas`]).
pub(super) async fn forget_areas(
    tx: &mut Transaction<'static, Sqlite>,
    realm: RealmId,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM mod_data WHERE space = ?1 \
         AND substr(value, 1, 1) = ?2 AND substr(value, 3, 4) = ?3",
    )
    .bind(ModSpace::Areas.number())
    .bind([ModSpace::AREA_IN_REALM].as_slice())
    .bind(realm.get().to_le_bytes().to_vec())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// All that is kept, by pack, kind and key.
pub(super) async fn load(writer: &SqlitePool) -> Result<Vec<ModEntry>, DbError> {
    // Bounded before anything is fetched: a row past a bound comes back empty and is refused.
    let rows = sqlx::query_as::<_, (Option<String>, i64, Option<String>, Option<Vec<u8>>)>(
        "SELECT CASE WHEN length(CAST(pack AS BLOB)) <= ?1 THEN pack END, \
                space, \
                CASE WHEN length(CAST(key AS BLOB)) <= ?2 THEN key END, \
                CASE WHEN length(value) <= ?3 THEN value END \
         FROM mod_data ORDER BY pack, space, key",
    )
    .bind(bound(MAX_MOD_PACK_LEN))
    .bind(bound(MAX_MOD_KEY_LEN))
    .bind(bound(MAX_MOD_VALUE_LEN))
    .fetch_all(writer)
    .await?;
    rows.into_iter()
        .map(|row| {
            let (Some(pack), space, Some(key), Some(value)) = row else {
                return Err(DbError::corrupt(
                    "mod_data",
                    "a row past its bounds".to_owned(),
                ));
            };
            let Some(space) = ModSpace::of(space) else {
                return Err(DbError::corrupt("mod_data", "no such kind".to_owned()));
            };
            match fault(&pack, &key, Some(&value)) {
                Some(refused) => Err(DbError::corrupt("mod_data", refused.to_owned())),
                None => Ok(ModEntry {
                    pack,
                    space,
                    key,
                    value,
                }),
            }
        })
        .collect()
}

fn bound(length: usize) -> i64 {
    i64::try_from(length).unwrap_or(i64::MAX)
}
