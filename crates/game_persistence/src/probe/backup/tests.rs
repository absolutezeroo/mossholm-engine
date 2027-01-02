//! Backups on real files: what they hold, where they go, what is refused, stale folders, the
//! retry helper.

use std::cell::Cell;
use std::fs;

use game_protocol::PlayerId;
use game_voxel::{BlockId, ChunkStorage, LocalPos, SubBlockPos, chunk::ColumnMask};

use super::*;
use crate::database::{MIGRATOR, common_options};
use crate::kill_harness::{ChildEnd, child_parameters, park_at, run_and_kill};
use crate::probe::tests::{closed_world, files};
use crate::test_support::{TempDir, block_on, checkpoint, edit, key, open_world, row};
use crate::{
    DbSettings, IdentityKey, MetaKey, NewPlayer, Outcome, PermissionActor, PermissionChange,
    PlayerSnapshot, RealmId, Request, SkyRow, SkyWrite, TickBatch,
};

/// A closed world with two saved chunks, one with two journal rows past its checkpoint.
fn world_with_chunks(temp: &TempDir) {
    closed_world(temp);
    let mut world = open_world(temp, DbSettings::default());
    let mut stone = ChunkStorage::default();
    stone.set(LocalPos::from_index(5).unwrap(), BlockId(1));
    let batch = TickBatch {
        checkpoints: vec![checkpoint(key(0), 1, &stone), checkpoint(key(1), 4, &stone)],
        ..TickBatch::default()
    };
    assert!(matches!(
        world.client.call_blocking(Request::CommitTick(batch)),
        Ok(Outcome::TickCommitted(_))
    ));
    let batch = TickBatch {
        edits: vec![edit(key(0), 2, 7, 2), edit(key(0), 3, 8, 2)],
        ..TickBatch::default()
    };
    assert!(matches!(
        world.client.call_blocking(Request::CommitTick(batch)),
        Ok(Outcome::TickCommitted(_))
    ));
    world.writer.shutdown().unwrap();
}

fn manifest(counts: &BackupCounts) -> Vec<(String, Vec<u8>)> {
    vec![("backup.ron".to_owned(), format!("{counts:?}").into_bytes())]
}

#[test]
fn a_backup_holds_the_world_and_its_files_and_leaves_the_world_as_it_was() {
    let temp = TempDir::new("backup-holds");
    world_with_chunks(&temp);
    let before = files(&temp);
    let world_bytes = fs::read(temp.db()).unwrap();
    let backups = temp.0.join("backups");
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    let backup = probe
        .back_up(&backups, "20261219-120000-missing-content", manifest)
        .unwrap();
    probe.close().unwrap();
    assert_eq!(
        backup.folder,
        backups.join("20261219-120000-missing-content")
    );
    assert_eq!(
        ["block_names", "chunk", "chunk_edits", "world_meta"]
            .map(|table| backup.counts.rows[table]),
        [3, 2, 2, 1]
    );
    assert!(backup.counts.schema_version > 0);
    // Only the finished folder, holding the database and the manifest.
    let mut names: Vec<_> = fs::read_dir(&backup.folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["backup.ron", BACKUP_DATABASE]);
    assert_eq!(
        fs::read_dir(&backups).unwrap().count(),
        1,
        "no .tmp folder left"
    );
    assert_eq!(
        fs::read_to_string(backup.folder.join("backup.ron")).unwrap(),
        format!("{:?}", backup.counts)
    );
    // The copy reads as the world: names and meta.
    let mut copy = WorldProbe::open(&backup.folder.join(BACKUP_DATABASE))
        .unwrap()
        .unwrap();
    assert_eq!(copy.block_names().unwrap()[2], row(2, "gone:ore"));
    assert_eq!(
        copy.meta(MetaKey::ContentHash).unwrap().as_deref(),
        Some("h1")
    );
    copy.close().unwrap();
    // The world: same files (the backups folder aside), same bytes.
    let mut after = files(&temp);
    after.retain(|name| name != "backups");
    assert_eq!(after, before);
    assert_eq!(fs::read(temp.db()).unwrap(), world_bytes);
}

/// A world open in this process (its writer running, its WAL in use): the backup holds every
/// commit, the WAL's included.
#[test]
fn an_open_world_is_backed_up_with_its_wal() {
    let temp = TempDir::new("backup-open");
    let mut world = open_world(&temp, DbSettings::default());
    world
        .client
        .record_block_names_blocking(vec![row(0, "mossholm:air"), row(1, "mod:lamp")])
        .unwrap();
    let backups = temp.0.join("backups");
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    let backup = probe.back_up(&backups, "open", |_| Vec::new()).unwrap();
    drop(probe);
    world.writer.shutdown().unwrap();
    assert_eq!(backup.counts.rows["block_names"], 2);
}

