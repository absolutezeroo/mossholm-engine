//! Names that packs gave up, written as they are today ([`Renaming`]), at start-up, before anything of the world is read:
//! a tick finds its stacks by their item's name too, so a name changed in memory alone would part the server from its
//! database at the first two stacks made one.
//!
//! What a history says (`item_events`) keeps the name of its day. A name nobody knows is left as it is.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use sqlx::{Sqlite, SqliteConnection, Transaction};

use super::{Database, rollback};
use crate::request::{Carried, CarriedBy, KeptName, Rename, Renaming};
use crate::{DbError, MAX_STACK_DATA_LEN};

#[cfg(test)]
mod tests;

/// The longest name that is looked at: longer than any a table takes.
const MAX_NAME: i64 = 256;
/// How many of the stacks that carry something are in memory at once.
const PAGE: i64 = 1_024;

/// A column that holds names: `?1` is the one it was, `?2` today's.
struct Column {
    kind: KeptName,
    /// Every name there, once, of at most `?1` bytes.
    names: &'static str,
    /// Goes first, where two rows cannot be beside each other: it takes out those of the name it was beside which there is one of
    /// today's, since what is known under today's name was written last, or adds them up.
    beside: Option<&'static str>,
    rename: &'static str,
}

const COLUMNS: [Column; 17] = [
    Column {
        kind: KeptName::Fluid,
        names: "SELECT DISTINCT fluid FROM block_fluid WHERE length(CAST(fluid AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE block_fluid SET fluid = ?2 WHERE fluid = ?1",
    },
    Column {
        kind: KeptName::Item,
        names: "SELECT DISTINCT type_name FROM item WHERE length(CAST(type_name AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE item SET type_name = ?2 WHERE type_name = ?1",
    },
    Column {
        kind: KeptName::Item,
        names: "SELECT DISTINCT type_name FROM owed \
                WHERE type_name IS NOT NULL AND length(CAST(type_name AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE owed SET type_name = ?2 WHERE type_name = ?1",
    },
    Column {
        kind: KeptName::Item,
        names: "SELECT DISTINCT name FROM player_cooldown WHERE length(CAST(name AS BLOB)) <= ?1",
        beside: Some(
            "DELETE FROM player_cooldown WHERE name = ?1 \
             AND player IN (SELECT player FROM player_cooldown WHERE name = ?2)",
        ),
        rename: "UPDATE player_cooldown SET name = ?2 WHERE name = ?1",
    },
    // What one brought under both names is one number.
    Column {
        kind: KeptName::Item,
        names: "SELECT DISTINCT type_name FROM realm_share \
                WHERE length(CAST(type_name AS BLOB)) <= ?1",
        beside: Some(
            "INSERT INTO realm_share (realm, type_name, player, brought, due) \
             SELECT realm, ?2, player, brought, due FROM realm_share WHERE type_name = ?1 \
             ON CONFLICT (realm, type_name, player) DO UPDATE \
             SET brought = brought + excluded.brought, due = due + excluded.due",
        ),
        rename: "DELETE FROM realm_share WHERE type_name = ?1 AND ?2 <> ?1",
    },
    Column {
        kind: KeptName::Creature,
        names: "SELECT DISTINCT kind FROM creature WHERE length(CAST(kind AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE creature SET kind = ?2 WHERE kind = ?1",
    },
    Column {
        kind: KeptName::Spawn,
        names: "SELECT DISTINCT spawn FROM creature_land WHERE length(CAST(spawn AS BLOB)) <= ?1",
        beside: Some(
            "DELETE FROM creature_land WHERE spawn = ?1 \
             AND piece IN (SELECT piece FROM creature_land WHERE spawn = ?2)",
        ),
        rename: "UPDATE creature_land SET spawn = ?2 WHERE spawn = ?1",
    },
    Column {
        kind: KeptName::Spawn,
        names: "SELECT DISTINCT spawn FROM creature_lack WHERE length(CAST(spawn AS BLOB)) <= ?1",
        beside: Some(
            "DELETE FROM creature_lack WHERE spawn = ?1 \
             AND region IN (SELECT region FROM creature_lack WHERE spawn = ?2)",
        ),
        rename: "UPDATE creature_lack SET spawn = ?2 WHERE spawn = ?1",
    },
    Column {
        kind: KeptName::Gauge,
        names: "SELECT DISTINCT gauge FROM player_gauge WHERE length(CAST(gauge AS BLOB)) <= ?1",
        beside: Some(
            "DELETE FROM player_gauge WHERE gauge = ?1 \
             AND player IN (SELECT player FROM player_gauge WHERE gauge = ?2)",
        ),
        rename: "UPDATE player_gauge SET gauge = ?2 WHERE gauge = ?1",
    },
    Column {
        kind: KeptName::CreatureGauge,
        names: "SELECT DISTINCT gauge FROM creature_gauge WHERE length(CAST(gauge AS BLOB)) <= ?1",
        beside: Some(
            "DELETE FROM creature_gauge WHERE gauge = ?1 \
             AND creature IN (SELECT creature FROM creature_gauge WHERE gauge = ?2)",
        ),
        rename: "UPDATE creature_gauge SET gauge = ?2 WHERE gauge = ?1",
    },
    Column {
        kind: KeptName::Status,
        names: "SELECT DISTINCT status FROM player_status WHERE length(CAST(status AS BLOB)) <= ?1",
        beside: Some(
            "DELETE FROM player_status WHERE status = ?1 \
             AND player IN (SELECT player FROM player_status WHERE status = ?2)",
        ),
        rename: "UPDATE player_status SET status = ?2 WHERE status = ?1",
    },
    Column {
        kind: KeptName::Status,
        names: "SELECT DISTINCT status FROM creature_status WHERE length(CAST(status AS BLOB)) <= ?1",
        beside: Some(
            "DELETE FROM creature_status WHERE status = ?1 \
             AND creature IN (SELECT creature FROM creature_status WHERE status = ?2)",
        ),
        rename: "UPDATE creature_status SET status = ?2 WHERE status = ?1",
    },
    Column {
        kind: KeptName::Mode,
        names: "SELECT DISTINCT mode FROM player_mode \
                WHERE mode IS NOT NULL AND length(CAST(mode AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE player_mode SET mode = ?2 WHERE mode = ?1",
    },
    // A player has each set of slots once, the one it holds or one put aside. Where it has both, neither goes: the
    // stacks of the one it was stay in it, under its name.
    Column {
        kind: KeptName::Inventory,
        names: "SELECT DISTINCT holds FROM player_mode WHERE length(CAST(holds AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE player_mode SET holds = ?2 WHERE holds = ?1 AND NOT EXISTS \
                 (SELECT 1 FROM player_inventory AS aside \
                  WHERE aside.player = player_mode.player AND aside.name = ?2)",
    },
    Column {
        kind: KeptName::Inventory,
        names: "SELECT DISTINCT name FROM player_inventory WHERE length(CAST(name AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE player_inventory SET name = ?2 WHERE name = ?1 \
                 AND NOT EXISTS (SELECT 1 FROM player_inventory AS other \
                                 WHERE other.player = player_inventory.player AND other.name = ?2) \
                 AND NOT EXISTS (SELECT 1 FROM player_mode AS held \
                                 WHERE held.player = player_inventory.player AND held.holds = ?2)",
    },
    // One realm lives under a name and a key. Where both names have one, neither goes: the one that has the former name
    // keeps it, and all that is in it.
    Column {
        kind: KeptName::Realm,
        names: "SELECT DISTINCT name FROM realm WHERE length(CAST(name AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE realm SET name = ?2 WHERE name = ?1 AND NOT EXISTS \
                 (SELECT 1 FROM realm AS other \
                  WHERE other.name = ?2 AND other.key = realm.key AND other.state = 0)",
    },
    Column {
        kind: KeptName::Realm,
        names: "SELECT DISTINCT realm FROM waiting WHERE length(CAST(realm AS BLOB)) <= ?1",
        beside: None,
        rename: "UPDATE waiting SET realm = ?2 WHERE realm = ?1",
    },
];

