//! The realms beside the main one (ADR 0109): each has one row, made the first time it is opened and found by its file's name
//! and its key ever after, and the land it was made from, which those made from the same one share.

use std::sync::atomic::Ordering;

use sqlx::{Sqlite, Transaction};

use super::{Database, rollback};
use crate::chunk::time_to_db;
use crate::realm::MAX_STORED_LAND_BYTES;
use crate::{DbError, NewRealm, RealmId, StoredLand, StoredRealm};

#[cfg(test)]
mod tests;

/// A row of `realm` and its land's: number, seed, generator, when it was made; format, hash, data, `None` past
/// what a land may be.
type RealmRow = (i64, i64, i64, i64, i64, Vec<u8>, Option<Vec<u8>>);

impl Database {
    /// The living realm of `asked`'s name and key, else one made from it; and whether it was made. Found or made in one
    /// `BEGIN IMMEDIATE` transaction: two who ask at once are given the same. Refused while the journal is halted: nothing
    /// done in it would be kept.
    pub(super) async fn open_realm(&self, asked: NewRealm) -> Result<(StoredRealm, bool), DbError> {
        if self.journal_halted.load(Ordering::Relaxed) {
            return Err(DbError::JournalHalted);
        }
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        match find_or_make(&mut tx, asked).await {
            Ok(opened) => {
                tx.commit().await?;
                Ok(opened)
            }
            Err(e) => {
                rollback(tx).await;
                Err(e)
            }
        }
    }
}

async fn find_or_make(
    tx: &mut Transaction<'static, Sqlite>,
    asked: NewRealm,
) -> Result<(StoredRealm, bool), DbError> {
    let found: Option<RealmRow> = sqlx::query_as(
        "SELECT realm.id, seed, generator, made, format, hash, \
         CASE WHEN length(data) <= ?3 THEN data END \
         FROM realm JOIN realm_land ON realm_land.id = realm.land \
         WHERE name = ?1 AND key = ?2 AND state = 0",
    )
    .bind(&asked.name)
    .bind(&asked.key)
    .bind(i64::try_from(MAX_STORED_LAND_BYTES).unwrap_or(i64::MAX))
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(row) = found {
        return Ok((stored(asked.name, asked.key, row)?, false));
    }
    let land = keep_land(tx, &asked.land).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO realm (name, key, seed, land, generator, state, made) \
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6) RETURNING id",
    )
    .bind(&asked.name)
    .bind(&asked.key)
    .bind(asked.seed.cast_signed())
    .bind(land)
    .bind(i64::from(asked.generator))
    .bind(time_to_db(asked.made))
    .fetch_one(&mut **tx)
    .await?;
    let NewRealm {
        name,
        key,
        seed,
        land,
        generator,
        made,
    } = asked;
    let realm = StoredRealm {
        id: realm_from_db(id)?,
        name,
        key,
        seed,
        land,
        generator,
        made,
    };
    Ok((realm, true))
}

/// The row of `land`: the one there is of the same bytes in the same format, else a new one.
async fn keep_land(
    tx: &mut Transaction<'static, Sqlite>,
    land: &StoredLand,
) -> Result<i64, DbError> {
    let hash = blake3::hash(&land.data);
    let there: Option<i64> =
        sqlx::query_scalar("SELECT id FROM realm_land WHERE hash = ?1 AND format = ?2")
            .bind(hash.as_bytes().as_slice())
            .bind(i64::from(land.format))
            .fetch_optional(&mut **tx)
            .await?;
    if let Some(id) = there {
        return Ok(id);
    }
    let id = sqlx::query_scalar(
        "INSERT INTO realm_land (hash, format, data) VALUES (?1, ?2, ?3) RETURNING id",
    )
    .bind(hash.as_bytes().as_slice())
    .bind(i64::from(land.format))
    .bind(&*land.data)
    .fetch_one(&mut **tx)
    .await?;
    Ok(id)
}

/// The realm of a row. A land that is not the one it was made from would put other ground around what was built:
/// [`DbError::Corrupt`], never a guess.
fn stored(name: String, key: String, row: RealmRow) -> Result<StoredRealm, DbError> {
    let (id, seed, generator, made, format, hash, data) = row;
    let id = realm_from_db(id)?;
    let wrong = |what: &str| DbError::corrupt("realm", format!("realm {}: {what}", id.get()));
    let data = data.ok_or_else(|| wrong("its land is too large"))?;
    if blake3::hash(&data).as_bytes().as_slice() != hash {
        return Err(wrong("its land is not the one it was made from"));
    }
    Ok(StoredRealm {
        id,
        name,
        key,
        seed: seed.cast_unsigned(),
        land: StoredLand {
            format: u8::try_from(format).map_err(|_| wrong("a land in no format"))?,
            data: data.into(),
        },
        generator: u32::try_from(generator).map_err(|_| wrong("made by no generator"))?,
        made: u64::try_from(made).map_err(|_| wrong("made before the world"))?,
    })
}

/// The number of a realm that is not the main one, which has no row.
fn realm_from_db(raw: i64) -> Result<RealmId, DbError> {
    (u32::try_from(raw).ok())
        .and_then(RealmId::new)
        .filter(|realm| !realm.is_main())
        .ok_or_else(|| DbError::corrupt("realm", format!("{raw} is the number of no realm")))
}
