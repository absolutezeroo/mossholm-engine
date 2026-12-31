//! The creatures of one chunk (ADR 0096), read on the chunk readers' queue once the chunk is in memory, as the
//! stacks that lie in it are ([`super::lying`]): the server knows from the opening which chunks have some, and
//! the tick polls the answer.

use std::collections::BTreeMap;

use async_channel::{Receiver, TryRecvError, TrySendError};
use sqlx::Connection;
use sqlx::sqlite::SqliteConnection;

use super::{ChunkLoads, LoadRequest, TryLoadError};
use crate::creature::{
    CreatureRow, MAX_CHUNK_CREATURES, MAX_CREATURE_SAVED_GAUGES, MAX_CREATURE_SAVED_STATUSES,
    MAX_CREATURE_TRAITS, MAX_CREATURE_TRUSTS, StoredCreatures, StoredTrait, StoredTrust,
    creature_from_db,
};
use crate::{ChunkKey, DbError, StoredGauge, StoredStatus};

/// The answer to one load. Rows this build cannot read are counted and left; [`DbError::Closed`]: the
/// database stopped; any other error is transient.
pub type CreatureLoadAnswer = Result<StoredCreatures, DbError>;

/// A load on its way. Dropping it gives the answer up.
#[derive(Debug)]
#[must_use = "dropping a pending load gives its answer up"]
pub struct PendingCreatureLoad {
    answer: Receiver<CreatureLoadAnswer>,
}

impl PendingCreatureLoad {
    /// The answer if it came, else the load itself back (still pending). Never waits.
    pub fn try_answer(self) -> Result<CreatureLoadAnswer, Self> {
        match self.answer.try_recv() {
            Ok(answer) => Ok(answer),
            Err(TryRecvError::Empty) => Err(self),
            Err(TryRecvError::Closed) => Ok(Err(DbError::Closed)),
        }
    }
}

impl ChunkLoads {
    /// Starts loading the creatures of `chunk` without waiting: for a system (INV-09). Never for a chunk
    /// with writes that are not committed.
    pub fn try_load_creatures(&self, chunk: ChunkKey) -> Result<PendingCreatureLoad, TryLoadError> {
        let (reply, answer) = async_channel::bounded(1);
        match self
            .requests
            .try_send(LoadRequest::Creatures { chunk, reply })
        {
            Ok(()) => Ok(PendingCreatureLoad { answer }),
            Err(TrySendError::Full(_)) => Err(TryLoadError::Full),
            Err(TrySendError::Closed(_)) => Err(TryLoadError::Closed),
        }
    }
}