/// The dangers chosen for realms of their own (`realm_meta`).
const DANGER_OF_REALMS: Column = Column {
    kind: KeptName::Danger,
    names: "SELECT DISTINCT value FROM realm_meta \
            WHERE key = 'danger' AND length(CAST(value AS BLOB)) <= ?1",
    beside: None,
    rename: "UPDATE realm_meta SET value = ?2 WHERE key = 'danger' AND value = ?1",
};

/// The danger chosen for the world ([`crate::MetaKey::Danger`]).
const DANGER: Column = Column {
    kind: KeptName::Danger,
    names: "SELECT value FROM world_meta WHERE key = 'danger' AND length(CAST(value AS BLOB)) <= ?1",
    beside: None,
    rename: "UPDATE world_meta SET value = ?2 WHERE key = 'danger' AND value = ?1",
};

impl Database {
    /// What stacks carry that has one of `all` in it, each once: of those a player, a container or the ground has, and of
    /// those that blocks are to leave still. They are gone through once, however many are looked for.
    pub(crate) async fn carrying(&self, all: &[Vec<u8>]) -> Result<Vec<Carried>, DbError> {
        let wanted = Wanted::new(all);
        let most = i64::try_from(MAX_STACK_DATA_LEN).unwrap_or(i64::MAX);
        let mut found = Vec::new();
        let mut after = Some(i64::MIN);
        while let Some(last) = after {
            let page: Vec<(i64, Vec<u8>)> = sqlx::query_as(
                "SELECT item_id, data FROM item \
                 WHERE item_id > ?1 AND data IS NOT NULL AND length(data) <= ?2 \
                 ORDER BY item_id LIMIT ?3",
            )
            .bind(last)
            .bind(most)
            .bind(PAGE)
            .fetch_all(&self.writer)
            .await?;
            after = page.last().map(|&(item, _)| item);
            let page = (page.into_iter()).map(|(item, data)| (CarriedBy::Stack(item), data));
            found.extend(wanted.among(page));
        }
        let mut after = Some((i64::MIN, i64::MIN));
        while let Some((last_chunk, last_place)) = after {
            let page: Vec<(i64, i64, Vec<u8>)> = sqlx::query_as(
                "SELECT chunk, place, data FROM owed \
                 WHERE (chunk, place) > (?1, ?2) AND data IS NOT NULL AND length(data) <= ?3 \
                 ORDER BY chunk, place LIMIT ?4",
            )
            .bind(last_chunk)
            .bind(last_place)
            .bind(most)
            .bind(PAGE)
            .fetch_all(&self.writer)
            .await?;
            after = page.last().map(|&(chunk, place, _)| (chunk, place));
            let page = (page.into_iter())
                .map(|(chunk, place, data)| (CarriedBy::Owed { chunk, place }, data));
            found.extend(wanted.among(page));
        }
        Ok(found)
    }

