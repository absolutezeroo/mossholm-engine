//! Creatures in a tick's transaction (ADR 0096), and what the server reads of them as the world opens.

use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::chunk::time_to_db;
use crate::creature::{
    CreatureIndex, CreatureRecord, CreatureWrite, LandGiven, LandLack, StoredTrait, StoredTrust,
};
use crate::{ChunkKey, ColumnKey, DbError, RealmId, StoredGauge, StoredStatus, TickBatch};

/// Checked before anything is written, as the rest of the batch.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    let refused = |fault: &str| Err(DbError::InvalidBatch(format!("creature: {fault}")));
    if let Some(fault) = batch.creatures.iter().find_map(CreatureWrite::fault) {
        return refused(fault);
    }
    if batch.land_given.iter().any(|given| !given.is_valid()) {
        return refused("land given by a file that has no name");
    }
    if batch.land_lacks.iter().any(|lack| !lack.is_valid()) {
        return refused("a region that lacks what none may");
    }
    Ok(())
}

/// The tick's creatures, and the land given those that came with it: both or neither.
pub(super) async fn write(
    tx: &mut Transaction<'static, Sqlite>,
    batch: &TickBatch,
) -> Result<(), DbError> {
    for write in &batch.creatures {
        match &write.now {
            Some((chunk, record)) => put(tx, write.key.get(), *chunk, record).await?,
            None => {
                // Its gauges, its trusts, its statuses and its traits go with it.
                sqlx::query("DELETE FROM creature WHERE creature_id = ?1")
                    .bind(write.key.get())
                    .execute(&mut **tx)
                    .await?;
            }
        }
    }
    for LandGiven { spawn, piece } in &batch.land_given {
        sqlx::query(
            "INSERT INTO creature_land (spawn, piece) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        )
        .bind(spawn)
        .bind(piece.get())
        .execute(&mut **tx)
        .await?;
    }
    for lack in &batch.land_lacks {
        put_lack(tx, lack).await?;
    }
    Ok(())
}

async fn put_lack(
    tx: &mut Transaction<'static, Sqlite>,
    LandLack {
        spawn,
        region,
        lack,
        gone,
        since,
    }: &LandLack,
) -> Result<(), DbError> {
    if (*lack, *gone) == (0, 0) {
        sqlx::query("DELETE FROM creature_lack WHERE spawn = ?1 AND region = ?2")
            .bind(spawn)
            .bind(region.get())
            .execute(&mut **tx)
            .await?;
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO creature_lack (spawn, region, lack, gone, since) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (spawn, region) DO UPDATE SET lack = excluded.lack, gone = excluded.gone, \
         since = excluded.since",
    )
    .bind(spawn)
    .bind(region.get())
    .bind(lack)
    .bind(gone)
    .bind(time_to_db(*since))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn put(
    tx: &mut Transaction<'static, Sqlite>,
    key: i64,
    chunk: ChunkKey,
    record: &CreatureRecord,
) -> Result<(), DbError> {
    let CreatureRecord {
        kind,
        at,
        yaw,
        born,
        saved,
        mother,
        became,
        sooner,
        home,
        gauges,
        trusts,
        statuses,
        coat,
        traits,
        data,
    } = record;
    sqlx::query(
        "INSERT INTO creature (creature_id, chunk, kind, x, y, z, yaw, born, saved, mother, became, \
         home_x, home_y, home_z, data, coat, sooner) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17) \
         ON CONFLICT (creature_id) DO UPDATE SET chunk = excluded.chunk, kind = excluded.kind, \
         x = excluded.x, y = excluded.y, z = excluded.z, yaw = excluded.yaw, \
         born = excluded.born, saved = excluded.saved, mother = excluded.mother, \
         became = excluded.became, home_x = excluded.home_x, home_y = excluded.home_y, \
         home_z = excluded.home_z, data = excluded.data, coat = excluded.coat, \
         sooner = excluded.sooner",
    )
    .bind(key)
    .bind(chunk.get())
    .bind(kind)
    .bind(i64::from(at.x))
    .bind(i64::from(at.y))
    .bind(i64::from(at.z))
    .bind(i64::from(*yaw))
    .bind(time_to_db(*born))
    .bind(time_to_db(*saved))
    .bind(mother.map(crate::CreatureKey::get))
    .bind(time_to_db(*became))
    .bind(home.map(|home| i64::from(home.x)))
    .bind(home.map(|home| i64::from(home.y)))
    .bind(home.map(|home| i64::from(home.z)))
    .bind(data.as_deref())
    .bind(coat.map(i64::from))
    .bind(time_to_db(*sooner))
    .execute(&mut **tx)
    .await?;
    for StoredGauge { gauge, value } in gauges {
        sqlx::query(
            "INSERT INTO creature_gauge (creature, gauge, value) VALUES (?1, ?2, ?3) \
             ON CONFLICT (creature, gauge) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(gauge)
        .bind(i64::from(*value))
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("DELETE FROM creature_trust WHERE creature = ?1")
        .bind(key)
        .execute(&mut **tx)
        .await?;
    for StoredTrust {
        player,
        value,
        seen,
    } in trusts
    {
        // Of a player the world has: one it has no more is forgotten, and stops no commit.
        sqlx::query(
            "INSERT INTO creature_trust (creature, player, value, seen) \
             SELECT ?1, id, ?3, ?4 FROM player WHERE id = ?2",
        )
        .bind(key)
        .bind(i64::from(player.get()))
        .bind(i64::from(*value))
        .bind(time_to_db(*seen))
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("DELETE FROM creature_status WHERE creature = ?1")
        .bind(key)
        .execute(&mut **tx)
        .await?;
    for StoredStatus {
        status,
        times,
        left,
    } in statuses
    {
        sqlx::query(
            "INSERT INTO creature_status (creature, status, times, left_ticks) \
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(key)
        .bind(status)
        .bind(i64::from(*times))
        .bind(left.map(i64::from))
        .execute(&mut **tx)
        .await?;
    }
    for StoredTrait { name, value } in traits {
        // As it was born with: the rows of its first write are those of its life.
        sqlx::query(
            "INSERT INTO creature_trait (creature, trait, value) VALUES (?1, ?2, ?3) \
             ON CONFLICT (creature, trait) DO NOTHING",
        )
        .bind(key)
        .bind(name)
        .bind(i64::from(*value))
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// Where the creatures of `realm` are, the land there that was given its own and the regions that lack some; and the
/// highest number ever given, in any realm. A key that is no chunk of the world is left out: nobody ever goes there.
pub(super) async fn index(writer: &SqlitePool, realm: RealmId) -> Result<CreatureIndex, DbError> {
    let (first, end) = ChunkKey::range(realm);
    let chunks: Vec<i64> =
        sqlx::query_scalar("SELECT DISTINCT chunk FROM creature WHERE chunk BETWEEN ?1 AND ?2")
            .bind(first)
            .bind(end)
            .fetch_all(writer)
            .await?;
    let (first, end) = ColumnKey::range(realm);
    // The ledger of AUTOINCREMENT remembers those that are gone.
    let last: i64 = sqlx::query_scalar(
        "SELECT max(coalesce((SELECT max(creature_id) FROM creature), 0), \
         coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'creature'), 0))",
    )
    .fetch_one(writer)
    .await?;
    let given: Vec<(Option<String>, i64)> = sqlx::query_as(
        "SELECT CASE WHEN length(CAST(spawn AS BLOB)) <= 64 THEN spawn END, piece \
         FROM creature_land WHERE piece BETWEEN ?1 AND ?2 ORDER BY spawn, piece",
    )
    .bind(first)
    .bind(end)
    .fetch_all(writer)
    .await?;
    let lacks: Vec<(Option<String>, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT CASE WHEN length(CAST(spawn AS BLOB)) <= 64 THEN spawn END, region, lack, gone, since \
         FROM creature_lack WHERE region BETWEEN ?1 AND ?2 ORDER BY spawn, region",
    )
    .bind(first)
    .bind(end)
    .fetch_all(writer)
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
