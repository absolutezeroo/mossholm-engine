//! Permission changes in a tick's transaction, on a real file: written with their audit rows,
//! replaced, cleared and revoked, a missing row halting the journal with nothing written, a
//! change citing a player created in the same tick, refused batches.

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;

use crate::database::Database;
use crate::permission::{PermissionActor, PermissionChange};
use crate::test_support::{TempDir, block_on, commit, open, try_commit};
use crate::{DbError, IdentityKey, NewPlayer, PlayerSnapshot, RealmId, TickBatch};

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn new_player(raw: u32) -> NewPlayer {
    NewPlayer {
        player: id(raw),
        identity: IdentityKey::dev_client(u64::from(raw)),
        snapshot: PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: SubBlockPos::new(0, 0, 0),
            yaw: 0,
            flying: false,
            noclip: false,
        },
    }
}

fn changes(permissions: Vec<PermissionChange>) -> TickBatch {
    TickBatch {
        permissions,
        ..TickBatch::default()
    }
}

fn set_role(target: u32, role: &str) -> PermissionChange {
    PermissionChange::SetRole {
        actor: PermissionActor::Player(id(1)),
        target: id(target),
        role: role.to_owned(),
    }
}

fn grant(target: u32, capability: &str, expires_ms: Option<i64>) -> PermissionChange {
    PermissionChange::Grant {
        actor: PermissionActor::Console,
        target: id(target),
        capability: capability.to_owned(),
        expires_ms,
    }
}

fn revoke(target: u32, capability: &str) -> PermissionChange {
    PermissionChange::Revoke {
        actor: PermissionActor::Player(id(1)),
        target: id(target),
        capability: capability.to_owned(),
    }
}

/// Players 1 and 2 exist.
async fn two_players(temp: &TempDir) -> Database {
    let db = open(temp).await;
    commit(
        &db,
        TickBatch {
            new_players: vec![new_player(1), new_player(2)],
            ..TickBatch::default()
        },
    )
    .await;
    db
}

async fn role_of(db: &Database, player: u32) -> Option<String> {
    sqlx::query_scalar::<_, String>("SELECT role FROM player_role WHERE player = ?1")
        .bind(i64::from(player))
        .fetch_optional(db.writer())
        .await
        .unwrap()
}

async fn grants_of(db: &Database, player: u32) -> Vec<(String, Option<i64>)> {
    sqlx::query_as::<_, (String, Option<i64>)>(
        "SELECT capability, expires_ms FROM player_capability WHERE player = ?1 \
         ORDER BY capability",
    )
    .bind(i64::from(player))
    .fetch_all(db.writer())
    .await
    .unwrap()
}

/// Every audit row: (actor kind, actor, target, action, subject), in order.
async fn audit(db: &Database) -> Vec<(String, Option<i64>, i64, String, String)> {
    sqlx::query_as::<_, (String, Option<i64>, i64, String, String)>(
        "SELECT actor_kind, actor, target, action, subject FROM permission_audit ORDER BY id",
    )
    .fetch_all(db.writer())
    .await
    .unwrap()
}

#[test]
fn changes_are_written_with_their_audit_rows() {
    let temp = TempDir::new("permissions-write");
    block_on(async {
        let db = two_players(&temp).await;
        commit(
            &db,
            changes(vec![
                set_role(2, "moderator"),
                grant(2, "mossholm.fly", Some(5_000)),
                grant(2, "mossholm.teleport", None),
            ]),
        )
        .await;
        assert_eq!(role_of(&db, 2).await.as_deref(), Some("moderator"));
        assert_eq!(
            grants_of(&db, 2).await,
            [
                ("mossholm.fly".to_owned(), Some(5_000)),
                ("mossholm.teleport".to_owned(), None)
            ]
        );
        // Replaced, not duplicated: a new role, a new end.
        commit(
            &db,
            changes(vec![set_role(2, "admin"), grant(2, "mossholm.fly", None)]),
        )
        .await;
        assert_eq!(role_of(&db, 2).await.as_deref(), Some("admin"));
        assert_eq!(
            grants_of(&db, 2).await[0],
            ("mossholm.fly".to_owned(), None)
        );
        // Cleared and revoked: the audit names what went.
        commit(
            &db,
            changes(vec![
                PermissionChange::ClearRole {
                    actor: PermissionActor::Console,
                    target: id(2),
                },
                revoke(2, "mossholm.teleport"),
            ]),
        )
        .await;
        assert_eq!(role_of(&db, 2).await, None);
        assert_eq!(grants_of(&db, 2).await.len(), 1);
        let p = |kind: &str| kind.to_owned();
        assert_eq!(
            audit(&db).await,
            [
                (p("player"), Some(1), 2, p("role_set"), p("moderator")),
                (
                    p("console"),
                    None,
                    2,
                    p("capability_granted"),
                    p("mossholm.fly")
                ),
                (
                    p("console"),
                    None,
                    2,
                    p("capability_granted"),
                    p("mossholm.teleport")
                ),
                (p("player"), Some(1), 2, p("role_set"), p("admin")),
                (
                    p("console"),
                    None,
                    2,
                    p("capability_granted"),
                    p("mossholm.fly")
                ),
                (p("console"), None, 2, p("role_cleared"), p("admin")),
                (
                    p("player"),
                    Some(1),
                    2,
                    p("capability_revoked"),
                    p("mossholm.teleport")
                ),
            ]
        );
        db.close().await.unwrap();
    });
}

