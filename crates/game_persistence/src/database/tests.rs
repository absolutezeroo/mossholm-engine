//! The database on a real file, one temporary folder per test: PRAGMAs, migrations up and
//! down, refusals, the block name table's append-only rule, `world_meta`.

use std::fs;

use super::*;
use crate::test_support::{TempDir, block_on, open, open_with_info, row};

async fn int_pragma(db: &Database, pragma: &'static str) -> i64 {
    sqlx::query_scalar::<_, i64>(pragma)
        .fetch_one(db.writer())
        .await
        .unwrap()
}

/// The tables [`world_tables`] looks for, in name order.
const WORLD_TABLES: [&str; 29] = [
    "block_fluid",
    "block_names",
    "block_work",
    "cell_data",
    "chunk_sky",
    "column_surface",
    "creature",
    "creature_gauge",
    "creature_lack",
    "creature_land",
    "creature_status",
    "creature_trait",
    "id_blocks",
    "item",
    "item_events",
    "lying",
    "mod_data",
    "owed",
    "player_way",
    "realm",
    "realm_bearer",
    "realm_land",
    "realm_member",
    "realm_meta",
    "realm_share",
    "timed_cell",
    "timed_chunk",
    "waiting",
    "world_meta",
];

/// The tables of the first migration, the stored sky's, the stored surface's and those of what time
/// changes, that exist.
async fn world_tables(db: &Database) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT name FROM sqlite_master WHERE type = 'table' \
         AND name IN ('block_fluid', 'block_names', 'block_work', 'cell_data', 'chunk_sky', 'column_surface', \
         'creature', 'creature_gauge', 'creature_lack', 'creature_land', 'creature_status', 'creature_trait', 'id_blocks', 'item', 'item_events', 'lying', 'mod_data', 'owed', 'player_way', 'realm', 'realm_bearer', 'realm_land', 'realm_member', 'realm_meta', 'realm_share', 'timed_cell', 'timed_chunk', 'waiting', 'world_meta') \
         ORDER BY name",
    )
    .fetch_all(db.writer())
    .await
    .unwrap()
}

#[test]
fn the_bundled_sqlite_is_recent_enough() {
    let temp = TempDir::new("version");
    let info = block_on(async {
        let (db, info) = open_with_info(&temp).await;
        db.close().await.unwrap();
        info
    });
    let parts: Vec<u32> = info
        .sqlite_version
        .split('.')
        .map(|part| part.parse().unwrap())
        .collect();
    let version = (parts[0], parts[1], parts.get(2).copied().unwrap_or(0));
    assert!(
        version >= MIN_SQLITE_VERSION,
        "bundled SQLite {} is older than {MIN_SQLITE_VERSION:?}",
        info.sqlite_version
    );
    assert!(info.created);
}

#[test]
fn the_pragmas_are_applied() {
    for (durability, synchronous) in [(Durability::Normal, 1), (Durability::Full, 2)] {
        let temp = TempDir::new(&format!("pragmas-{synchronous}"));
        let settings = DbSettings {
            durability,
            busy_timeout: std::time::Duration::from_millis(4_321),
            journal_size_limit: 3 * 1024 * 1024,
            ..DbSettings::default()
        };
        block_on(async {
            let (db, _) = Database::open(&temp.db(), &settings).await.unwrap();
            let journal_mode = sqlx::query_scalar::<_, String>("PRAGMA journal_mode")
                .fetch_one(db.writer())
                .await
                .unwrap();
            assert_eq!(journal_mode, "wal");
            assert_eq!(int_pragma(&db, "PRAGMA synchronous").await, synchronous);
            assert_eq!(int_pragma(&db, "PRAGMA foreign_keys").await, 1);
            assert_eq!(int_pragma(&db, "PRAGMA busy_timeout").await, 4_321);
            assert_eq!(
                int_pragma(&db, "PRAGMA page_size").await,
                i64::from(PAGE_SIZE)
            );
            assert_eq!(int_pragma(&db, "PRAGMA auto_vacuum").await, 0);
            assert_eq!(
                int_pragma(&db, "PRAGMA journal_size_limit").await,
                3 * 1024 * 1024
            );
            assert_eq!(int_pragma(&db, "PRAGMA mmap_size").await, 0);
            db.close().await.unwrap();
        });
    }
}

#[test]
fn the_migrations_go_down_and_up_again() {
    let temp = TempDir::new("migrations");
    block_on(async {
        let db = open(&temp).await;
        assert_eq!(world_tables(&db).await, WORLD_TABLES);
        MIGRATOR.undo(db.writer(), 0).await.unwrap();
        assert!(world_tables(&db).await.is_empty());
        MIGRATOR.run(db.writer()).await.unwrap();
        assert_eq!(world_tables(&db).await, WORLD_TABLES);
        db.close().await.unwrap();
        // Opening an up-to-date file applies nothing and keeps its rows.
        let db = open(&temp).await;
        db.handle(Request::RecordBlockNames(vec![row(0, "mossholm:air")]))
            .await
            .unwrap();
        db.close().await.unwrap();
        let db = open(&temp).await;
        assert_eq!(
            db.handle(Request::BlockNames).await.unwrap(),
            Outcome::BlockNames(vec![row(0, "mossholm:air")])
        );
        db.close().await.unwrap();
    });
}

