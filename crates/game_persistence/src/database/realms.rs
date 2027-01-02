//! The realms beside the main one (ADR 0109): each has one row, made the first time it is opened and found by its file's name
//! and its key ever after, and the land it was made from, which those made from the same one share.

use std::sync::atomic::Ordering;

use game_protocol::PlayerId;
use sqlx::{Sqlite, Transaction};

use super::{Database, rollback};
use crate::chunk::time_to_db;
use crate::realm::{MAX_REALM_MEMBERS, MAX_STORED_LAND_BYTES};
use crate::{Brought, DbError, NewRealm, RealmEnds, RealmId, StoredLand, StoredRealm};

#[cfg(test)]
mod tests;

/// A row of `realm` and its land's: number, seed, generator, when it was made, how it ends ([`RealmEnds`]); format, hash, data,
/// `None` past what a land may be.
type RealmRow = (
    i64,
    i64,
    i64,
    i64,
    Option<i64>,
    i64,
    i64,
    i64,
    Vec<u8>,
    Option<Vec<u8>>,
);

impl Database {
    /// The living realm of `asked`'s name and key, which has no end while it is open, else one made from it; and whether it was made. Found or made in one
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

impl Database {
    /// Who may enter `realm` from now on: `players`, or anyone.
    pub(super) async fn let_in(&self, realm: RealmId, players: &[PlayerId]) -> Result<(), DbError> {
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        match let_in(&mut tx, i64::from(realm.get()), Some(players)).await {
            Ok(_) => Ok(tx.commit().await?),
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
        "SELECT realm.id, seed, generator, made, lasts, brought, held_for, format, hash, \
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
        let id = row.0;
        sqlx::query("UPDATE realm SET ends_at = NULL WHERE id = ?1 AND ends_at IS NOT NULL")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        let members = let_in(tx, id, asked.members.as_deref()).await?;
        return Ok((stored(asked.name, asked.key, row, members)?, false));
    }
    if !asked.may_make {
        return Err(DbError::NoRealm);
    }
    let land = keep_land(tx, &asked.land).await?;
    let (brought, held_for) = (asked.ends).map_or((0, 0), |ends| ends.brought.columns());
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO realm \
         (name, key, seed, land, generator, state, made, lasts, brought, held_for) \
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9) RETURNING id",
    )
    .bind(&asked.name)
    .bind(&asked.key)
    .bind(asked.seed.cast_signed())
    .bind(land)
    .bind(i64::from(asked.generator))
    .bind(time_to_db(asked.made))
    .bind(asked.ends.map(|ends| time_to_db(ends.lasts)))
    .bind(brought)
    .bind(time_to_db(held_for))
    .fetch_one(&mut **tx)
    .await?;
    let owner = asked.belongs_to.as_ref().map(std::slice::from_ref);
    let members = let_in(tx, id, asked.members.as_deref().or(owner)).await?;
    let NewRealm {
        name,
        key,
        seed,
        land,
        generator,
        made,
        ends,
        members: _,
        belongs_to: _,
        may_make: _,
    } = asked;
    let realm = StoredRealm {
        id: realm_from_db(id)?,
        name,
        key,
        seed,
        land,
        generator,
        made,
        ends,
        members,
    };
    Ok((realm, true))
}

/// Who may enter the realm `id`, by number: `asked` from now on, or as it was.
async fn let_in(
    tx: &mut Transaction<'static, Sqlite>,
    id: i64,
    asked: Option<&[PlayerId]>,
) -> Result<Vec<PlayerId>, DbError> {
    if let Some(asked) = asked {
        if asked.len() > MAX_REALM_MEMBERS {
            return Err(DbError::InvalidBatch(format!(
                "a realm for {} players: {MAX_REALM_MEMBERS} at most",
                asked.len()
            )));
        }
        sqlx::query("DELETE FROM realm_member WHERE realm = ?1")
            .bind(id)
            .execute(&mut **tx)
            .await?;
        for player in asked {
            // Nobody is made by this: one that the world does not know is no member.
            sqlx::query(
                "INSERT INTO realm_member (realm, player) SELECT ?1, id FROM player WHERE id = ?2 \
                 ON CONFLICT (realm, player) DO NOTHING",
            )
            .bind(id)
            .bind(i64::from(player.get()))
            .execute(&mut **tx)
            .await?;
        }
    }
    let members: Vec<i64> =
        sqlx::query_scalar("SELECT player FROM realm_member WHERE realm = ?1 ORDER BY player")
            .bind(id)
            .fetch_all(&mut **tx)
            .await?;
    // A realm without a list is anybody's.
    if members.is_empty() && asked.is_some_and(|asked| !asked.is_empty()) {
        let message = "a realm for players that the world does not know";
        return Err(DbError::InvalidBatch(message.to_owned()));
    }
    (members.into_iter())
        .map(|player| {
            let known = u32::try_from(player).ok().and_then(PlayerId::new);
            known.ok_or_else(|| {
                DbError::corrupt(
                    "realm_member",
                    format!("{player} is the number of no player"),
                )
            })
        })
        .collect()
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
fn stored(
    name: String,
    key: String,
    row: RealmRow,
    members: Vec<PlayerId>,
) -> Result<StoredRealm, DbError> {
    let (id, seed, generator, made, lasts, brought, held_for, format, hash, data) = row;
    let id = realm_from_db(id)?;
    let wrong = |what: &str| DbError::corrupt("realm", format!("realm {}: {what}", id.get()));
    let data = data.ok_or_else(|| wrong("its land is too large"))?;
    if blake3::hash(&data).as_bytes().as_slice() != hash {
        return Err(wrong("its land is not the one it was made from"));
    }
    let ends = lasts.map(|lasts| {
        let lasts = u64::try_from(lasts).ok();
        let held_for = u64::try_from(held_for).ok();
        let brought = held_for.and_then(|ticks| Brought::from_columns((brought, ticks)));
        (lasts.zip(brought))
            .map(|(lasts, brought)| RealmEnds { lasts, brought })
            .ok_or_else(|| wrong("how it ends is unknown"))
    });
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
        ends: ends.transpose()?,
        members,
    })
}

/// The number of a realm that is not the main one, which has no row.
fn realm_from_db(raw: i64) -> Result<RealmId, DbError> {
    (u32::try_from(raw).ok())
        .and_then(RealmId::new)
        .filter(|realm| !realm.is_main())
        .ok_or_else(|| DbError::corrupt("realm", format!("{raw} is the number of no realm")))
}