    /// Writes `renaming` in one `BEGIN IMMEDIATE` transaction: how many rows it changed. Refused while the journal is
    /// halted; a failure writes nothing. Done again, it finds nothing more.
    pub(crate) async fn rename(&self, renaming: &Renaming) -> Result<u64, DbError> {
        if self.journal_halted.load(Ordering::Relaxed) {
            return Err(DbError::JournalHalted);
        }
        check(renaming)?;
        let mut tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
        match write(&mut tx, renaming).await {
            Ok(changed) => {
                tx.commit().await?;
                Ok(changed)
            }
            Err(e) => {
                rollback(tx).await;
                Err(e)
            }
        }
    }
}

/// Bytes that are looked for in what stacks carry.
struct Wanted<'a> {
    all: BTreeSet<&'a [u8]>,
    /// The lengths they have: few, as names have, where the bytes may be thousands.
    lengths: BTreeSet<usize>,
}

impl<'a> Wanted<'a> {
    fn new(all: &'a [Vec<u8>]) -> Self {
        let all: BTreeSet<&[u8]> = (all.iter().map(Vec::as_slice))
            .filter(|bytes| !bytes.is_empty())
            .collect();
        let lengths = all.iter().map(|bytes| bytes.len()).collect();
        Self { all, lengths }
    }

