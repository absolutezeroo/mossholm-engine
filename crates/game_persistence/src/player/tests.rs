//! Player types, their decoding and the `player` / `player_identity` / `player_state` schema
//! on a real file.

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;
use proptest::prelude::*;

use super::{
    IdentityKey, IdentityProvider, MAX_SUBJECT_LEN, PlayerSession, PlayerSnapshot,
    player_id_from_db,
};
use crate::database::{Database, MIGRATOR};
use crate::test_support::{TempDir, Value, block_on, execute, open};
use crate::{DbError, RealmId};

/// The version of the migration before the players' (`20261210180000_chunks`), read from the
/// embedded migrations.
fn before_players() -> i64 {
    let players = MIGRATOR
        .iter()
        .find(|migration| migration.description == "players")
        .unwrap()
        .version;
    MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .filter(|&version| version < players)
        .max()
        .unwrap()
}

fn is_corrupt<T: std::fmt::Debug>(result: Result<T, DbError>) -> bool {
    matches!(result, Err(DbError::Corrupt { .. }))
}

#[test]
fn sessions_decode_only_from_u32_above_zero() {
    assert_eq!(
        PlayerSession::from_db("player_state", 1).unwrap(),
        PlayerSession::FIRST
    );
    assert_eq!(
        PlayerSession::from_db("player_state", i64::from(u32::MAX))
            .unwrap()
            .get(),
        u32::MAX
    );
    for raw in [0, -1, i64::from(u32::MAX) + 1] {
        assert!(
            is_corrupt(PlayerSession::from_db("player_state", raw)),
            "{raw}"
        );
    }
}

#[test]
fn player_ids_decode_only_from_u32_above_zero() {
    assert_eq!(player_id_from_db("player", 1).unwrap(), PlayerId::FIRST);
    assert_eq!(
        player_id_from_db("player", i64::from(u32::MAX)).unwrap(),
        PlayerId::new(u32::MAX).unwrap()
    );
    for raw in [0, -1, i64::from(u32::MAX) + 1, i64::MIN] {
        assert!(is_corrupt(player_id_from_db("player", raw)), "{raw}");
    }
}

#[test]
fn providers_round_trip_and_unknown_ones_are_corrupt() {
    for provider in IdentityProvider::ALL {
        assert_eq!(
            IdentityProvider::from_db("player_identity", provider.as_db()).unwrap(),
            provider
        );
    }
    for raw in ["", "Local_host", "local_host ", "admin"] {
        assert!(
            is_corrupt(IdentityProvider::from_db("player_identity", raw)),
            "{raw:?}"
        );
    }
}

