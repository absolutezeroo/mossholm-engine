//! Players in a tick's transaction, on a real file: committed with the chunks, joins and saves
//! behind the session fence, refused batches, rollback with the chunks, and the `PlayerId`
//! floor at open.

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;

use super::next_player_after;
use crate::database::Database;
use crate::test_support::{
    TempDir, block_on, commit, edit, key, open_with_info, try_commit, uniform_checkpoint,
};
use crate::{
    Checkpoint, CooldownSave, DbError, DbSettings, GaugeSave, IdentityKey, JournalEdit, ModeSave,
    NewPlayer, PlayerJoin, PlayerSave, PlayerSession, PlayerSnapshot, RealmId, StatusSave,
    StoredCooldown, StoredGauge, StoredStatus, TickBatch,
};

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn session(raw: u32) -> PlayerSession {
    PlayerSession::new(raw).unwrap()
}

fn at(x: i32, flying: bool) -> PlayerSnapshot {
    PlayerSnapshot {
        realm: RealmId::MAIN,
        pos: SubBlockPos::new(x, 64 << 12, -x),
        yaw: 1_000,
        flying,
        noclip: false,
    }
}

fn new_player(raw: u32, client: u64) -> NewPlayer {
    NewPlayer {
        player: id(raw),
        identity: IdentityKey::dev_client(client),
        snapshot: at(0, false),
    }
}

/// The join of player `raw` whose session in the database is `from`.
fn join(raw: u32, from: u32) -> PlayerJoin {
    PlayerJoin::new(id(raw), session(from)).unwrap()
}

fn save(raw: u32, at_session: u32, snapshot: PlayerSnapshot) -> PlayerSave {
    PlayerSave {
        player: id(raw),
        session: session(at_session),
        snapshot,
    }
}

/// A chunk's first checkpoint and an edit, so a batch also writes chunk rows.
fn chunk_rows(x: i32) -> (Vec<JournalEdit>, Vec<Checkpoint>) {
    (
        vec![edit(key(x), 1, 7, 3)],
        vec![uniform_checkpoint(key(x), 1, 3)],
    )
}

async fn open(temp: &TempDir) -> (Database, Option<PlayerId>) {
    let (db, info) = open_with_info(temp).await;
    (db, info.next_player)
}

/// Moves the `AUTOINCREMENT` ledger of `player` to `seq`, as a hand edit would.
async fn set_player_sequence(db: &Database, seq: i64) {
    sqlx::query("UPDATE sqlite_sequence SET seq = ?1 WHERE name = 'player'")
        .bind(seq)
        .execute(db.writer())
        .await
        .unwrap();
}

/// `player_state` of `raw`: session, x, flying.
async fn state(db: &Database, raw: u32) -> Option<(i64, i64, i64)> {
    sqlx::query_as("SELECT session, x, flying FROM player_state WHERE player = ?1")
        .bind(i64::from(raw))
        .fetch_optional(db.writer())
        .await
        .unwrap()
}

async fn count(db: &Database, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(db.writer())
        .await
        .unwrap()
}

/// A new player is written with its identity and its state at session 1, in the same
/// transaction as the tick's chunk rows; a later tick joins it (session 2) and saves it.
#[test]
fn players_commit_with_the_chunks_of_their_tick() {
    let temp = TempDir::new("players-commit");
    block_on(async {
        let (db, next) = open(&temp).await;
        assert_eq!(next, Some(PlayerId::FIRST));
        let (edits, checkpoints) = chunk_rows(1);
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(1, 77)],
                edits,
                checkpoints,
                ..TickBatch::default()
            },
        )
        .await;
        assert_eq!(state(&db, 1).await, Some((1, 0, 0)));
        assert_eq!(count(&db, "SELECT count(*) FROM chunk").await, 1);
        let identity: (String, Vec<u8>, i64) =
            sqlx::query_as("SELECT provider, subject, player FROM player_identity")
                .fetch_one(db.writer())
                .await
                .unwrap();
        assert_eq!(
            identity,
            ("dev_client".to_owned(), 77_u64.to_be_bytes().to_vec(), 1)
        );

        commit(
            &db,
            TickBatch {
                joins: vec![join(1, 1)],
                player_saves: vec![save(1, 2, at(4_096, true))],
                ..TickBatch::default()
            },
        )
        .await;
        assert_eq!(state(&db, 1).await, Some((2, 4_096, 1)));
        db.close().await.unwrap();
        // The allocator's floor is past the player written.
        let (db, next) = open(&temp).await;
        assert_eq!(next, Some(id(2)));
        db.close().await.unwrap();
    });
}

