//! The names the permission tables store, the decoders of what is read back, and the schema's
//! own checks on a real file (the code is not the only guard).

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;

use super::*;
use crate::test_support::{TempDir, Value, block_on, commit, execute, open};
use crate::{IdentityKey, NewPlayer, PlayerSnapshot, RealmId, TickBatch};

#[test]
fn role_and_capability_names() {
    let long_role = "a".repeat(MAX_ROLE_LEN);
    for role in ["player", "admin", "mod_2", "a", long_role.as_str()] {
        assert!(valid_role(role), "{role}");
    }
    let too_long_role = "a".repeat(MAX_ROLE_LEN + 1);
    for role in ["", "Admin", "mod-2", "a.b", "é", too_long_role.as_str()] {
        assert!(!valid_role(role), "{role}");
    }
    let long = "a".repeat(MAX_CAPABILITY_LEN);
    for name in ["mossholm.fly", "mymod.warp.use", "a.b", long.as_str()] {
        assert!(valid_capability(name), "{name}");
    }
    let too_long = "a".repeat(MAX_CAPABILITY_LEN + 1);
    for name in ["ab", "Core.fly", "core fly", "core-fly", too_long.as_str()] {
        assert!(!valid_capability(name), "{name}");
    }
}

#[test]
fn the_decoders_refuse_what_the_server_never_writes() {
    assert_eq!(role_from_db("admin".to_owned()).unwrap(), "admin");
    assert!(matches!(
        role_from_db("Admin".to_owned()),
        Err(DbError::Corrupt { .. })
    ));
    assert_eq!(
        capability_from_db("mossholm.fly".to_owned(), Some(5)).unwrap(),
        StoredCapability {
            name: "mossholm.fly".to_owned(),
            expires_ms: Some(5),
        }
    );
    assert!(capability_from_db("core fly".to_owned(), None).is_err());
    assert!(capability_from_db("mossholm.fly".to_owned(), Some(-1)).is_err());
}

/// One byte past the audit's subject.
const SUBJECT_65: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The schema refuses on its own what the code would never write.
#[test]
fn the_schema_checks_its_rows() {
    let temp = TempDir::new("permission-schema");
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                new_players: vec![NewPlayer {
                    player: PlayerId::new(1).unwrap(),
                    identity: IdentityKey::local_host(),
                    snapshot: PlayerSnapshot {
                        realm: RealmId::MAIN,
                        pos: SubBlockPos::new(0, 0, 0),
                        yaw: 0,
                        flying: false,
                        noclip: false,
                    },
                }],
                ..TickBatch::default()
            },
        )
        .await;
        let role = "INSERT INTO player_role VALUES (?1, ?2, ?3)";
        let grant = "INSERT INTO player_capability VALUES (?1, ?2, ?3, ?4)";
        let audit = "INSERT INTO permission_audit                      (at_ms, actor_kind, actor, target, action, subject)                      VALUES (0, ?1, ?2, ?3, ?4, ?5)";
        let refused: Vec<(&'static str, Vec<Value>)> = vec![
            (
                role,
                vec![Value::Int(1), Value::Text("Admin"), Value::Int(0)],
            ),
            (role, vec![Value::Int(1), Value::Text(""), Value::Int(0)]),
            (
                role,
                vec![Value::Int(1), Value::Text("admin"), Value::Int(-1)],
            ),
            (
                role,
                vec![Value::Int(2), Value::Text("admin"), Value::Int(0)],
            ),
            // A NUL or a non-ASCII byte: length() and GLOB alone would let them pass.
            (
                role,
                vec![Value::Int(1), Value::Text("admin\0Xx"), Value::Int(0)],
            ),
            (
                role,
                vec![Value::Int(1), Value::Text("adm\u{e9}n"), Value::Int(0)],
            ),
            (
                grant,
                vec![
                    Value::Int(1),
                    Value::Text("mossholm.fly\0X"),
                    Value::Int(0),
                    Value::Null,
                ],
            ),
            (
                audit,
                vec![
                    Value::Text("console"),
                    Value::Null,
                    Value::Int(1),
                    Value::Text("role_set"),
                    Value::Text(SUBJECT_65),
                ],
            ),
            (
                grant,
                vec![
                    Value::Int(1),
                    Value::Text("core fly"),
                    Value::Int(0),
                    Value::Null,
                ],
            ),
            (
                grant,
                vec![Value::Int(1), Value::Text("ab"), Value::Int(0), Value::Null],
            ),
            (
                grant,
                vec![
                    Value::Int(1),
                    Value::Text("mossholm.fly"),
                    Value::Int(0),
                    Value::Int(-5),
                ],
            ),
            (
                grant,
                vec![
                    Value::Int(2),
                    Value::Text("mossholm.fly"),
                    Value::Int(0),
                    Value::Null,
                ],
            ),
            (
                audit,
                vec![
                    Value::Text("player"),
                    Value::Null,
                    Value::Int(1),
                    Value::Text("role_set"),
                    Value::Text("admin"),
                ],
            ),
            (
                audit,
                vec![
                    Value::Text("console"),
                    Value::Int(1),
                    Value::Int(1),
                    Value::Text("role_set"),
                    Value::Text("admin"),
                ],
            ),
            (
                audit,
                vec![
                    Value::Text("console"),
                    Value::Null,
                    Value::Int(1),
                    Value::Text("promoted"),
                    Value::Text("admin"),
                ],
            ),
            (
                audit,
                vec![
                    Value::Text("god"),
                    Value::Null,
                    Value::Int(1),
                    Value::Text("role_set"),
                    Value::Text("admin"),
                ],
            ),
            (
                audit,
                vec![
                    Value::Text("console"),
                    Value::Null,
                    Value::Int(2),
                    Value::Text("role_set"),
                    Value::Text("admin"),
                ],
            ),
            (
                audit,
                vec![
                    Value::Text("console"),
                    Value::Null,
                    Value::Int(1),
                    Value::Text("role_set"),
                    Value::Text(""),
                ],
            ),
        ];
        for (sql, values) in refused {
            let shown = format!("{sql} {values:?}");
            assert!(execute(&db, sql, values).await.is_err(), "{shown}");
        }
        execute(
            &db,
            role,
            vec![Value::Int(1), Value::Text("admin"), Value::Int(0)],
        )
        .await
        .unwrap();
        execute(
            &db,
            grant,
            vec![
                Value::Int(1),
                Value::Text("mossholm.fly"),
                Value::Int(0),
                Value::Null,
            ],
        )
        .await
        .unwrap();
        execute(
            &db,
            audit,
            vec![
                Value::Text("console"),
                Value::Null,
                Value::Int(1),
                Value::Text("role_set"),
                Value::Text("admin"),
            ],
        )
        .await
        .unwrap();
        db.close().await.unwrap();
    });
}