#[test]
fn identity_keys_follow_the_columns_rules() {
    let host = IdentityKey::local_host();
    assert_eq!(host.provider(), IdentityProvider::LocalHost);
    assert!(host.subject().is_empty());
    let dev = IdentityKey::dev_client(0x0102_0304_0506_0708);
    assert_eq!(dev.subject(), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(
        IdentityKey::from_db("t", "dev_client", dev.subject().to_vec()).unwrap(),
        dev
    );
    assert_eq!(
        IdentityKey::from_db("t", "local_host", Vec::new()).unwrap(),
        host
    );
    assert!(
        IdentityKey::from_db("t", "account", vec![7; MAX_SUBJECT_LEN]).is_ok(),
        "a reserved provider read back from a newer build's row"
    );
    for (provider, subject, why) in [
        ("local_host", vec![1], "a host with a subject"),
        ("dev_client", Vec::new(), "a client without a subject"),
        (
            "dev_client",
            vec![1; MAX_SUBJECT_LEN + 1],
            "a subject too long",
        ),
        ("nobody", vec![1], "an unknown provider"),
    ] {
        assert!(
            is_corrupt(IdentityKey::from_db("t", provider, subject)),
            "{why}"
        );
    }
}

#[test]
fn snapshots_out_of_their_types_are_corrupt() {
    let ok = PlayerSnapshot::from_db("t", 0, (-5, 6, 7), 65_535, (1, 1)).unwrap();
    assert_eq!(
        ok,
        PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: SubBlockPos::new(-5, 6, 7),
            yaw: u16::MAX,
            flying: true,
            noclip: true,
        }
    );
    let big = i64::from(i32::MAX) + 1;
    for (pos, yaw, modes, why) in [
        ((big, 0, 0), 0, (0, 0), "x past i32"),
        ((0, i64::from(i32::MIN) - 1, 0), 0, (0, 0), "y under i32"),
        ((0, 0, big), 0, (0, 0), "z past i32"),
        ((0, 0, 0), 65_536, (0, 0), "yaw past u16"),
        ((0, 0, 0), -1, (0, 0), "negative yaw"),
        ((0, 0, 0), 0, (2, 0), "flying neither 0 nor 1"),
        ((0, 0, 0), 0, (0, -1), "noclip neither 0 nor 1"),
    ] {
        assert!(
            is_corrupt(PlayerSnapshot::from_db("t", 0, pos, yaw, modes)),
            "{why}"
        );
    }
    for realm in [-1, i64::from(RealmId::MOST) + 1, i64::MAX] {
        let read = PlayerSnapshot::from_db("t", realm, (0, 0, 0), 0, (0, 0));
        assert!(is_corrupt(read), "realm {realm}");
    }
}

proptest! {
    /// Any snapshot written as its columns reads back as itself.
    #[test]
    fn a_snapshot_round_trips_through_its_columns(
        x in any::<i32>(), y in any::<i32>(), z in any::<i32>(),
        yaw in any::<u16>(), flying in any::<bool>(), noclip in any::<bool>(),
        realm in 0..=RealmId::MOST,
    ) {
        let snapshot = PlayerSnapshot {
            realm: RealmId::new(realm).unwrap(),
            pos: SubBlockPos::new(x, y, z),
            yaw,
            flying,
            noclip,
        };
        let back = PlayerSnapshot::from_db(
            "player_state",
            i64::from(realm),
            (i64::from(x), i64::from(y), i64::from(z)),
            i64::from(yaw),
            (i64::from(flying), i64::from(noclip)),
        );
        prop_assert_eq!(back.unwrap(), snapshot);
    }
}

const PLAYER: &str = "INSERT INTO player (id, created_ms) VALUES (?1, ?2)";
const IDENTITY: &str =
    "INSERT INTO player_identity (provider, subject, player, created_ms) VALUES (?1, ?2, ?3, ?4)";
const STATE: &str = "INSERT INTO player_state \
     (player, session, x, y, z, yaw, flying, login_ms, saved_ms) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";

fn state(player: i64, session: i64, xyz: [i64; 3], yaw: i64, flying: i64) -> Vec<Value> {
    state_at(player, session, xyz, yaw, flying, [10, 10])
}

/// `state` with its `login_ms` and `saved_ms`.
fn state_at(
    player: i64,
    session: i64,
    xyz: [i64; 3],
    yaw: i64,
    flying: i64,
    [login, saved]: [i64; 2],
) -> Vec<Value> {
    use Value::Int;
    vec![
        Int(player),
        Int(session),
        Int(xyz[0]),
        Int(xyz[1]),
        Int(xyz[2]),
        Int(yaw),
        Int(flying),
        Int(login),
        Int(saved),
    ]
}

