//! What a realm has beside its chunks (ADR 0109), read once as it opens, on the chunk readers' queue: the main one's as the
//! world opens, another's when somebody is to enter it, while the tick goes on.

use sqlx::Connection;
use sqlx::sqlite::SqliteConnection;

use super::{ChunkLoads, LoadRequest};
use crate::item::{LYING, OwedRow};
use crate::{
    ChunkKey, ColumnKey, CreatureIndex, DbError, LandGiven, LandLack, MAX_ITEM_NAME_LEN,
    MAX_STACK_DATA_LEN, MetaKey, OwedChunk, OwedGive, RealmId,
};

/// What the server knows of a realm before any of its chunks is loaded.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RealmRows {
    /// The chunks where stacks lie, each once.
    pub lying: Vec<ChunkKey>,
    /// What the blocks that went are to leave still, each chunk once.
    pub owed: Vec<OwedChunk>,
    /// Where its creatures are and the land there that was given its own, with the highest number given to one in any
    /// realm.
    pub creatures: CreatureIndex,
    /// What it has of its own of what the world keeps by name; none for the main one, whose are the world's.
    pub meta: Vec<(MetaKey, String)>,
}

/// The answer to one load. [`DbError::Corrupt`]: rows this build cannot read; [`DbError::Closed`]: the database stopped; any
/// other error is transient.
pub type RealmLoadAnswer = Result<RealmRows, DbError>;

impl ChunkLoads {
    /// What `realm` has beside its chunks, read like [`ChunkLoads::load`]: for a task on a pool, never in a system. Never
    /// for a realm with writes that are not committed.
    pub async fn load_realm(&self, realm: RealmId) -> RealmLoadAnswer {
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send(LoadRequest::Realm { realm, reply })
            .await
            .map_err(|_| DbError::Closed)?;
        answer.recv().await.map_err(|_| DbError::Closed)?
    }

    /// [`ChunkLoads::load_realm`], blocking the calling thread: start-up only, and tests.
    pub fn load_realm_blocking(&self, realm: RealmId) -> RealmLoadAnswer {
        let (reply, answer) = async_channel::bounded(1);
        self.requests
            .send_blocking(LoadRequest::Realm { realm, reply })
            .map_err(|_| DbError::Closed)?;
        answer.recv_blocking().map_err(|_| DbError::Closed)?
    }
}

/// All of it from one snapshot: a tick that turns what is owed into stacks is seen whole or not at all.
pub(crate) async fn load_realm(
    connection: &mut SqliteConnection,
    realm: RealmId,
) -> RealmLoadAnswer {
    let mut tx = connection.begin().await?;
    let rows = RealmRows {
        lying: lying(&mut tx, realm).await?,
        owed: owed(&mut tx, realm).await?,
        creatures: creatures(&mut tx, realm).await?,
        meta: meta(&mut tx, realm).await?,
    };
    tx.commit().await?;
    Ok(rows)
}

/// The table takes no key but those of [`MetaKey::OF_REALMS`], and no value longer than a tick writes.
async fn meta(
    connection: &mut SqliteConnection,
    realm: RealmId,
) -> Result<Vec<(MetaKey, String)>, DbError> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM realm_meta WHERE realm = ?1 ORDER BY key")
            .bind(i64::from(realm.get()))
            .fetch_all(connection)
            .await?;
    (rows.into_iter())
        .map(|(name, value)| {
            let key = MetaKey::OF_REALMS.iter().find(|key| key.as_str() == name);
            key.map(|&key| (key, value))
                .ok_or_else(|| DbError::corrupt("realm_meta", format!("an unknown key {name:?}")))
        })
        .collect()
}

/// A key that is no chunk of the world is left out: nobody ever goes there.
async fn lying(
    connection: &mut SqliteConnection,
    realm: RealmId,
) -> Result<Vec<ChunkKey>, DbError> {
    let (first, last) = ChunkKey::range(realm);
    let keys: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT owner_id FROM item WHERE owner_kind = ?1 AND owner_id BETWEEN ?2 AND ?3",
    )
    .bind(LYING)
    .bind(first)
    .bind(last)
    .fetch_all(connection)
    .await?;
    Ok(keys.into_iter().filter_map(ChunkKey::from_raw).collect())
}

