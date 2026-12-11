//! Players in a tick's transaction, on a real file: committed with the chunks, joins and saves
//! behind the session fence, refused batches, rollback with the chunks, and the `PlayerId`
//! floor at open.

use game_protocol::{ChunkPayload, PlayerId};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, LocalPos, SubBlockPos};

use crate::database::Database;
use crate::database::tests::{TempDir, block_on};
use crate::{
    Checkpoint, ChunkBlob, ChunkKey, DbError, DbSettings, IdentityKey, JournalEdit, NewPlayer,
    Outcome, PlayerJoin, PlayerSave, PlayerSession, PlayerSnapshot, Request, TickBatch,
};

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn session(raw: u32) -> PlayerSession {
    PlayerSession::new(raw).unwrap()
}

fn at(x: i32, flying: bool) -> PlayerSnapshot {
    PlayerSnapshot {
        pos: SubBlockPos::new(x, 64 << 12, -x),
        yaw: 1_000,
        flying,
    }
}

fn new_player(raw: u32, client: u64) -> NewPlayer {
    NewPlayer {
        id: id(raw),
        identity: IdentityKey::dev_client(client),
        snapshot: at(0, false),
    }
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
    let chunk = ChunkKey::of(ChunkPos::new(x, 0, 0)).unwrap();
    let edits = vec![JournalEdit {
        chunk,
        revision: ChunkRevision(1),
        local: LocalPos::from_index(7).unwrap(),
        block: BlockId(3),
    }];
    let checkpoints = vec![Checkpoint {
        chunk,
        revision: ChunkRevision(1),
        blob: ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(3))).unwrap(),
    }];
    (edits, checkpoints)
}

async fn open(temp: &TempDir) -> (Database, Option<PlayerId>) {
    let (db, info) = Database::open(&temp.db(), &DbSettings::default())
        .await
        .unwrap();
    (db, info.next_player)
}

async fn commit(db: &Database, batch: TickBatch) -> Result<Outcome, DbError> {
    db.handle(Request::CommitTick(batch)).await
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
        .await
        .unwrap();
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
                joins: vec![PlayerJoin {
                    player: id(1),
                    from: PlayerSession::FIRST,
                    to: session(2),
                }],
                player_saves: vec![save(1, 2, at(4_096, true))],
                ..TickBatch::default()
            },
        )
        .await
        .unwrap();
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
        .await
        .unwrap();
        commit(
            &db,
            TickBatch {
                joins: vec![PlayerJoin {
                    player: id(1),
                    from: PlayerSession::FIRST,
                    to: session(2),
                }],
                ..TickBatch::default()
            },
        )
        .await
        .unwrap();
        let (edits, checkpoints) = chunk_rows(2);
        let stale = commit(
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
                stale,
                Err(DbError::StaleSession {
                    player: 1,
                    session: 1
                })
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
        let after = commit(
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
            joins: vec![PlayerJoin {
                player: id(1),
                from: session(3),
                to: session(4),
            }],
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
            .await
            .unwrap();
            let result = commit(&db, batch.clone()).await;
            assert!(
                matches!(result, Err(DbError::StaleSession { .. })),
                "{result:?}"
            );
            db.close().await.unwrap();
        });
    }
}

/// What the server never sends is refused before anything is written: a player created or
/// joined twice in a tick, saved twice, or joining to another session than the next one; and
/// an id the allocator already gave fails on the key.
#[test]
fn batches_the_server_could_not_mean_are_refused() {
    let join = |from, to| PlayerJoin {
        player: id(1),
        from: session(from),
        to: session(to),
    };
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
                joins: vec![join(1, 2)],
                ..TickBatch::default()
            },
            "created and joined",
        ),
        (
            TickBatch {
                joins: vec![join(1, 3)],
                ..TickBatch::default()
            },
            "a session skipped",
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
                joins: vec![join(1, 2)],
                player_saves: vec![save(1, 1, at(0, false))],
                ..TickBatch::default()
            },
            "a joining player saved at its old session",
        ),
    ] {
        let temp = TempDir::new("players-invalid");
        block_on(async {
            let (db, _) = open(&temp).await;
            let result = commit(&db, batch).await;
            assert!(
                matches!(result, Err(DbError::InvalidBatch(_))),
                "{why}: {result:?}"
            );
            assert_eq!(count(&db, "SELECT count(*) FROM player").await, 0, "{why}");
            // A refused batch halts the journal too: the ticks after it assume it committed.
            let after = commit(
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
        commit(&db, create()).await.unwrap();
        let mut again = create();
        again.new_players[0].identity = IdentityKey::dev_client(2);
        let taken = commit(&db, again).await;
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
        .await
        .unwrap();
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
        .await
        .unwrap();
        assert_eq!(state(&db, 1).await, Some((1, 123, 1)));
        db.close().await.unwrap();
    });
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
        .await
        .unwrap();
        let set = |seq: i64| {
            sqlx::query("UPDATE sqlite_sequence SET seq = ?1 WHERE name = 'player'")
                .bind(seq)
                .execute(db.writer())
        };
        set(i64::from(u32::MAX)).await.unwrap();
        db.close().await.unwrap();
        let (db, next) = open(&temp).await;
        assert_eq!(next, None, "every id given");
        sqlx::query("UPDATE sqlite_sequence SET seq = ?1 WHERE name = 'player'")
            .bind(i64::from(u32::MAX) + 1)
            .execute(db.writer())
            .await
            .unwrap();
        db.close().await.unwrap();
        let reopened = Database::open(&temp.db(), &DbSettings::default()).await;
        assert!(
            matches!(reopened, Err(crate::OpenError::Corrupt { .. })),
            "{:?}",
            reopened.map(|_| ())
        );
    });
}