#[test]
fn the_schema_refuses_player_rows_the_code_would_never_write() {
    use Value::{Blob, Int, Text};
    let temp = TempDir::new("player-schema");
    block_on(async {
        let db = open(&temp).await;
        // A valid player, a host identity, a client identity and its state.
        assert_eq!(execute(&db, PLAYER, vec![Int(1), Int(0)]).await.unwrap(), 1);
        let ok = execute(
            &db,
            IDENTITY,
            vec![Text("local_host"), Blob(Vec::new()), Int(1), Int(0)],
        );
        assert_eq!(ok.await.unwrap(), 1);
        let ok = execute(
            &db,
            IDENTITY,
            vec![Text("dev_client"), Blob(vec![0; 8]), Int(1), Int(0)],
        );
        assert_eq!(ok.await.unwrap(), 1);
        let extremes = [i64::from(i32::MIN), i64::from(i32::MAX), 0];
        assert_eq!(
            execute(&db, STATE, state(1, 1, extremes, 65_535, 1))
                .await
                .unwrap(),
            1
        );

        for (values, why) in [
            (vec![Int(0), Int(0)], "id 0"),
            (vec![Int(1 << 32), Int(0)], "id past u32"),
            (vec![Int(2), Int(-1)], "negative created_ms"),
            (vec![Int(1), Int(0)], "duplicate id"),
        ] {
            assert!(execute(&db, PLAYER, values).await.is_err(), "player: {why}");
        }
        for (values, why) in [
            (
                vec![Text("admin"), Blob(vec![1]), Int(1), Int(0)],
                "unknown provider",
            ),
            (
                vec![Text("local_host"), Blob(vec![1]), Int(1), Int(0)],
                "a host with a subject",
            ),
            (
                vec![Text("dev_client"), Blob(Vec::new()), Int(1), Int(0)],
                "a client without a subject",
            ),
            (
                vec![Text("dev_client"), Blob(vec![1; 65]), Int(1), Int(0)],
                "a subject past 64 bytes",
            ),
            (
                vec![Text("dev_client"), Blob(vec![2; 8]), Int(99), Int(0)],
                "an identity of no player",
            ),
            (
                vec![Text("dev_client"), Blob(vec![0; 8]), Int(1), Int(0)],
                "a duplicate identity",
            ),
            (
                vec![Text("dev_client"), Blob(vec![3; 8]), Int(1), Int(-1)],
                "negative created_ms",
            ),
        ] {
            assert!(
                execute(&db, IDENTITY, values).await.is_err(),
                "identity: {why}"
            );
        }
        assert_eq!(execute(&db, PLAYER, vec![Int(2), Int(0)]).await.unwrap(), 1);
        let past = i64::from(i32::MAX) + 1;
        for (values, why) in [
            (state(99, 1, [0; 3], 0, 0), "a state of no player"),
            (state(1, 1, [0; 3], 0, 0), "a second state of one player"),
            (state(2, 0, [0; 3], 0, 0), "session 0"),
            (state(2, 1, [past, 0, 0], 0, 0), "x past i32"),
            (state(2, 1, [0, -past - 1, 0], 0, 0), "y under i32"),
            (state(2, 1, [0, 0, past], 0, 0), "z past i32"),
            (state(2, 1, [0; 3], 65_536, 0), "yaw past u16"),
            (state(2, 1, [0; 3], -1, 0), "negative yaw"),
            (state(2, 1, [0; 3], 0, 2), "flying neither 0 nor 1"),
            (state_at(2, 1, [0; 3], 0, 0, [-1, 0]), "negative login_ms"),
            (state_at(2, 1, [0; 3], 0, 0, [0, -1]), "negative saved_ms"),
        ] {
            assert!(execute(&db, STATE, values).await.is_err(), "state: {why}");
        }
        // The noclip column: 0 by default, 0 or 1 only.
        let noclip = "UPDATE player_state SET noclip = ?2 WHERE player = ?1";
        assert!(execute(&db, noclip, vec![Int(1), Int(2)]).await.is_err());
        assert!(execute(&db, noclip, vec![Int(1), Int(-1)]).await.is_err());
        assert_eq!(execute(&db, noclip, vec![Int(1), Int(1)]).await.unwrap(), 1);
        // A player with children cannot be deleted (ids are never deleted).
        assert!(
            execute(&db, "DELETE FROM player WHERE id = ?1", vec![Int(1)])
                .await
                .is_err()
        );
        db.close().await.unwrap();
    });
}