/// Every table of the schema is compared. Failed before: only the block names, the
/// chunks and their journal were, so a copy without its players, their rights or `world_meta`
/// passed for a whole one.
#[test]
fn a_copy_that_lost_rows_of_any_table_is_told_from_the_world() {
    let temp = TempDir::new("backup-tables");
    world_with_chunks(&temp);
    let id = PlayerId::new(1).unwrap();
    let mut world = open_world(&temp, DbSettings::default());
    let roof = SkyRow {
        columns: ColumnMask::FULL,
        generated: ColumnMask::EMPTY,
    };
    let batch = TickBatch {
        new_players: vec![NewPlayer {
            player: id,
            identity: IdentityKey::dev_client(1),
            snapshot: PlayerSnapshot {
                realm: RealmId::MAIN,
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
                noclip: false,
            },
        }],
        permissions: vec![
            PermissionChange::SetRole {
                actor: PermissionActor::Console,
                target: id,
                role: "admin".to_owned(),
            },
            PermissionChange::Grant {
                actor: PermissionActor::Console,
                target: id,
                capability: "mossholm.fly".to_owned(),
                expires_ms: None,
            },
        ],
        sky: vec![SkyWrite {
            chunk: key(0),
            row: Some(roof),
        }],
        ..TickBatch::default()
    };
    assert!(matches!(
        world.client.call_blocking(Request::CommitTick(batch)),
        Ok(Outcome::TickCommitted(_))
    ));
    world.writer.shutdown().unwrap();
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    let backup = probe
        .back_up(&temp.0.join("backups"), "whole", |_| Vec::new())
        .unwrap();
    let copy = backup.folder.join(BACKUP_DATABASE);

    block_on(async {
        let mut connection =
            SqliteConnection::connect_with(&common_options(&copy, &DbSettings::default()))
                .await
                .unwrap();
        let tables = sqlx::query_scalar::<_, String>(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name <> '_sqlx_migrations' AND name NOT LIKE 'sqlite_stat%' ORDER BY name",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        assert_eq!(
            tables,
            COUNTED_TABLES.map(|(table, _)| table),
            "a table a backup is not compared on"
        );
        connection.close().await.unwrap();

        let mut whole = verify(&copy).await.unwrap();
        assert_eq!(whole, backup.counts);
        for lost in [
            "DELETE FROM world_meta",
            "DELETE FROM chunk_sky",
            "DELETE FROM permission_audit",
            "DELETE FROM player_capability",
            "DELETE FROM player_role",
            "DELETE FROM player_state",
            "DELETE FROM player_identity",
            "DELETE FROM player",
        ] {
            let options = common_options(&copy, &DbSettings::default());
            let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
            sqlx::query(lost).execute(&mut connection).await.unwrap();
            connection.close().await.unwrap();
            let left = verify(&copy).await.unwrap();
            assert_ne!(left, whole, "{lost}");
            whole = left;
        }
    });
}