/// A save of an older session (a session that ended, saving after a newer one started) fails
/// its tick: nothing of the tick is written, not its new player nor its chunk rows, and the
/// journal halts (later ticks are refused).
#[test]
fn a_stale_session_save_rolls_its_tick_back_and_halts() {
    let temp = TempDir::new("players-stale");
    block_on(async {
        let (db, _) = open(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(1, 1)],
                ..TickBatch::default()
            },
        )
        .await;
        commit(
            &db,
            TickBatch {
                joins: vec![join(1, 1)],
                ..TickBatch::default()
            },
        )
        .await;
        let (edits, checkpoints) = chunk_rows(2);
        let stale = try_commit(
            &db,
            TickBatch {
                new_players: vec![new_player(2, 2)],
                edits,
                checkpoints,
                player_saves: vec![save(1, 1, at(99, false))],
                ..TickBatch::default()
            },
        )
        .await;
        assert!(
            matches!(
                &stale,
                Err(DbError::StaleSession { player, session })
                    if *player == id(1) && *session == PlayerSession::FIRST
            ),
            "{stale:?}"
        );
        assert_eq!(
            state(&db, 1).await,
            Some((2, 0, 0)),
            "the old session wrote nothing"
        );
        assert_eq!(
            state(&db, 2).await,
            None,
            "the tick's new player rolled back"
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM chunk").await,
            0,
            "its chunks too"
        );
        let after = try_commit(
            &db,
            TickBatch {
                player_saves: vec![save(1, 2, at(5, false))],
                ..TickBatch::default()
            },
        )
        .await;
        assert!(matches!(after, Err(DbError::JournalHalted)), "{after:?}");
        db.close().await.unwrap();
    });
}

/// A join from a session the database does not hold, and a save of a player that does not
/// exist, fail like a stale save.
#[test]
fn a_join_or_a_save_without_its_row_fails() {
    for batch in [
        TickBatch {
            joins: vec![join(1, 3)],
            ..TickBatch::default()
        },
        TickBatch {
            player_saves: vec![save(9, 1, at(0, false))],
            ..TickBatch::default()
        },
    ] {
        let temp = TempDir::new("players-missing");
        block_on(async {
            let (db, _) = open(&temp).await;
            commit(
                &db,
                TickBatch {
                    new_players: vec![new_player(1, 1)],
                    ..TickBatch::default()
                },
            )
            .await;
            let result = try_commit(&db, batch.clone()).await;
            assert!(
                matches!(result, Err(DbError::StaleSession { .. })),
                "{result:?}"
            );
            db.close().await.unwrap();
        });
    }
}

/// A join moves to the next session, and there is none after the last `u32` session: a join
/// to any other session cannot be built.
#[test]
fn a_join_moves_to_the_next_session() {
    let joined = join(7, 41);
    assert_eq!(
        (joined.player(), joined.from(), joined.to()),
        (id(7), session(41), session(42))
    );
    assert_eq!(PlayerJoin::new(id(7), session(u32::MAX)), None);
}