/// The mixed cells' migration goes down only while no second part is stored (in the
/// journal or in a checkpoint's layer)
/// (dropping its columns would turn mixed cells into single blocks without a word), and its
/// rows survive a failed attempt.
#[test]
fn the_mixed_cells_migration_never_goes_down_over_a_second_part() {
    let temp = TempDir::new("mixed_cells_down");
    block_on(async {
        let db = open(&temp).await;
        let mut mixed = crate::test_support::edit(crate::test_support::key(1), 1, 3, 2);
        mixed.second = game_voxel::BlockId(4);
        crate::test_support::commit(
            &db,
            crate::TickBatch {
                edits: vec![mixed],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        assert!(
            MIGRATOR
                .undo(db.writer(), 20_261_213_200_000)
                .await
                .is_err()
        );
        let second: i64 = sqlx::query_scalar("SELECT second FROM chunk_edits")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(second, 4);
        // The later migrations went down before the refusal.
        MIGRATOR.run(db.writer()).await.unwrap();
        // The part broken (a single block again), but a checkpoint holding a layer: still not.
        sqlx::query("UPDATE chunk_edits SET second = 0")
            .execute(db.writer())
            .await
            .unwrap();
        let mut with_layer =
            crate::test_support::uniform_checkpoint(crate::test_support::key(2), 1, 3);
        with_layer.parts = Some(
            crate::ChunkBlob::from_payload(&game_protocol::ChunkPayload::Uniform(
                game_voxel::BlockId(5),
            ))
            .unwrap(),
        );
        crate::test_support::commit(
            &db,
            crate::TickBatch {
                checkpoints: vec![with_layer],
                ..Default::default()
            },
        )
        .await;
        assert!(
            MIGRATOR
                .undo(db.writer(), 20_261_213_200_000)
                .await
                .is_err()
        );
        sqlx::query("UPDATE chunk SET parts = NULL, parts_codec = NULL")
            .execute(db.writer())
            .await
            .unwrap();
        // Nothing mixed left: it goes down and up.
        MIGRATOR
            .undo(db.writer(), 20_261_213_200_000)
            .await
            .unwrap();
        MIGRATOR.run(db.writer()).await.unwrap();
        db.close().await.unwrap();
    });
}

/// ADR 0047: the fluids' migration goes down only while no fluid is stored, in the
/// journal or in a checkpoint's layer (dropping its columns would drain the world), and its
/// rows survive a failed attempt; a world without a fluid goes down and up.
#[test]
fn the_fluids_migration_never_goes_down_over_a_fluid() {
    use crate::test_support::{commit, edit, key, uniform_checkpoint};
    const BEFORE: i64 = 20_261_221_120_000;
    let temp = TempDir::new("fluids_down");
    block_on(async {
        let db = open(&temp).await;
        let mut wet = edit(key(1), 1, 3, 0);
        wet.fluid = game_voxel::BlockId(4);
        let mut sea = uniform_checkpoint(key(2), 1, 0);
        sea.fluids = Some(
            crate::ChunkBlob::from_payload(&game_protocol::ChunkPayload::Uniform(
                game_voxel::BlockId(5),
            ))
            .unwrap(),
        );
        let batch = crate::TickBatch {
            edits: vec![wet],
            checkpoints: vec![sea],
            ..Default::default()
        };
        commit(&db, batch).await;
        for drain in [
            "UPDATE chunk_edits SET fluid = 0",
            "UPDATE chunk SET fluids = NULL, fluids_codec = NULL",
        ] {
            assert!(MIGRATOR.undo(db.writer(), BEFORE).await.is_err());
            sqlx::query(drain).execute(db.writer()).await.unwrap();
        }
        MIGRATOR.undo(db.writer(), BEFORE).await.unwrap();
        MIGRATOR.run(db.writer()).await.unwrap();
        let rows: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM chunk) + (SELECT count(*) FROM chunk_edits)",
        )
        .fetch_one(db.writer())
        .await
        .unwrap();
        assert_eq!(rows, 2, "the chunk and its journal row are kept");
        db.close().await.unwrap();
    });
}

