//! Roles: ranked bundles of capabilities, built once from their definitions with their
//! parents' capabilities and the capabilities registered with them by default.

use std::collections::BTreeMap;

use super::capability::{Capabilities, CapabilityId, CapabilitySet};

pub const VISITOR: &str = "visitor";
pub const PLAYER: &str = "player";
pub const MODERATOR: &str = "moderator";
pub const ADMIN: &str = "admin";
/// The implicit owner's rank: above every role, which may not reach it.
pub const OWNER_RANK: i32 = i32::MAX;

/// A role as defined (built in, or in configuration).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleDef {
    pub id: String,
    /// One may assign roles and act on players only strictly below one's own rank.
    pub rank: i32,
    /// Its capabilities are this role's too.
    pub parent: Option<String>,
    /// Capabilities by name, besides those registered with this role by default.
    pub capabilities: Vec<String>,
    /// Holds every capability, mods' included (the `admin` role).
    pub all: bool,
}

/// The built-in roles: visitor (-100) < player (0) < moderator (200) < admin (900).
pub fn builtin_roles() -> Vec<RoleDef> {
    let role = |id: &str, rank, parent: Option<&str>, all| RoleDef {
        id: id.to_owned(),
        rank,
        parent: parent.map(str::to_owned),
        capabilities: Vec::new(),
        all,
    };
    vec![
        role(VISITOR, -100, None, false),
        role(PLAYER, 0, Some(VISITOR), false),
        role(MODERATOR, 200, Some(PLAYER), false),
        role(ADMIN, 900, Some(MODERATOR), true),
    ]
}

/// A role with its capabilities resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedRole {
    pub id: String,
    pub rank: i32,
    pub capabilities: CapabilitySet,
}

/// Why roles cannot be built (start-up: a configuration error, the first found).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RoleError {
    #[error("role `{0}` is defined twice")]
    Duplicate(String),
    #[error(
        "`{0}` is not a role id (1 to {max} of a-z, 0-9, `_`)",
        max = game_persistence::MAX_ROLE_LEN
    )]
    InvalidId(String),
    #[error("role `{0}` has the unknown parent `{1}`")]
    UnknownParent(String, String),
    #[error("roles `{0}` and its parents form a cycle")]
    Cycle(String),
    #[error("role `{0}`'s rank reaches the owner's")]
    OwnerRank(String),
    #[error("role `{0}`'s parent `{1}` does not rank strictly below it")]
    ParentNotBelow(String, String),
}

/// Every role of this run.
#[derive(Clone, Debug, Default)]
pub struct Roles {
    roles: BTreeMap<String, ResolvedRole>,
}

impl Roles {
    /// Resolves `defs` against `capabilities`. Capability names no capability bears are kept
    /// out and returned (inert: a removed mod's, reported once at start-up).
    pub fn build(
        capabilities: &Capabilities,
        defs: &[RoleDef],
    ) -> Result<(Self, Vec<String>), RoleError> {
        let mut by_id: BTreeMap<&str, &RoleDef> = BTreeMap::new();
        for def in defs {
            // A role assigned to a player is stored by its id (step D5-5b): an id the table
            // refuses would halt the world's saves at the first assignment.
            if !game_persistence::valid_role(&def.id) {
                return Err(RoleError::InvalidId(def.id.clone()));
            }
            if by_id.insert(def.id.as_str(), def).is_some() {
                return Err(RoleError::Duplicate(def.id.clone()));
            }
            if def.rank == OWNER_RANK {
                return Err(RoleError::OwnerRank(def.id.clone()));
            }
        }
        // A parent ranks strictly below its child: a role never inherits from a higher one.
        for def in defs {
            if let Some(parent) = &def.parent
                && let Some(parent_def) = by_id.get(parent.as_str())
                && parent_def.rank >= def.rank
            {
                return Err(RoleError::ParentNotBelow(def.id.clone(), parent.clone()));
            }
        }
        let mut unknown = Vec::new();
        let mut roles = BTreeMap::new();
        for def in defs {
            let mut capabilities_of = CapabilitySet::default();
            // Walk up the parents, at most once per role (a longer walk is a cycle).
            let mut current = Some(def);
            let mut steps = 0;
            while let Some(role) = current {
                steps += 1;
                if steps > defs.len() {
                    return Err(RoleError::Cycle(def.id.clone()));
                }
                if role.all {
                    capabilities_of.extend(&capabilities.all());
                }
                for (id, capability) in capabilities.iter() {
                    if capability.default_roles.contains(&role.id) {
                        capabilities_of.insert(id);
                    }
                }
                for name in &role.capabilities {
                    match capabilities.id(name) {
                        Some(id) => capabilities_of.insert(id),
                        None if !unknown.contains(name) => unknown.push(name.clone()),
                        None => {}
                    }
                }
                current = match &role.parent {
                    Some(parent) => Some(by_id.get(parent.as_str()).copied().ok_or_else(|| {
                        RoleError::UnknownParent(role.id.clone(), parent.clone())
                    })?),
                    None => None,
                };
            }
            roles.insert(
                def.id.clone(),
                ResolvedRole {
                    id: def.id.clone(),
                    rank: def.rank,
                    capabilities: capabilities_of,
                },
            );
        }
        Ok((Self { roles }, unknown))
    }

    pub fn get(&self, id: &str) -> Option<&ResolvedRole> {
        self.roles.get(id)
    }

    /// A player's effective capabilities: its role's, its own grants (`extra`), minus the
    /// cheats when the world does not allow them (ADR 0031).
    pub fn effective(
        role: &ResolvedRole,
        extra: &[CapabilityId],
        capabilities: &Capabilities,
        cheats_allowed: bool,
    ) -> CapabilitySet {
        let mut set = role.capabilities.clone();
        for id in extra {
            set.insert(*id);
        }
        if !cheats_allowed {
            set.remove_all(&capabilities.cheats());
        }
        set
    }
}