/// `AUTOINCREMENT` keeps the largest id ever written in `sqlite_sequence`, even once its row
/// is deleted (by hand: the code never deletes): the floor the allocator reads at open
/// (`max(MAX(id), sqlite_sequence.seq) + 1`) never gives an id twice.
#[test]
fn the_ledger_never_gives_an_id_twice() {
    use Value::Int;
    let temp = TempDir::new("player-ledger");
    block_on(async {
        let db = open(&temp).await;
        let sequence = || async {
            sqlx::query_scalar::<_, i64>("SELECT seq FROM sqlite_sequence WHERE name = 'player'")
                .fetch_optional(db.writer())
                .await
                .unwrap()
        };
        assert_eq!(sequence().await, None);
        assert_eq!(execute(&db, PLAYER, vec![Int(5), Int(0)]).await.unwrap(), 1);
        assert_eq!(sequence().await, Some(5));
        execute(&db, "DELETE FROM player WHERE id = 5", Vec::new())
            .await
            .unwrap();
        let top: Option<i64> = sqlx::query_scalar("SELECT max(id) FROM player")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!((top, sequence().await), (None, Some(5)), "the ledger stays");
        execute(
            &db,
            "INSERT INTO player (created_ms) VALUES (0)",
            Vec::new(),
        )
        .await
        .unwrap();
        let id: i64 = sqlx::query_scalar("SELECT max(id) FROM player")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(id, 6, "never 5 again");
        db.close().await.unwrap();
    });
}

/// The players' tables and index.
async fn player_tables(db: &Database) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT name FROM sqlite_master WHERE type IN ('table', 'index') \
         AND name LIKE 'player%' ORDER BY name",
    )
    .fetch_all(db.writer())
    .await
    .unwrap()
}

/// The players' migration goes down (children first, its `sqlite_sequence` row gone) and up
/// again on a file that has players.
#[test]
fn the_players_migration_goes_down_and_up_again() {
    use Value::Int;
    let temp = TempDir::new("player-migration");
    block_on(async {
        let db = open(&temp).await;
        // The permissions' tables cite players: undone with them.
        let all = [
            "player",
            "player_capability",
            "player_cooldown",
            "player_gauge",
            "player_identity",
            "player_identity_by_player",
            "player_inventory",
            "player_mode",
            "player_role",
            "player_state",
            "player_status",
            "player_way",
        ];
        assert_eq!(player_tables(&db).await, all);
        execute(&db, PLAYER, vec![Int(3), Int(0)]).await.unwrap();
        execute(&db, STATE, state(3, 1, [0; 3], 0, 0))
            .await
            .unwrap();
        // An identity too: the down migration must drop it before its player.
        let identity = vec![
            Value::Text("dev_client"),
            Value::Blob(vec![3; 8]),
            Int(3),
            Int(0),
        ];
        execute(&db, IDENTITY, identity).await.unwrap();
        MIGRATOR.undo(db.writer(), before_players()).await.unwrap();
        assert!(player_tables(&db).await.is_empty());
        let sequences: i64 =
            sqlx::query_scalar("SELECT count(*) FROM sqlite_sequence WHERE name = 'player'")
                .fetch_one(db.writer())
                .await
                .unwrap();
        assert_eq!(sequences, 0);
        MIGRATOR.run(db.writer()).await.unwrap();
        assert_eq!(player_tables(&db).await, all);
        db.close().await.unwrap();
    });
}

/// A key's `Debug` names its provider, never its subject.
#[test]
fn an_identity_key_never_shows_its_subject() {
    let key = IdentityKey::dev_client(0x00C0_FFEE);
    let shown = format!("{key:?}");
    assert!(shown.contains("DevClient"), "{shown}");
    assert!(shown.contains("subject_len: 8"), "{shown}");
    assert!(!shown.contains("192") && !shown.contains("255"), "{shown}");
}