/// The migration that lets id 0 be `mossholm:air` keeps a world of the `core` era
/// (its `core:air` row and the others) through the table's rebuild, and still refuses any
/// other name at id 0.
#[test]
fn the_air_name_migration_keeps_a_core_world() {
    let temp = TempDir::new("air_name");
    block_on(async {
        let db = open(&temp).await;
        // Back to the schema before the migration, with a world of that era in it.
        MIGRATOR
            .undo(db.writer(), 20_261_213_180_000)
            .await
            .unwrap();
        db.handle(Request::RecordBlockNames(vec![
            row(0, "core:air"),
            row(1, "core:stone"),
        ]))
        .await
        .unwrap();
        MIGRATOR.run(db.writer()).await.unwrap();
        assert_eq!(
            db.handle(Request::BlockNames).await.unwrap(),
            Outcome::BlockNames(vec![row(0, "core:air"), row(1, "core:stone")])
        );
        db.close().await.unwrap();
        // A new world takes `mossholm:air`; another name at id 0 is refused.
        let fresh = TempDir::new("air_name_fresh");
        let db = open(&fresh).await;
        assert!(
            db.handle(Request::RecordBlockNames(vec![row(0, "mossholm:stone")]))
                .await
                .is_err()
        );
        db.handle(Request::RecordBlockNames(vec![row(0, "mossholm:air")]))
            .await
            .unwrap();
        db.close().await.unwrap();
    });
}

#[test]
fn a_database_from_a_newer_build_is_refused() {
    let temp = TempDir::new("newer");
    const FUTURE: i64 = 99_991_231_235_959;
    block_on(async {
        let db = open(&temp).await;
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, \
             execution_time) VALUES (?1, 'from the future', 1, x'00', 0)",
        )
        .bind(FUTURE)
        .execute(db.writer())
        .await
        .unwrap();
        db.close().await.unwrap();
        match Database::open(&temp.db(), &DbSettings::default()).await {
            Err(OpenError::NewerSchema { version, .. }) => assert_eq!(version, FUTURE),
            Err(other) => panic!("expected NewerSchema, got {other}"),
            Ok(_) => panic!("expected NewerSchema, the file opened"),
        }
    });
}

#[test]
fn a_file_that_is_not_a_database_is_refused_untouched() {
    let temp = TempDir::new("garbage");
    let garbage = vec![0xAB_u8; 8_192];
    fs::write(temp.db(), &garbage).unwrap();
    let opened = block_on(Database::open(&temp.db(), &DbSettings::default()));
    match opened {
        Err(OpenError::Connect { .. } | OpenError::Corrupt { .. }) => {}
        Err(other) => panic!("expected a refusal to open, got {other}"),
        Ok(_) => panic!("a file of garbage opened as a database"),
    }
    assert_eq!(fs::read(temp.db()).unwrap(), garbage);
}

#[test]
fn block_names_are_only_appended() {
    let temp = TempDir::new("append");
    block_on(async {
        let db = open(&temp).await;
        let table = vec![row(0, "mossholm:air"), row(1, "mossholm:stone")];
        assert_eq!(
            db.handle(Request::RecordBlockNames(table.clone()))
                .await
                .unwrap(),
            Outcome::Recorded
        );
        let refused = [
            // Reuses an id.
            vec![row(1, "mossholm:dirt")],
            // Skips one.
            vec![row(3, "mossholm:dirt")],
            // The second row reuses the first's id: nothing of the request is written.
            vec![row(2, "mossholm:dirt"), row(2, "mossholm:sand")],
        ];
        for rows in refused {
            match db.handle(Request::RecordBlockNames(rows.clone())).await {
                Err(DbError::NotAppended { .. }) => {}
                other => panic!("{rows:?}: expected NotAppended, got {other:?}"),
            }
        }
        // A name already in the table (UNIQUE).
        assert!(matches!(
            db.handle(Request::RecordBlockNames(vec![row(2, "mossholm:stone")]))
                .await,
            Err(DbError::Sql(_))
        ));
        assert_eq!(
            db.handle(Request::BlockNames).await.unwrap(),
            Outcome::BlockNames(table)
        );
        db.close().await.unwrap();
    });
}

#[test]
fn id_zero_is_air_only() {
    let temp = TempDir::new("air");
    block_on(async {
        let db = open(&temp).await;
        assert!(matches!(
            db.handle(Request::RecordBlockNames(vec![row(0, "mossholm:stone")]))
                .await,
            Err(DbError::Sql(_))
        ));
        assert_eq!(
            db.handle(Request::BlockNames).await.unwrap(),
            Outcome::BlockNames(Vec::new())
        );
        db.close().await.unwrap();
    });
}

#[test]
fn meta_values_are_set_and_replaced() {
    let temp = TempDir::new("meta");
    let get = Request::GetMeta(MetaKey::ContentHash);
    let set = |value: &str| Request::SetMeta {
        key: MetaKey::ContentHash,
        value: value.to_owned(),
    };
    block_on(async {
        let db = open(&temp).await;
        assert_eq!(db.handle(get.clone()).await.unwrap(), Outcome::Meta(None));
        assert_eq!(db.handle(set("a")).await.unwrap(), Outcome::MetaSet);
        assert_eq!(db.handle(set("b")).await.unwrap(), Outcome::MetaSet);
        assert_eq!(
            db.handle(get.clone()).await.unwrap(),
            Outcome::Meta(Some("b".to_owned()))
        );
        assert_eq!(db.handle(Request::Flush).await.unwrap(), Outcome::Flushed);
        db.close().await.unwrap();
    });
}