/// A player created in a tick may get a role in the same tick: the change comes after its
/// row.
#[test]
fn a_change_may_cite_a_player_created_in_its_tick() {
    let temp = TempDir::new("permissions-new");
    block_on(async {
        let db = two_players(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![new_player(3)],
                permissions: vec![set_role(3, "moderator")],
                ..TickBatch::default()
            },
        )
        .await;
        assert_eq!(role_of(&db, 3).await.as_deref(), Some("moderator"));
        db.close().await.unwrap();
    });
}

/// Clearing a role nobody stored, or revoking a grant nobody holds, is a divergence: the whole
/// tick rolls back (its other changes and rows included) and the journal halts.
#[test]
fn a_missing_row_fails_the_tick_and_halts_the_journal() {
    for missing in [
        PermissionChange::ClearRole {
            actor: PermissionActor::Console,
            target: id(2),
        },
        revoke(2, "mossholm.fly"),
    ] {
        let temp = TempDir::new("permissions-missing");
        block_on(async {
            let db = two_players(&temp).await;
            let result = try_commit(
                &db,
                TickBatch {
                    new_players: vec![new_player(3)],
                    permissions: vec![set_role(1, "admin"), missing.clone()],
                    ..TickBatch::default()
                },
            )
            .await;
            assert!(
                matches!(result, Err(DbError::NotGranted { player, .. }) if player == id(2)),
                "{missing:?}: {result:?}"
            );
            assert_eq!(role_of(&db, 1).await, None, "nothing of the tick written");
            assert!(audit(&db).await.is_empty());
            let players: i64 = sqlx::query_scalar("SELECT count(*) FROM player")
                .fetch_one(db.writer())
                .await
                .unwrap();
            assert_eq!(players, 2);
            assert!(matches!(
                try_commit(&db, changes(vec![set_role(1, "admin")])).await,
                Err(DbError::JournalHalted)
            ));
            db.close().await.unwrap();
        });
    }
}

/// A change citing no player fails its tick on the foreign key.
#[test]
fn a_change_without_its_player_fails_the_tick() {
    let temp = TempDir::new("permissions-orphan");
    block_on(async {
        let db = two_players(&temp).await;
        assert!(
            try_commit(&db, changes(vec![set_role(9, "admin")]))
                .await
                .is_err()
        );
        assert_eq!(role_of(&db, 9).await, None);
        assert!(audit(&db).await.is_empty());
        assert!(matches!(
            try_commit(&db, changes(vec![set_role(1, "admin")])).await,
            Err(DbError::JournalHalted)
        ));
        db.close().await.unwrap();
    });
}

/// Names the tables could not store, and negative ends, are refused before anything is
/// written.
#[test]
fn a_batch_with_names_the_table_refuses_is_invalid() {
    for bad in [
        set_role(2, ""),
        set_role(2, "Admin"),
        set_role(2, &"a".repeat(33)),
        grant(2, "core fly", None),
        grant(2, "ab", None),
        grant(2, &"a".repeat(65), None),
        grant(2, "mossholm.fly", Some(-1)),
        revoke(2, "CORE.FLY"),
    ] {
        let temp = TempDir::new("permissions-invalid");
        block_on(async {
            let db = two_players(&temp).await;
            let result = try_commit(&db, changes(vec![bad.clone()])).await;
            assert!(
                matches!(result, Err(DbError::InvalidBatch(_))),
                "{bad:?}: {result:?}"
            );
            db.close().await.unwrap();
        });
    }
}

/// An actor that is no player fails its tick on the audit's foreign key: nothing written.
#[test]
fn a_change_by_no_player_fails_the_tick() {
    let temp = TempDir::new("permissions-actor");
    block_on(async {
        let db = two_players(&temp).await;
        let change = PermissionChange::SetRole {
            actor: PermissionActor::Player(id(99)),
            target: id(2),
            role: "admin".to_owned(),
        };
        assert!(try_commit(&db, changes(vec![change])).await.is_err());
        assert_eq!(role_of(&db, 2).await, None);
        assert!(audit(&db).await.is_empty());
        db.close().await.unwrap();
    });
}