/// What the server never sends is refused before anything is written: a player created or
/// joined twice in a tick, or saved twice; and an id the allocator already gave fails on the
/// key.
#[test]
fn batches_the_server_could_not_mean_are_refused() {
    for (batch, why) in [
        (
            TickBatch {
                new_players: vec![new_player(5, 5), new_player(5, 6)],
                ..TickBatch::default()
            },
            "created twice",
        ),
        (
            TickBatch {
                new_players: vec![new_player(1, 5)],
                joins: vec![join(1, 1)],
                ..TickBatch::default()
            },
            "created and joined",
        ),
        (
            TickBatch {
                player_saves: vec![save(1, 1, at(0, false)), save(1, 1, at(1, false))],
                ..TickBatch::default()
            },
            "saved twice",
        ),
        (
            TickBatch {
                new_players: vec![new_player(1, 5), new_player(2, 5)],
                ..TickBatch::default()
            },
            "two new players with one identity",
        ),
        (
            TickBatch {
                new_players: vec![new_player(1, 5)],
                player_saves: vec![save(1, 2, at(0, false))],
                ..TickBatch::default()
            },
            "a new player saved at another session than its first",
        ),
        (
            TickBatch {
                joins: vec![join(1, 1)],
                player_saves: vec![save(1, 1, at(0, false))],
                ..TickBatch::default()
            },
            "a joining player saved at its old session",
        ),
    ] {
        let temp = TempDir::new("players-invalid");
        block_on(async {
            let (db, _) = open(&temp).await;
            let result = try_commit(&db, batch).await;
            assert!(
                matches!(result, Err(DbError::InvalidBatch(_))),
                "{why}: {result:?}"
            );
            assert_eq!(count(&db, "SELECT count(*) FROM player").await, 0, "{why}");
            // A refused batch halts the journal too: the ticks after it assume it committed.
            let after = try_commit(
                &db,
                TickBatch {
                    new_players: vec![new_player(9, 9)],
                    ..TickBatch::default()
                },
            )
            .await;
            assert!(
                matches!(after, Err(DbError::JournalHalted)),
                "{why}: {after:?}"
            );
            db.close().await.unwrap();
        });
    }
    let temp = TempDir::new("players-taken");
    block_on(async {
        let (db, _) = open(&temp).await;
        let create = || TickBatch {
            new_players: vec![new_player(1, 1)],
            ..TickBatch::default()
        };
        commit(&db, create()).await;
        let mut again = create();
        again.new_players[0].identity = IdentityKey::dev_client(2);
        let taken = try_commit(&db, again).await;
        assert!(
            matches!(taken, Err(DbError::Sql(_))),
            "an id given twice: {taken:?}"
        );
        db.close().await.unwrap();
    });
}

/// The floor at open is past the largest id ever written, also when its rows were deleted by
/// hand (the `AUTOINCREMENT` ledger keeps it): an id is never given twice.
#[test]
fn the_player_id_floor_survives_a_row_deleted_by_hand() {
    let temp = TempDir::new("players-floor");
    block_on(async {
        let (db, _) = open(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(1, 1), new_player(7, 2)],
                ..TickBatch::default()
            },
        )
        .await;
        for sql in [
            "DELETE FROM player_state WHERE player = 7",
            "DELETE FROM player_identity WHERE player = 7",
            "DELETE FROM player WHERE id = 7",
        ] {
            sqlx::query(sql).execute(db.writer()).await.unwrap();
        }
        db.close().await.unwrap();
        let (db, next) = open(&temp).await;
        assert_eq!(next, Some(id(8)), "never 7 again");
        db.close().await.unwrap();
    });
}

/// A player created and saved in the same tick: its state row is written at session 1, then
/// the save lands on it.
#[test]
fn a_new_player_saved_in_its_first_tick_keeps_the_save() {
    let temp = TempDir::new("players-new-saved");
    block_on(async {
        let (db, _) = open(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(1, 1)],
                player_saves: vec![save(1, 1, at(123, true))],
                ..TickBatch::default()
            },
        )
        .await;
        assert_eq!(state(&db, 1).await, Some((1, 123, 1)));
        db.close().await.unwrap();
    });
}

/// The floor after the largest id ever written: the first id in a world without players, none
/// past `u32::MAX`, and a reason to refuse the file for a value no `u32` holds.
#[test]
fn the_player_id_floor_follows_the_largest_id() {
    assert_eq!(next_player_after(0), Ok(Some(PlayerId::FIRST)));
    assert_eq!(next_player_after(41), Ok(Some(id(42))));
    assert_eq!(next_player_after(i64::from(u32::MAX)), Ok(None));
    for damaged in [-1, i64::from(u32::MAX) + 1, i64::MIN, i64::MAX] {
        assert!(next_player_after(damaged).is_err(), "{damaged}");
    }
}