/// What blocks are to leave still, by chunk. A row that no server writes is left out and said: never a reason
/// to refuse the world.
async fn owed(
    connection: &mut SqliteConnection,
    realm: RealmId,
) -> Result<Vec<OwedChunk>, DbError> {
    let (first, last) = ChunkKey::range(realm);
    // The name and the data each after whether there is one: none longer than a server writes is read.
    type Row = (i64, i64, bool, Option<String>, i64, bool, Option<Vec<u8>>);
    let most = |len: usize| i64::try_from(len).unwrap_or(i64::MAX);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT chunk, local, type_name IS NOT NULL, \
         CASE WHEN length(CAST(type_name AS BLOB)) <= ?1 THEN type_name END, quantity, \
         data IS NOT NULL, CASE WHEN length(data) <= ?2 THEN data END \
         FROM owed WHERE chunk BETWEEN ?3 AND ?4 ORDER BY chunk, place",
    )
    .bind(most(MAX_ITEM_NAME_LEN))
    .bind(most(MAX_STACK_DATA_LEN))
    .bind(first)
    .bind(last)
    .fetch_all(connection)
    .await?;
    let mut chunks: Vec<OwedChunk> = Vec::new();
    let mut unreadable = 0_usize;
    for (chunk, local, named, name, quantity, carries, data) in rows {
        let whole = named == name.is_some() && carries == data.is_some();
        let row: OwedRow = (local, name, quantity, data);
        let give = OwedGive::from_row(row).filter(|_| whole);
        let (Some(chunk), Some(give)) = (ChunkKey::from_raw(chunk), give) else {
            unreadable += 1;
            continue;
        };
        match chunks.last_mut().filter(|last| last.chunk == chunk) {
            Some(last) => last.list.push(give),
            None => chunks.push(OwedChunk {
                chunk,
                list: vec![give],
            }),
        }
    }
    if unreadable > 0 {
        tracing::warn!(
            unreadable,
            "world database: items that blocks were to leave cannot be read: they are lost"
        );
    }
    Ok(chunks)
}

/// Where the creatures of `realm` are, the land there that was given its own and the regions that lack some; and the
/// highest number ever given, in any realm. A key that is no chunk of the world is left out: nobody ever goes there.
async fn creatures(
    connection: &mut SqliteConnection,
    realm: RealmId,
) -> Result<CreatureIndex, DbError> {
    let (first, end) = ChunkKey::range(realm);
    let chunks: Vec<i64> =
        sqlx::query_scalar("SELECT DISTINCT chunk FROM creature WHERE chunk BETWEEN ?1 AND ?2")
            .bind(first)
            .bind(end)
            .fetch_all(&mut *connection)
            .await?;
    let (first, end) = ColumnKey::range(realm);
    // The ledger of AUTOINCREMENT remembers those that are gone.
    let last: i64 = sqlx::query_scalar(
        "SELECT max(coalesce((SELECT max(creature_id) FROM creature), 0), \
         coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'creature'), 0))",
    )
    .fetch_one(&mut *connection)
    .await?;
    let given: Vec<(Option<String>, i64)> = sqlx::query_as(
        "SELECT CASE WHEN length(CAST(spawn AS BLOB)) <= 64 THEN spawn END, piece \
         FROM creature_land WHERE piece BETWEEN ?1 AND ?2 ORDER BY spawn, piece",
    )
    .bind(first)
    .bind(end)
    .fetch_all(&mut *connection)
    .await?;
    let lacks: Vec<(Option<String>, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT CASE WHEN length(CAST(spawn AS BLOB)) <= 64 THEN spawn END, region, lack, gone, since \
         FROM creature_lack WHERE region BETWEEN ?1 AND ?2 ORDER BY spawn, region",
    )
    .bind(first)
    .bind(end)
    .fetch_all(&mut *connection)
    .await?;
    Ok(CreatureIndex {
        chunks: chunks.into_iter().filter_map(ChunkKey::from_raw).collect(),
        last: last.max(0),
        given: (given.into_iter())
            .map(|(spawn, piece)| LandGiven::from_db(spawn, piece))
            .collect::<Result<_, _>>()?,
        lacks: (lacks.into_iter())
            .map(LandLack::from_db)
            .collect::<Result<_, _>>()?,
    })
}