/// The creatures of `chunk`, their gauges, whom they trust, what lasts on them and their traits, from one snapshot.
pub(super) async fn load(connection: &mut SqliteConnection, chunk: ChunkKey) -> CreatureLoadAnswer {
    let bound = |most: usize| i64::try_from(most).unwrap_or(i64::MAX);
    let mut tx = connection.begin().await?;
    let there: i64 = sqlx::query_scalar("SELECT count(*) FROM creature WHERE chunk = ?1")
        .bind(chunk.get())
        .fetch_one(&mut *tx)
        .await?;
    let rows: Vec<CreatureRow> = sqlx::query_as(
        "SELECT creature_id, CASE WHEN length(CAST(kind AS BLOB)) <= 64 THEN kind END, \
         x, y, z, yaw, born, saved, mother, became, home_x, home_y, home_z, data, coat, sooner \
         FROM creature WHERE chunk = ?1 AND (data IS NULL OR length(data) <= 4096) \
         ORDER BY creature_id LIMIT ?2",
    )
    .bind(chunk.get())
    .bind(bound(MAX_CHUNK_CREATURES))
    .fetch_all(&mut *tx)
    .await?;
    let gauges: Vec<(i64, Option<String>, i64)> = sqlx::query_as(
        "SELECT creature, CASE WHEN length(CAST(gauge AS BLOB)) <= 64 THEN gauge END, value \
         FROM creature_gauge WHERE creature IN \
         (SELECT creature_id FROM creature WHERE chunk = ?1 ORDER BY creature_id LIMIT ?2) \
         ORDER BY creature, gauge LIMIT ?3",
    )
    .bind(chunk.get())
    .bind(bound(MAX_CHUNK_CREATURES))
    .bind(bound(MAX_CHUNK_CREATURES * MAX_CREATURE_SAVED_GAUGES))
    .fetch_all(&mut *tx)
    .await?;
    let trusts: Vec<(i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT creature, player, value, seen \
         FROM creature_trust WHERE creature IN \
         (SELECT creature_id FROM creature WHERE chunk = ?1 ORDER BY creature_id LIMIT ?2) \
         ORDER BY creature, player LIMIT ?3",
    )
    .bind(chunk.get())
    .bind(bound(MAX_CHUNK_CREATURES))
    .bind(bound(MAX_CHUNK_CREATURES * MAX_CREATURE_TRUSTS))
    .fetch_all(&mut *tx)
    .await?;
    let statuses: Vec<(i64, Option<String>, i64, Option<i64>)> = sqlx::query_as(
        "SELECT creature, CASE WHEN length(CAST(status AS BLOB)) <= 64 THEN status END, \
         times, left_ticks FROM creature_status WHERE creature IN \
         (SELECT creature_id FROM creature WHERE chunk = ?1 ORDER BY creature_id LIMIT ?2) \
         ORDER BY creature, status LIMIT ?3",
    )
    .bind(chunk.get())
    .bind(bound(MAX_CHUNK_CREATURES))
    .bind(bound(MAX_CHUNK_CREATURES * MAX_CREATURE_SAVED_STATUSES))
    .fetch_all(&mut *tx)
    .await?;
    let traits: Vec<(i64, Option<String>, i64)> = sqlx::query_as(
        "SELECT creature, CASE WHEN length(CAST(trait AS BLOB)) <= 32 THEN trait END, value \
         FROM creature_trait WHERE creature IN \
         (SELECT creature_id FROM creature WHERE chunk = ?1 ORDER BY creature_id LIMIT ?2) \
         ORDER BY creature, trait LIMIT ?3",
    )
    .bind(chunk.get())
    .bind(bound(MAX_CHUNK_CREATURES))
    .bind(bound(MAX_CHUNK_CREATURES * MAX_CREATURE_TRAITS))
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut trusted: BTreeMap<i64, Vec<StoredTrust>> = BTreeMap::new();
    for (creature, player, value, seen) in trusts {
        // One that cannot be read is a stranger again.
        if let Some(trust) = StoredTrust::from_db((player, value, seen)) {
            let trusts = trusted.entry(creature).or_default();
            if trusts.len() < MAX_CREATURE_TRUSTS {
                trusts.push(trust);
            }
        }
    }
    let mut held: BTreeMap<i64, Vec<StoredGauge>> = BTreeMap::new();
    for (creature, gauge, value) in gauges {
        // One that cannot be read begins again as its file says.
        if let Ok(gauge) = StoredGauge::from_db("creature_gauge", gauge, value) {
            held.entry(creature).or_default().push(gauge);
        }
    }
    let mut lasting: BTreeMap<i64, Vec<StoredStatus>> = BTreeMap::new();
    for (creature, status, times, left) in statuses {
        // One that cannot be read is over.
        if let Ok(status) = StoredStatus::from_db("creature_status", (status, times, left)) {
            let statuses = lasting.entry(creature).or_default();
            if statuses.len() < MAX_CREATURE_SAVED_STATUSES {
                statuses.push(status);
            }
        }
    }
    let mut born_with: BTreeMap<i64, Vec<StoredTrait>> = BTreeMap::new();
    for (creature, name, value) in traits {
        // One that cannot be read is as its number says.
        if let Some(read) = StoredTrait::from_db(name, value) {
            let traits = born_with.entry(creature).or_default();
            if traits.len() < MAX_CREATURE_TRAITS {
                traits.push(read);
            }
        }
    }
    let creatures: Vec<_> = (rows.into_iter())
        .filter_map(creature_from_db)
        .map(|(key, mut record)| {
            record.gauges = held.remove(&key.get()).unwrap_or_default();
            record.trusts = trusted.remove(&key.get()).unwrap_or_default();
            record.statuses = lasting.remove(&key.get()).unwrap_or_default();
            record.traits = born_with.remove(&key.get()).unwrap_or_default();
            (key, record)
        })
        .collect();
    Ok(StoredCreatures {
        left: usize::try_from(there)
            .unwrap_or_default()
            .saturating_sub(creatures.len()),
        creatures,
    })
}