/// The floor at the ends of the id range: once `u32::MAX` was written there is no next id;
/// a ledger past `u32` is a damaged file, refused at open.
#[test]
fn the_player_id_floor_at_the_end_of_the_ids() {
    let temp = TempDir::new("players-ends");
    block_on(async {
        let (db, _) = open(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(1, 1)],
                ..TickBatch::default()
            },
        )
        .await;
        set_player_sequence(&db, i64::from(u32::MAX)).await;
        db.close().await.unwrap();
        let (db, next) = open(&temp).await;
        assert_eq!(next, None, "every id given");
        set_player_sequence(&db, i64::from(u32::MAX) + 1).await;
        db.close().await.unwrap();
        let reopened = Database::open(&temp.db(), &DbSettings::default()).await;
        assert!(
            matches!(reopened, Err(crate::OpenError::Corrupt { .. })),
            "{:?}",
            reopened.map(|_| ())
        );
    });
}

/// A LAN guest's identity is stored as a keyed hash of its device id, never the id
/// (the schema's "never a usable secret"): a copy of the world's database does not let anyone
/// pose as its guests. The same device always gives the same row, another device another.
#[test]
fn a_lan_device_is_stored_as_a_hash_never_its_id() {
    let device = [0x5a; 16];
    let key = IdentityKey::lan_device(device);
    assert_eq!(key, IdentityKey::lan_device(device));
    assert_ne!(key, IdentityKey::lan_device([0x5b; 16]));
    let temp = TempDir::new("players-lan-device");
    block_on(async {
        let (db, _) = open(&temp).await;
        let mut player = new_player(1, 0);
        player.identity = key;
        commit(
            &db,
            TickBatch {
                new_players: vec![player],
                ..TickBatch::default()
            },
        )
        .await;
        let (provider, subject): (String, Vec<u8>) =
            sqlx::query_as("SELECT provider, subject FROM player_identity")
                .fetch_one(db.writer())
                .await
                .unwrap();
        assert_eq!(provider, "lan_device");
        assert_eq!(subject.len(), 32);
        assert!(
            !subject.windows(16).any(|window| window == device),
            "the device id itself is never stored"
        );
        db.close().await.unwrap();
    });
}

/// The noclip mode is written by a new player's row and by a save, and read back
/// by a load, independently of flying.
#[test]
fn the_noclip_mode_is_saved_and_loaded() {
    let temp = TempDir::new("noclip_mode");
    block_on(async {
        let (db, _) = open(&temp).await;
        let noclipping = PlayerSnapshot {
            noclip: true,
            ..at(5, true)
        };
        let created = NewPlayer {
            snapshot: noclipping,
            ..new_player(1, 1)
        };
        commit(
            &db,
            TickBatch {
                new_players: vec![created],
                ..TickBatch::default()
            },
        )
        .await;
        let noclip = |db: &Database| {
            let db = db.writer().clone();
            async move {
                sqlx::query_scalar::<_, i64>("SELECT noclip FROM player_state WHERE player = 1")
                    .fetch_one(&db)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(noclip(&db).await, 1);
        commit(
            &db,
            TickBatch {
                player_saves: vec![save(1, 1, at(5, true))],
                ..TickBatch::default()
            },
        )
        .await;
        assert_eq!(noclip(&db).await, 0);
        commit(
            &db,
            TickBatch {
                player_saves: vec![save(1, 1, noclipping)],
                ..TickBatch::default()
            },
        )
        .await;
        assert_eq!(noclip(&db).await, 1);
        db.close().await.unwrap();
    });
}

fn gauges(raw: u32, at_session: u32, values: &[(&str, i32)]) -> GaugeSave {
    GaugeSave {
        player: id(raw),
        session: session(at_session),
        gauges: values
            .iter()
            .map(|&(gauge, value)| StoredGauge {
                gauge: gauge.to_owned(),
                value,
            })
            .collect(),
    }
}

async fn stored_gauges(db: &Database, raw: u32) -> Vec<(String, i64)> {
    sqlx::query_as("SELECT gauge, value FROM player_gauge WHERE player = ?1 ORDER BY gauge")
        .bind(i64::from(raw))
        .fetch_all(db.writer())
        .await
        .unwrap()
}

/// What a player has of its gauges is written in the tick it is saved in, even its first; a gauge a
/// later save does not name keeps its value (its pack may come back).
#[test]
fn gauges_are_saved_by_name_and_those_unnamed_stay() {
    let temp = TempDir::new("players-gauges");
    block_on(async {
        let (db, _) = open(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(1, 1)],
                gauge_saves: vec![gauges(1, 1, &[("a:life", 20_000), ("b:heat", -5)])],
                ..TickBatch::default()
            },
        )
        .await;
        commit(
            &db,
            TickBatch {
                joins: vec![join(1, 1)],
                gauge_saves: vec![gauges(1, 2, &[("a:life", 7_500)])],
                ..TickBatch::default()
            },
        )
        .await;
        let expected = [("a:life".to_owned(), 7_500), ("b:heat".to_owned(), -5)];
        assert_eq!(stored_gauges(&db, 1).await, expected);
        db.close().await.unwrap();
    });
}