    fn is_in(&self, data: &[u8]) -> bool {
        (self.lengths.iter())
            .any(|&length| (data.windows(length)).any(|part| self.all.contains(part)))
    }

    /// Those of `stacks` that have one of them.
    fn among(
        &self,
        stacks: impl Iterator<Item = (CarriedBy, Vec<u8>)>,
    ) -> impl Iterator<Item = Carried> {
        (stacks.filter(|(_, data)| self.is_in(data))).map(|(by, data)| Carried { by, data })
    }
}

/// That no name of today is a former one too, and each former one has a single other: what comes of them would else hang
/// on their order.
fn check(renaming: &Renaming) -> Result<(), DbError> {
    let today: BTreeSet<(KeptName, &str)> = (renaming.names.iter())
        .map(|rename| (rename.kind, rename.to.as_str()))
        .collect();
    let mut former = BTreeSet::new();
    for Rename { kind, from, to } in &renaming.names {
        let sound = !from.is_empty() && !to.is_empty();
        if !sound
            || today.contains(&(*kind, from.as_str()))
            || !former.insert((*kind, from.as_str()))
        {
            return Err(DbError::InvalidBatch(format!(
                "`{from}` cannot become `{to}` with the other names of this request"
            )));
        }
    }
    Ok(())
}

async fn write(tx: &mut Transaction<'static, Sqlite>, renaming: &Renaming) -> Result<u64, DbError> {
    let mut changed = 0;
    for column in COLUMNS.iter().chain([&DANGER, &DANGER_OF_REALMS]) {
        changed += rename_in(tx, column, &renaming.names).await?;
    }
    for Carried { by, data } in &renaming.carried {
        let done = match *by {
            CarriedBy::Stack(item) => {
                sqlx::query("UPDATE item SET data = ?2 WHERE item_id = ?1 AND data IS NOT NULL")
                    .bind(item)
                    .bind(data.as_slice())
                    .execute(&mut **tx)
                    .await?
            }
            CarriedBy::Owed { chunk, place } => {
                sqlx::query(
                    "UPDATE owed SET data = ?3 \
                     WHERE chunk = ?1 AND place = ?2 AND data IS NOT NULL",
                )
                .bind(chunk)
                .bind(place)
                .bind(data.as_slice())
                .execute(&mut **tx)
                .await?
            }
        };
        if done.rows_affected() != 1 {
            return Err(DbError::InvalidBatch(format!("no stack is {by:?}")));
        }
        changed += 1;
    }
    Ok(changed)
}

/// Only for the names that are there: a pack may have given up thousands, of which a world knows a few.
async fn rename_in(
    connection: &mut SqliteConnection,
    column: &Column,
    names: &[Rename],
) -> Result<u64, DbError> {
    let mut names = names.iter().filter(|rename| rename.kind == column.kind);
    let Some(first) = names.next() else {
        return Ok(0);
    };
    let there: Vec<String> = sqlx::query_scalar(column.names)
        .bind(MAX_NAME)
        .fetch_all(&mut *connection)
        .await?;
    let there: BTreeSet<String> = there.into_iter().collect();
    let mut changed = 0;
    for Rename { from, to, .. } in [first].into_iter().chain(names) {
        if !there.contains(from) {
            continue;
        }
        for sql in column.beside.into_iter().chain([column.rename]) {
            let done = sqlx::query(sql)
                .bind(from.as_str())
                .bind(to.as_str())
                .execute(&mut *connection)
                .await?;
            changed += done.rows_affected();
        }
    }
    Ok(changed)
}