/// The permissions' tables and indexes.
async fn permission_tables(db: &crate::database::Database) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT name FROM sqlite_master WHERE type IN ('table', 'index') \
         AND (name LIKE 'permission%' OR name IN ('player_role', 'player_capability')) \
         ORDER BY name",
    )
    .fetch_all(db.writer())
    .await
    .unwrap()
}

/// The permissions' migration goes down (children first) and up again on a file holding
/// grants and audit rows, and leaves the players' tables alone.
#[test]
fn the_permissions_migration_goes_down_and_up_again() {
    use crate::database::MIGRATOR;
    let temp = TempDir::new("permission-migration");
    block_on(async {
        let db = open(&temp).await;
        let all = [
            "permission_audit",
            "permission_audit_by_actor",
            "permission_audit_by_target",
            "player_capability",
            "player_role",
        ];
        assert_eq!(permission_tables(&db).await, all);
        commit(
            &db,
            TickBatch {
                new_players: vec![NewPlayer {
                    player: PlayerId::new(1).unwrap(),
                    identity: IdentityKey::local_host(),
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
                        target: PlayerId::new(1).unwrap(),
                        role: "admin".to_owned(),
                    },
                    PermissionChange::Grant {
                        actor: PermissionActor::Player(PlayerId::new(1).unwrap()),
                        target: PlayerId::new(1).unwrap(),
                        capability: "mossholm.fly".to_owned(),
                        expires_ms: None,
                    },
                ],
                ..TickBatch::default()
            },
        )
        .await;
        let permissions = MIGRATOR
            .iter()
            .find(|migration| migration.description == "permissions")
            .unwrap()
            .version;
        let before = MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .filter(|&version| version < permissions)
            .max()
            .unwrap();
        MIGRATOR.undo(db.writer(), before).await.unwrap();
        assert!(permission_tables(&db).await.is_empty());
        let players: i64 = sqlx::query_scalar("SELECT count(*) FROM player")
            .fetch_one(db.writer())
            .await
            .unwrap();
        assert_eq!(players, 1, "the players stay");
        MIGRATOR.run(db.writer()).await.unwrap();
        assert_eq!(permission_tables(&db).await, all);
        db.close().await.unwrap();
    });
}