/// An old session writes nothing, and its tick is rolled back like a stale player save's.
#[test]
fn the_gauges_of_a_stale_session_are_not_written() {
    let temp = TempDir::new("players-gauges-stale");
    block_on(async {
        let (db, _) = open(&temp).await;
        for batch in [
            TickBatch {
                new_players: vec![new_player(1, 1)],
                gauge_saves: vec![gauges(1, 1, &[("a:life", 9_000)])],
                ..TickBatch::default()
            },
            TickBatch {
                joins: vec![join(1, 1)],
                ..TickBatch::default()
            },
        ] {
            commit(&db, batch).await;
        }
        let stale = try_commit(
            &db,
            TickBatch {
                gauge_saves: vec![gauges(1, 1, &[("a:life", 20_000)])],
                ..TickBatch::default()
            },
        )
        .await;
        assert!(
            matches!(stale, Err(DbError::StaleSession { .. })),
            "{stale:?}"
        );
        let kept = [("a:life".to_owned(), 9_000)];
        assert_eq!(stored_gauges(&db, 1).await, kept);
        db.close().await.unwrap();
    });
}

#[test]
fn gauges_that_cannot_be_are_refused_before_anything_is_written() {
    let long = "a:".to_owned() + &"b".repeat(crate::MAX_GAUGE_NAME_LEN);
    let many: Vec<String> = (0..=crate::MAX_SAVED_GAUGES)
        .map(|number| format!("a:g{number}"))
        .collect();
    let many: Vec<(&str, i32)> = many.iter().map(|name| (name.as_str(), 0)).collect();
    block_on(async {
        for saves in [
            vec![gauges(1, 1, &[("a:Life", 0)])],
            vec![gauges(1, 1, &[("", 0)])],
            vec![gauges(1, 1, &[(&long, 0)])],
            vec![gauges(1, 1, &[("a:life", i32::MIN)])],
            vec![gauges(1, 1, &[("a:life", 1), ("a:life", 2)])],
            vec![gauges(1, 1, &many)],
            vec![gauges(1, 1, &[]), gauges(1, 1, &[])],
            // Not the session the tick gives it.
            vec![gauges(1, 2, &[("a:life", 1)])],
        ] {
            // A world of its own each time: a refusal halts the journal.
            let temp = TempDir::new("players-gauges-odd");
            let (db, _) = open(&temp).await;
            let refused = try_commit(
                &db,
                TickBatch {
                    new_players: vec![new_player(1, 1)],
                    gauge_saves: saves.clone(),
                    ..TickBatch::default()
                },
            )
            .await;
            assert!(
                matches!(refused, Err(DbError::InvalidBatch(_))),
                "{saves:?}: {refused:?}"
            );
            assert_eq!(count(&db, "SELECT count(*) FROM player").await, 0);
            db.close().await.unwrap();
        }
    });
}

/// Each thing kept of players is held to the same, and says which it is: a bug of the server is found by these words.
#[test]
fn what_is_saved_twice_or_in_another_session_is_named() {
    let batch = || TickBatch {
        new_players: vec![new_player(7, 1)],
        ..TickBatch::default()
    };
    let refused = |batch: TickBatch| match super::check(&batch) {
        Err(DbError::InvalidBatch(why)) => why,
        other => panic!("{other:?}"),
    };
    // In its session and twice, then in another: the first is enough.
    for at in [[1, 1], [2, 2]] {
        let many = [
            (
                "gauges",
                TickBatch {
                    gauge_saves: at.map(|at| gauges(7, at, &[])).into(),
                    ..batch()
                },
            ),
            (
                "statuses",
                TickBatch {
                    status_saves: at.map(|at| statuses(7, at, &[])).into(),
                    ..batch()
                },
            ),
            (
                "cooldowns",
                TickBatch {
                    cooldown_saves: at.map(|at| cooldowns(7, at, &[])).into(),
                    ..batch()
                },
            ),
        ];
        for (what, batch) in many {
            assert_eq!(
                refused(batch),
                format!(
                    "the {what} of player 7 are saved twice, in another session or as they cannot be"
                )
            );
        }
        let modes = TickBatch {
            mode_saves: at.map(|at| mode(7, at, None, "", &[])).into(),
            ..batch()
        };
        assert_eq!(
            refused(modes),
            "the mode of player 7 is saved twice, in another session or as it cannot be"
        );
    }
    // Once, and in the session that starts, all of it goes.
    let sound = TickBatch {
        gauge_saves: vec![gauges(7, 1, &[])],
        status_saves: vec![statuses(7, 1, &[])],
        cooldown_saves: vec![cooldowns(7, 1, &[])],
        mode_saves: vec![mode(7, 1, None, "", &[])],
        ..batch()
    };
    assert!(super::check(&sound).is_ok());
}

