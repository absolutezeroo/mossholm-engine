//! Backups on real files: what they hold, where they go, what is refused, stale folders, the
//! retry helper.

use std::cell::Cell;
use std::fs;

use game_voxel::{BlockId, ChunkStorage, LocalPos};

use super::*;
use crate::probe::tests::{closed_world, files};
use crate::test_support::{TempDir, checkpoint, edit, key, open_world, row};
use crate::{DbSettings, MetaKey, Outcome, Request, TickBatch};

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
        (
            backup.counts.block_names,
            backup.counts.chunks,
            backup.counts.chunk_edits
        ),
        (3, 2, 2)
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
    assert_eq!(backup.counts.block_names, 2);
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

#[test]
fn a_refusal_windows_may_lift_is_retried_and_a_lasting_one_is_not() {
    let calls = Cell::new(0);
    let flaky = retry(|| {
        calls.set(calls.get() + 1);
        if calls.get() < 3 {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        } else {
            Ok(7)
        }
    });
    assert_eq!((flaky.unwrap(), calls.get()), (7, 3));

    calls.set(0);
    let missing: io::Result<()> = retry(|| {
        calls.set(calls.get() + 1);
        Err(io::Error::from(io::ErrorKind::NotFound))
    });
    assert!(missing.is_err());
    assert_eq!(calls.get(), 1);

    calls.set(0);
    let lasting: io::Result<()> = retry(|| {
        calls.set(calls.get() + 1);
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    });
    assert!(lasting.is_err());
    assert_eq!(calls.get(), RETRIES);
}