/// A world of an older schema is backed up as it is, without the tables it does not have yet.
#[test]
fn a_world_of_the_first_schema_is_backed_up_with_the_tables_it_has() {
    let temp = TempDir::new("backup-old-schema");
    let first = MIGRATOR.iter().map(|m| m.version).min().unwrap();
    block_on(async {
        let options = common_options(&temp.db(), &DbSettings::default()).create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        MIGRATOR.run_to(first, &mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    let backup = probe
        .back_up(&temp.0.join("backups"), "old", |_| Vec::new())
        .unwrap();
    assert_eq!(
        backup.counts,
        BackupCounts {
            rows: BTreeMap::from([("block_names", 0), ("world_meta", 0)]),
            schema_version: first,
        }
    );
}

/// The path is bound, never formatted into the SQL: a quote and non-ASCII letters are fine.
#[test]
fn a_backup_folder_may_hold_a_quote_and_accents() {
    let temp = TempDir::new("backup-quote");
    closed_world(&temp);
    let backups = temp.0.join("l'été des sauvegardes");
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    let backup = probe.back_up(&backups, "quoted", |_| Vec::new()).unwrap();
    assert!(backup.folder.join(BACKUP_DATABASE).is_file());
}

#[test]
fn a_taken_name_a_bad_name_or_a_bad_file_is_refused_and_leaves_nothing() {
    let temp = TempDir::new("backup-refused");
    closed_world(&temp);
    let backups = temp.0.join("backups");
    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    for bad in ["", "a.tmp", "a/b", "..", "été"] {
        assert!(
            matches!(
                probe.back_up(&backups, bad, |_| Vec::new()),
                Err(BackupError::BadName(_))
            ),
            "{bad:?}"
        );
    }
    fs::create_dir_all(backups.join("taken")).unwrap();
    fs::create_dir_all(backups.join("pending.tmp")).unwrap();
    assert!(matches!(
        probe.back_up(&backups, "taken", |_| Vec::new()),
        Err(BackupError::Exists(_))
    ));
    assert!(matches!(
        probe.back_up(&backups, "pending", |_| Vec::new()),
        Err(BackupError::Exists(_))
    ));
    for file in [BACKUP_DATABASE, "../escape", "sub/file"] {
        let refused = probe.back_up(&backups, "files", |_| vec![(file.to_owned(), Vec::new())]);
        assert!(
            matches!(refused, Err(BackupError::Unverified { .. })),
            "{file:?}"
        );
        assert!(!backups.join("files").exists() && !backups.join("files.tmp").exists());
    }
    assert!(!temp.0.join("escape").exists());
}

/// A crash mid-backup leaves a `.tmp` folder: removed on sight, and the next backup is made.
#[test]
fn a_stale_backup_folder_is_removed_and_the_next_backup_made() {
    let temp = TempDir::new("backup-stale");
    closed_world(&temp);
    let backups = temp.0.join("backups");
    // What a crash leaves: a partial database and its journal.
    let stale = backups.join("crashed.tmp");
    fs::create_dir_all(&stale).unwrap();
    fs::write(stale.join(BACKUP_DATABASE), b"partial").unwrap();
    fs::write(stale.join("world.sqlite-journal"), b"journal").unwrap();
    // Not ours: a .tmp folder holding a folder, and a finished backup.
    fs::create_dir_all(backups.join("foreign.tmp").join("inside")).unwrap();
    fs::create_dir_all(backups.join("done")).unwrap();
    // The unrenamed backup a removal under way names: kept.
    fs::create_dir_all(backups.join("kept.tmp")).unwrap();
    fs::write(backups.join("kept.tmp").join(BACKUP_DATABASE), b"whole").unwrap();
    assert_eq!(
        remove_stale_backups(&backups, &["kept"]).unwrap(),
        std::slice::from_ref(&stale)
    );
    assert!(!stale.exists());
    assert!(backups.join("foreign.tmp").exists() && backups.join("done").exists());
    assert!(backups.join("kept.tmp").join(BACKUP_DATABASE).is_file());
    assert!(
        remove_stale_backups(&temp.0.join("none"), &[])
            .unwrap()
            .is_empty()
    );

    let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
    probe.back_up(&backups, "crashed", |_| Vec::new()).unwrap();
    assert!(backups.join("crashed").join(BACKUP_DATABASE).is_file());
}

/// The child: backs up the world of a folder, parked at the asked kill point.
#[test]
#[ignore = "the child process of the backup's kill test, started by it"]
fn backing_up_child() {
    let Some(parameters) = child_parameters() else {
        return;
    };
    let (point, folder) = parameters.split_once(' ').unwrap();
    assert!(park_at(point.to_owned(), 1));
    let folder = Path::new(folder);
    let mut probe = WorldProbe::open(&folder.join("world.sqlite"))
        .unwrap()
        .unwrap();
    probe
        .back_up(&folder.join("backups"), "killed", manifest)
        .unwrap();
}

/// A program killed during a backup leaves the world as it was, and either a `.tmp` folder the
/// next start removes or a whole backup: never a part under a finished backup's name.
#[test]
fn a_kill_during_a_backup_leaves_a_whole_one_or_a_stale_folder() {
    for point in [
        failpoints::BACKUP_COPIED,
        failpoints::BACKUP_WRITTEN,
        failpoints::BACKUP_RENAMED,
    ] {
        let temp = TempDir::new(&format!("backup-kill-{point}"));
        world_with_chunks(&temp);
        let world_bytes = fs::read(temp.db()).unwrap();
        let end = run_and_kill(
            "probe::backup::tests::backing_up_child",
            &format!("{point} {}", temp.0.display()),
        );
        assert_eq!(end.unwrap(), ChildEnd::Killed, "{point}");
        assert_eq!(fs::read(temp.db()).unwrap(), world_bytes, "{point}");

        let backups = temp.0.join("backups");
        let whole = backups.join("killed");
        let stale = backups.join("killed.tmp");
        let renamed = point == failpoints::BACKUP_RENAMED;
        assert_eq!((whole.exists(), stale.exists()), (renamed, !renamed));
        let removed = remove_stale_backups(&backups, &[]).unwrap();
        assert_eq!(removed.contains(&stale), !renamed, "{point}");

        // The world is backed up afterwards, and what the kill left whole holds the same.
        let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
        let next = probe.back_up(&backups, "next", manifest).unwrap();
        assert_eq!(next.counts.rows["chunk_edits"], 2, "{point}");
        if renamed {
            let copy = block_on(verify(&whole.join(BACKUP_DATABASE))).unwrap();
            assert_eq!(copy, next.counts);
            assert!(whole.join("backup.ron").is_file());
        } else {
            probe.back_up(&backups, "killed", manifest).unwrap();
        }
    }
}

#[test]
fn a_refusal_windows_may_lift_is_retried_and_a_lasting_one_is_not() {
    let calls = Cell::new(0);
    let flaky = retry_refused(|| {
        calls.set(calls.get() + 1);
        if calls.get() < 3 {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        } else {
            Ok(7)
        }
    });
    assert_eq!((flaky.unwrap(), calls.get()), (7, 3));

    calls.set(0);
    let missing: io::Result<()> = retry_refused(|| {
        calls.set(calls.get() + 1);
        Err(io::Error::from(io::ErrorKind::NotFound))
    });
    assert!(missing.is_err());
    assert_eq!(calls.get(), 1);

    calls.set(0);
    let lasting: io::Result<()> = retry_refused(|| {
        calls.set(calls.get() + 1);
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    });
    assert!(lasting.is_err());
    assert_eq!(calls.get(), RETRIES);
}