fn statuses(raw: u32, at_session: u32, held: &[(&str, u8, Option<u32>)]) -> StatusSave {
    StatusSave {
        player: id(raw),
        session: session(at_session),
        statuses: held
            .iter()
            .map(|&(status, times, left)| StoredStatus {
                status: status.to_owned(),
                times,
                left,
            })
            .collect(),
    }
}

async fn stored_statuses(db: &Database, raw: u32) -> Vec<(String, i64, Option<i64>)> {
    sqlx::query_as(
        "SELECT status, times, left_ticks FROM player_status WHERE player = ?1 ORDER BY status",
    )
    .bind(i64::from(raw))
    .fetch_all(db.writer())
    .await
    .unwrap()
}

/// A player's statuses are what its last save says, whole: one it no longer names is over. A save of a
/// stale session writes nothing, and takes nothing away.
#[test]
fn statuses_are_replaced_whole_by_the_session_that_holds_the_player() {
    let temp = TempDir::new("players-statuses");
    block_on(async {
        let (db, _) = open(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(1, 1)],
                status_saves: vec![statuses(
                    1,
                    1,
                    &[("a:slow", 2, Some(90)), ("b:wet", 1, None)],
                )],
                ..TickBatch::default()
            },
        )
        .await;
        let both = [
            ("a:slow".to_owned(), 2, Some(90)),
            ("b:wet".to_owned(), 1, None),
        ];
        assert_eq!(stored_statuses(&db, 1).await, both);
        commit(
            &db,
            TickBatch {
                joins: vec![join(1, 1)],
                status_saves: vec![statuses(1, 2, &[("b:wet", 1, None)])],
                ..TickBatch::default()
            },
        )
        .await;
        assert_eq!(stored_statuses(&db, 1).await, both[1..]);
        let stale = try_commit(
            &db,
            TickBatch {
                status_saves: vec![statuses(1, 1, &[])],
                ..TickBatch::default()
            },
        )
        .await;
        assert!(
            matches!(stale, Err(DbError::StaleSession { .. })),
            "{stale:?}"
        );
        assert_eq!(stored_statuses(&db, 1).await, both[1..]);
        db.close().await.unwrap();
    });
}

#[test]
fn statuses_that_cannot_be_are_refused_before_anything_is_written() {
    let long = "a:".to_owned() + &"b".repeat(crate::MAX_STATUS_NAME_LEN);
    let many: Vec<String> = (0..=crate::MAX_SAVED_STATUSES)
        .map(|number| format!("a:s{number}"))
        .collect();
    let many: Vec<_> = many.iter().map(|name| (name.as_str(), 1, None)).collect();
    block_on(async {
        for saves in [
            vec![statuses(1, 1, &[("a:Slow", 1, None)])],
            vec![statuses(1, 1, &[("", 1, None)])],
            vec![statuses(1, 1, &[(&long, 1, None)])],
            vec![statuses(1, 1, &[("a:slow", 0, None)])],
            vec![statuses(1, 1, &[("a:slow", 1, Some(0))])],
            vec![statuses(1, 1, &[("a:slow", 1, Some(u32::MAX))])],
            vec![statuses(1, 1, &[("a:slow", 1, None), ("a:slow", 2, None)])],
            vec![statuses(1, 1, &many)],
            vec![statuses(1, 1, &[]), statuses(1, 1, &[])],
            // Not the session the tick gives it.
            vec![statuses(1, 2, &[("a:slow", 1, None)])],
        ] {
            // A world of its own each time: a refusal halts the journal.
            let temp = TempDir::new("players-statuses-odd");
            let (db, _) = open(&temp).await;
            let refused = try_commit(
                &db,
                TickBatch {
                    new_players: vec![new_player(1, 1)],
                    status_saves: saves.clone(),
                    ..TickBatch::default()
                },
            )
            .await;
            assert!(
                matches!(refused, Err(DbError::InvalidBatch(_))),
                "{saves:?}: {refused:?}"
            );
            db.close().await.unwrap();
        }
    });
}

