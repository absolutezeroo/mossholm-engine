//! Permission changes in a tick's transaction (step D5-5b, ADR 0031): the batch's changes
//! checked before anything is written, then each written with its `permission_audit` row, in
//! the batch's order, after the tick's player rows (a change cites its player). A change that
//! expects a row (clearing a role, revoking a grant) fails without it: the ECS and the database
//! diverged, so the tick rolls back and the journal halts, never a silent repair.

use sqlx::{Sqlite, Transaction};

use crate::permission::{PermissionActor, PermissionChange, valid_capability, valid_role};
use crate::{DbError, TickBatch};

#[cfg(test)]
mod tests;

/// What the server promises about a batch's permission changes: names it could store, ends
/// that are times.
pub(super) fn check(batch: &TickBatch) -> Result<(), DbError> {
    for change in &batch.permissions {
        let target = change.target().get();
        let refused = |what: String| Err(DbError::InvalidBatch(format!("player {target}: {what}")));
        match change {
            PermissionChange::SetRole { role, .. } if !valid_role(role) => {
                return refused(format!("role {role:?} cannot be stored"));
            }
            PermissionChange::Grant { capability, .. }
            | PermissionChange::Revoke { capability, .. }
                if !valid_capability(capability) =>
            {
                return refused(format!("capability {capability:?} cannot be stored"));
            }
            PermissionChange::Grant {
                expires_ms: Some(end),
                ..
            } if *end < 0 => {
                return refused(format!("grant ending at {end}"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Writes the batch's changes, in order, each with its audit row.
pub(super) async fn write(
    tx: &mut Transaction<'static, Sqlite>,
    changes: &[PermissionChange],
    now_ms: i64,
) -> Result<(), DbError> {
    for change in changes {
        let target = i64::from(change.target().get());
        let (action, subject) = match change {
            PermissionChange::SetRole { role, .. } => {
                sqlx::query(
                    "INSERT INTO player_role (player, role, granted_ms) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (player) DO UPDATE \
                     SET role = excluded.role, granted_ms = excluded.granted_ms",
                )
                .bind(target)
                .bind(role.as_str())
                .bind(now_ms)
                .execute(&mut **tx)
                .await?;
                ("role_set", role.clone())
            }
            PermissionChange::ClearRole { .. } => {
                let cleared = sqlx::query_scalar::<_, String>(
                    "DELETE FROM player_role WHERE player = ?1 RETURNING role",
                )
                .bind(target)
                .fetch_optional(&mut **tx)
                .await?;
                let Some(role) = cleared else {
                    return Err(DbError::NotGranted {
                        player: change.target(),
                        what: "a stored role".to_owned(),
                    });
                };
                ("role_cleared", role)
            }
            PermissionChange::Grant {
                capability,
                expires_ms,
                ..
            } => {
                sqlx::query(
                    "INSERT INTO player_capability (player, capability, granted_ms, expires_ms) \
                     VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT (player, capability) DO UPDATE \
                     SET granted_ms = excluded.granted_ms, expires_ms = excluded.expires_ms",
                )
                .bind(target)
                .bind(capability.as_str())
                .bind(now_ms)
                .bind(*expires_ms)
                .execute(&mut **tx)
                .await?;
                ("capability_granted", capability.clone())
            }
            PermissionChange::Revoke { capability, .. } => {
                let deleted = sqlx::query(
                    "DELETE FROM player_capability WHERE player = ?1 AND capability = ?2",
                )
                .bind(target)
                .bind(capability.as_str())
                .execute(&mut **tx)
                .await?;
                if deleted.rows_affected() != 1 {
                    return Err(DbError::NotGranted {
                        player: change.target(),
                        what: format!("the capability {capability}"),
                    });
                }
                ("capability_revoked", capability.clone())
            }
        };
        let (actor_kind, actor) = match change.actor() {
            PermissionActor::Player(player) => ("player", Some(i64::from(player.get()))),
            PermissionActor::Console => ("console", None),
        };
        sqlx::query(
            "INSERT INTO permission_audit (at_ms, actor_kind, actor, target, action, subject) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(now_ms)
        .bind(actor_kind)
        .bind(actor)
        .bind(target)
        .bind(action)
        .bind(subject)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
