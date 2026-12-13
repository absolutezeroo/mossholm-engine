//! Roles and capability grants stored for a player (ADR 0031, step D5-5b): only what differs
//! from the server's default role (`player_role`, `player_capability`), every change audited
//! (`permission_audit`), written in the tick's transaction ([`PermissionChange`] in
//! [`TickBatch`](crate::TickBatch)) so a player's grants are confirmed like its other rows
//! (INV-28), and read back with the player ([`StoredGrants`]). The owner (a world's host, a
//! dedicated server's console) is never stored. Names are the server's: a role id or a
//! capability name no longer defined stays inert, the server decides.

use game_protocol::PlayerId;

use crate::DbError;

#[cfg(test)]
mod tests;

/// Longest role id stored (`player_role.role`).
pub const MAX_ROLE_LEN: usize = 32;
/// Longest capability name stored (`player_capability.capability`).
pub const MAX_CAPABILITY_LEN: usize = 64;

/// Who made a change: a player, or the owner's console (a dedicated server's operator).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PermissionActor {
    Player(PlayerId),
    Console,
}

/// One change of a player's stored grants, written with its audit row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PermissionChange {
    /// `target`'s role becomes `role` (its row written or replaced).
    SetRole {
        actor: PermissionActor,
        target: PlayerId,
        role: String,
    },
    /// `target` is on the default role again: its row is deleted, and must exist (the server
    /// only clears a stored role).
    ClearRole {
        actor: PermissionActor,
        target: PlayerId,
    },
    /// `target` holds `capability` on top of its role, until `expires_ms` (Unix ms, server
    /// clock) if set; granted again, the end is replaced.
    Grant {
        actor: PermissionActor,
        target: PlayerId,
        capability: String,
        expires_ms: Option<i64>,
    },
    /// `target` no longer holds `capability` as a grant: the row must exist.
    Revoke {
        actor: PermissionActor,
        target: PlayerId,
        capability: String,
    },
}

impl PermissionChange {
    /// The player whose grants change.
    pub const fn target(&self) -> PlayerId {
        match self {
            Self::SetRole { target, .. }
            | Self::ClearRole { target, .. }
            | Self::Grant { target, .. }
            | Self::Revoke { target, .. } => *target,
        }
    }

    /// Who made the change.
    pub const fn actor(&self) -> PermissionActor {
        match self {
            Self::SetRole { actor, .. }
            | Self::ClearRole { actor, .. }
            | Self::Grant { actor, .. }
            | Self::Revoke { actor, .. } => *actor,
        }
    }
}

/// What a player holds beyond the default role, as loaded with it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StoredGrants {
    /// Its role, when not the default one.
    pub role: Option<String>,
    /// Its single grants, by name, each with its end if any (an end already past included:
    /// the server decides what counts).
    pub capabilities: Vec<StoredCapability>,
}

/// One stored grant.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredCapability {
    pub name: String,
    /// Unix milliseconds after which it no longer counts; `None`: no end.
    pub expires_ms: Option<i64>,
}

/// Whether `role` is a role id this table stores: 1 to [`MAX_ROLE_LEN`] bytes of `a-z`,
/// `0-9`, `_` (the server's own rule for role ids).
pub fn valid_role(role: &str) -> bool {
    (1..=MAX_ROLE_LEN).contains(&role.len())
        && role
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether `name` is a capability name this table stores: 3 to [`MAX_CAPABILITY_LEN`] bytes of
/// `a-z`, `0-9`, `_`, `.` (the server checks the full `namespace.name` rule).
pub fn valid_capability(name: &str) -> bool {
    (3..=MAX_CAPABILITY_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

/// A role read back: refused unless the server could have written it (the database is
/// untrusted input).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "read by the player load of step D5-5b2")
)]
pub(crate) fn role_from_db(role: String) -> Result<String, DbError> {
    if valid_role(&role) {
        Ok(role)
    } else {
        Err(DbError::corrupt("player_role", format!("role {role:?}")))
    }
}

/// A grant read back, likewise.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "read by the player load of step D5-5b2")
)]
pub(crate) fn capability_from_db(
    name: String,
    expires_ms: Option<i64>,
) -> Result<StoredCapability, DbError> {
    if !valid_capability(&name) {
        return Err(DbError::corrupt(
            "player_capability",
            format!("capability {name:?}"),
        ));
    }
    if expires_ms.is_some_and(|end| end < 0) {
        return Err(DbError::corrupt(
            "player_capability",
            format!("{name}: end {expires_ms:?}"),
        ));
    }
    Ok(StoredCapability { name, expires_ms })
}