fn cooldowns(raw: u32, at_session: u32, held: &[(&str, u32, u32)]) -> CooldownSave {
    CooldownSave {
        player: id(raw),
        session: session(at_session),
        cooldowns: held
            .iter()
            .map(|&(name, left, lasts)| StoredCooldown {
                name: name.to_owned(),
                left,
                lasts,
            })
            .collect(),
    }
}

/// As the statuses: whole, and by the session that holds the player alone.
#[test]
fn cooldowns_are_replaced_whole_by_the_session_that_holds_the_player() {
    let temp = TempDir::new("players-cooldowns");
    block_on(async {
        let (db, _) = open(&temp).await;
        let first = cooldowns(1, 1, &[("a:horn", 90, 600), ("b:rod", 5, 5)]);
        let created = TickBatch {
            new_players: vec![new_player(1, 1)],
            cooldown_saves: vec![first],
            ..TickBatch::default()
        };
        commit(&db, created).await;
        let next = TickBatch {
            joins: vec![join(1, 1)],
            cooldown_saves: vec![cooldowns(1, 2, &[("b:rod", 3, 5)])],
            ..TickBatch::default()
        };
        commit(&db, next).await;
        let stale = TickBatch {
            cooldown_saves: vec![cooldowns(1, 1, &[])],
            ..TickBatch::default()
        };
        let stale = try_commit(&db, stale).await;
        assert!(
            matches!(stale, Err(DbError::StaleSession { .. })),
            "{stale:?}"
        );
        let held: Vec<(String, i64, i64)> =
            sqlx::query_as("SELECT name, left_ticks, lasts_ticks FROM player_cooldown")
                .fetch_all(db.writer())
                .await
                .unwrap();
        assert_eq!(held, [("b:rod".to_owned(), 3, 5)]);
        db.close().await.unwrap();
    });
}

#[test]
fn cooldowns_that_cannot_be_are_refused_before_anything_is_written() {
    let long = "a:".to_owned() + &"b".repeat(crate::MAX_COOLDOWN_NAME_LEN);
    let many: Vec<String> = (0..=crate::MAX_SAVED_COOLDOWNS)
        .map(|number| format!("a:c{number}"))
        .collect();
    let many: Vec<_> = many.iter().map(|name| (name.as_str(), 1, 1)).collect();
    block_on(async {
        for saves in [
            vec![cooldowns(1, 1, &[("a:Horn", 1, 1)])],
            vec![cooldowns(1, 1, &[(&long, 1, 1)])],
            vec![cooldowns(1, 1, &[("a:horn", 0, 1)])],
            vec![cooldowns(1, 1, &[("a:horn", 2, 1)])],
            vec![cooldowns(1, 1, &[("a:horn", 1, u32::MAX)])],
            vec![cooldowns(1, 1, &[("a:horn", 1, 1), ("a:horn", 2, 2)])],
            vec![cooldowns(1, 1, &many)],
            vec![cooldowns(1, 1, &[]), cooldowns(1, 1, &[])],
            // Not the session the tick gives it.
            vec![cooldowns(1, 2, &[("a:horn", 1, 1)])],
        ] {
            // A world of its own each time: a refusal halts the journal.
            let temp = TempDir::new("players-cooldowns-odd");
            let (db, _) = open(&temp).await;
            let batch = TickBatch {
                new_players: vec![new_player(1, 1)],
                cooldown_saves: saves.clone(),
                ..TickBatch::default()
            };
            let refused = try_commit(&db, batch).await;
            assert!(
                matches!(refused, Err(DbError::InvalidBatch(_))),
                "{saves:?}: {refused:?}"
            );
            assert_eq!(count(&db, "SELECT count(*) FROM player").await, 0);
            db.close().await.unwrap();
        }
    });
}

