//! Worlds refused before anything is written.

use std::fs;

use game_voxel::BlockId;

use super::{
    EXTRAS, backups, content, database_bytes, key, removed, sql, store, world_with_extras,
};
use crate::opening::missing_content::marker::{RecordError, removed_text};
use crate::opening::missing_content::*;
use crate::test_support::TempDir;

#[test]
fn a_token_for_a_world_missing_nothing_is_refused_and_nothing_written() {
    let worlds = TempDir::new("missing", "nothing");
    let token = ConsentToken::parse("0123456789ab").unwrap();
    // A world never started: refused, nothing created.
    assert!(matches!(
        store(&worlds, &content(&EXTRAS), Some(&token)).unwrap_err(),
        MissingContentError::NothingMissing { .. }
    ));
    assert!(!worlds.0.join("default").join(DATABASE_FILE).exists());
    // A world missing nothing: refused, nothing written.
    world_with_extras(&worlds);
    let before = database_bytes(&worlds);
    let refused = store(&worlds, &content(&EXTRAS), Some(&token)).unwrap_err();
    assert!(matches!(
        refused,
        MissingContentError::NothingMissing { .. }
    ));
    assert!(
        refused
            .to_string()
            .contains("remove the --remove-missing-content option")
    );
    assert_eq!(database_bytes(&worlds), before);
    assert!(backups(&worlds).is_empty());
    // Without it, the world opens.
    let OpenedStore { world, closer } = store(&worlds, &content(&EXTRAS), None).unwrap();
    drop(world);
    closer.close().unwrap();
}

#[test]
fn a_damaged_marker_refuses_the_world() {
    for text in [
        "{",
        r#"{"format":0,"blocks":[[9,"a:b"]],"backup":"b","cursor":null,"skipped":0}"#,
        r#"{"format":1,"blocks":[],"backup":"b","cursor":null,"skipped":0}"#,
        r#"{"format":1,"blocks":[[0,"a:b"]],"backup":"b","cursor":null,"skipped":0}"#,
        r#"{"format":1,"blocks":[[9,"a:b"]],"backup":"b","cursor":null,"skipped":0,"x":1}"#,
    ] {
        assert!(
            matches!(parse_marker(text), Err(RecordError::Damaged(_))),
            "{text}"
        );
    }
    // A newer build's record is not called damaged.
    let newer = r#"{"format":2,"anything":true}"#;
    assert!(matches!(parse_marker(newer), Err(RecordError::Newer)));
    assert!(matches!(parse_removed(newer), Err(RecordError::Newer)));
    let good = Marker {
        format: MARKER_FORMAT,
        blocks: vec![(9, "a:b".to_owned())],
        backup: "b".to_owned(),
        cursor: Some(key(4).get()),
        skipped: 1,
    };
    assert_eq!(parse_marker(&marker_text(&good)).unwrap(), good);
    for bad in ["x", "[1]", r#"{"format":1,"removals":1,"ids":[0]}"#] {
        assert!(
            matches!(parse_removed(bad), Err(RecordError::Damaged(_))),
            "{bad}"
        );
    }
    let kept = removed(3, &[BlockId(4), BlockId(9)]);
    assert_eq!(parse_removed(&removed_text(&kept)).unwrap(), kept);
    assert_eq!(stamp("2026-12-19T15:30:07Z"), "20261219-153007");
    let temp = TempDir::new("missing", "names");
    fs::create_dir_all(temp.0.join("a")).unwrap();
    fs::create_dir_all(temp.0.join("a-2.tmp")).unwrap();
    assert_eq!(free_name(&temp.0, "a"), "a-3");
    assert_eq!(free_name(&temp.0, "b"), "b");
}

/// A world of a newer build is refused before anything is copied: a backup for an open that
/// fails anyway would be made again at every try (review of steps 6-7).
#[test]
fn a_world_of_a_newer_build_is_refused_before_its_backup() {
    let worlds = TempDir::new("missing", "newer");
    world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    sql(
        &worlds,
        &[
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, \
           execution_time) VALUES (99991231000000, 'a future migration', 1, x'00', 0)",
        ],
    );
    for _ in 0..2 {
        assert!(matches!(
            store(&worlds, &core, Some(&token)).unwrap_err(),
            MissingContentError::NewerSchema { .. }
        ));
    }
    assert!(backups(&worlds).is_empty(), "nothing copied");
}

/// The same of a world whose clock cannot be read (ADR 0052).
#[test]
fn a_world_with_an_unreadable_clock_is_refused_before_its_backup() {
    let worlds = TempDir::new("missing", "clock");
    world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    sql(
        &worlds,
        &[
            "INSERT INTO world_meta (key, value) VALUES ('world_clock', 'soon') \
           ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        ],
    );
    assert!(matches!(
        store(&worlds, &core, Some(&token)).unwrap_err(),
        MissingContentError::Probe {
            source: game_persistence::DbError::Corrupt { .. },
            ..
        }
    ));
    assert!(backups(&worlds).is_empty(), "nothing copied");
}