fn mode(
    raw: u32,
    at_session: u32,
    mode: Option<&str>,
    holds: &str,
    aside: &[(u8, &str)],
) -> ModeSave {
    ModeSave {
        player: id(raw),
        session: session(at_session),
        mode: mode.map(str::to_owned),
        holds: holds.to_owned(),
        aside: (aside.iter())
            .map(|&(number, name)| (std::num::NonZeroU8::new(number).unwrap(), name.to_owned()))
            .collect(),
    }
}

/// As the cooldowns: whole, and by the session that holds the player alone.
#[test]
fn a_mode_is_replaced_whole_by_the_session_that_holds_the_player() {
    let temp = TempDir::new("players-modes");
    block_on(async {
        let (db, _) = open(&temp).await;
        let created = TickBatch {
            new_players: vec![new_player(1, 1)],
            mode_saves: vec![mode(
                1,
                1,
                Some("a:free"),
                "a:set",
                &[(1, ""), (2, "b:set")],
            )],
            ..TickBatch::default()
        };
        commit(&db, created).await;
        // A number goes to another set, and a name to another number, in one save.
        let next = TickBatch {
            joins: vec![join(1, 1)],
            mode_saves: vec![mode(1, 2, None, "", &[(1, "b:set"), (3, "a:set")])],
            ..TickBatch::default()
        };
        commit(&db, next).await;
        let stale = TickBatch {
            mode_saves: vec![mode(1, 1, None, "", &[])],
            ..TickBatch::default()
        };
        let stale = try_commit(&db, stale).await;
        assert!(
            matches!(stale, Err(DbError::StaleSession { .. })),
            "{stale:?}"
        );
        let held: (Option<String>, String) =
            sqlx::query_as("SELECT mode, holds FROM player_mode WHERE player = 1")
                .fetch_one(db.writer())
                .await
                .unwrap();
        assert_eq!(held, (None, String::new()));
        let aside: Vec<(i64, String)> =
            sqlx::query_as("SELECT number, name FROM player_inventory ORDER BY number")
                .fetch_all(db.writer())
                .await
                .unwrap();
        assert_eq!(aside, [(1, "b:set".to_owned()), (3, "a:set".to_owned())]);
        db.close().await.unwrap();
    });
}

#[test]
fn a_mode_that_cannot_be_is_refused_before_anything_is_written() {
    let long = "a:".to_owned() + &"b".repeat(crate::MAX_MODE_NAME_LEN);
    let names: Vec<String> = (0..=crate::MAX_ASIDE_SETS)
        .map(|number| format!("a:s{number}"))
        .collect();
    let many: Vec<(u8, &str)> = (1..).zip(names.iter().map(String::as_str)).collect();
    block_on(async {
        for saves in [
            vec![mode(1, 1, Some(""), "", &[])],
            vec![mode(1, 1, Some("a:Free"), "", &[])],
            vec![mode(1, 1, Some(&long), "", &[])],
            vec![mode(1, 1, None, "a set", &[])],
            vec![mode(1, 1, None, &long, &[])],
            // What it holds is not aside too, and each number and name is there once.
            vec![mode(1, 1, None, "a:set", &[(1, "a:set")])],
            vec![mode(1, 1, None, "", &[(1, "a:set"), (1, "b:set")])],
            vec![mode(1, 1, None, "", &[(1, "a:set"), (2, "a:set")])],
            vec![mode(1, 1, None, "", &many)],
            vec![mode(1, 1, None, "", &[]), mode(1, 1, None, "", &[])],
            // Not the session the tick gives it.
            vec![mode(1, 2, None, "", &[])],
        ] {
            // A world of its own each time: a refusal halts the journal.
            let temp = TempDir::new("players-modes-odd");
            let (db, _) = open(&temp).await;
            let batch = TickBatch {
                new_players: vec![new_player(1, 1)],
                mode_saves: saves.clone(),
                ..TickBatch::default()
            };
            let refused = try_commit(&db, batch).await;
            assert!(
                matches!(refused, Err(DbError::InvalidBatch(_))),
                "{saves:?}: {refused:?}"
            );
            assert_eq!(count(&db, "SELECT count(*) FROM player").await, 0);
            db.close().await.unwrap();
        }
    });
}
