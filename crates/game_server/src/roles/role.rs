//! Roles: ranked bundles of capabilities, built once from their definitions with their
//! parents' capabilities and the capabilities registered with them by default, and their
//! quotas (the fly speed, step D5-5d), inherited from the nearest role that sets one.

use std::collections::BTreeMap;

use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};

use super::capability::{Capabilities, CapabilityId, CapabilitySet, FLY};

pub const VISITOR: &str = "visitor";
pub const PLAYER: &str = "player";
pub const MODERATOR: &str = "moderator";
pub const ADMIN: &str = "admin";
/// The implicit owner's rank: above every role, which may not reach it.
pub const OWNER_RANK: i32 = i32::MAX;

/// The fly speed quota of a role that sets none, nor any of its parents (ADR 0026 amendment,
/// step D5-5d), and the default of `max_fly_speed` in `server.ron` (the default role's). Level
/// 2 is twice the base fly speed (about 21.8 m/s, today's sprint flight; about 43.6 m/s
/// sprinting): a little above the base, so the wheel is useful to whoever may fly, while the
/// chunk streaming and generation load per player stays within twice what sprint flight
/// already asks for. Lower is always allowed to the player (down to `game_sim::FLY_SPEED_MIN`).
pub const DEFAULT_MAX_FLY_SPEED: i8 = 2;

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
    /// The fastest fly speed level its players may use when they may fly (`mossholm.fly`, from
    /// the role or a grant), `game_sim::FLY_SPEED_MIN..=FLY_SPEED_MAX` (clamped when
    /// resolved). `None`: its parent's, else [`DEFAULT_MAX_FLY_SPEED`].
    pub max_fly_speed: Option<i8>,
}

/// The built-in roles: visitor (-100) < player (0) < moderator (200) < admin (900). Fly speed
/// quotas: [`DEFAULT_MAX_FLY_SPEED`] from `visitor` up, every level (`FLY_SPEED_MAX`) for
/// `admin`.
pub fn builtin_roles() -> Vec<RoleDef> {
    let role = |id: &str, rank, parent: Option<&str>, all, max_fly_speed| RoleDef {
        id: id.to_owned(),
        rank,
        parent: parent.map(str::to_owned),
        capabilities: Vec::new(),
        all,
        max_fly_speed,
    };
    vec![
        role(VISITOR, -100, None, false, Some(DEFAULT_MAX_FLY_SPEED)),
        role(PLAYER, 0, Some(VISITOR), false, None),
        role(MODERATOR, 200, Some(PLAYER), false, None),
        role(ADMIN, 900, Some(MODERATOR), true, Some(FLY_SPEED_MAX)),
    ]
}

/// `server.ron`'s `allow_flight` and `max_fly_speed` (step D5-5d): flight for the default role,
/// so for everyone ranking above it through inheritance. Flying is a cheat (`mossholm.fly`): it
/// counts only in a world that allows cheats, like any capability flagged so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultRoleFlight {
    /// The default role holds `mossholm.fly` (`allow_flight`).
    pub fly: bool,
    /// The default role's fly speed quota (`max_fly_speed`).
    pub max_fly_speed: i8,
}

impl Default for DefaultRoleFlight {
    fn default() -> Self {
        Self {
            fly: false,
            max_fly_speed: DEFAULT_MAX_FLY_SPEED,
        }
    }
}

impl DefaultRoleFlight {
    /// Applies these settings to the definition of the role `role` in `defs` (none: nothing).
    pub fn apply(self, defs: &mut [RoleDef], role: &str) {
        let Some(def) = defs.iter_mut().find(|def| def.id == role) else {
            return;
        };
        if self.fly && !def.capabilities.iter().any(|name| name == FLY) {
            def.capabilities.push(FLY.to_owned());
        }
        def.max_fly_speed = Some(self.max_fly_speed);
    }
}

/// A role with its capabilities and quotas resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedRole {
    pub id: String,
    pub rank: i32,
    pub capabilities: CapabilitySet,
    /// Its fly speed quota: its own, else its nearest parent's, else
    /// [`DEFAULT_MAX_FLY_SPEED`], clamped to `FLY_SPEED_MIN..=FLY_SPEED_MAX`.
    pub max_fly_speed: i8,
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
            // The nearest quota on the walk up: the role's own first.
            let mut max_fly_speed = None;
            // Walk up the parents, at most once per role (a longer walk is a cycle).
            let mut current = Some(def);
            let mut steps = 0;
            while let Some(role) = current {
                steps += 1;
                if steps > defs.len() {
                    return Err(RoleError::Cycle(def.id.clone()));
                }
                max_fly_speed = max_fly_speed.or(role.max_fly_speed);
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
                    // Constant bounds in order: `clamp` cannot panic.
                    max_fly_speed: max_fly_speed
                        .unwrap_or(DEFAULT_MAX_FLY_SPEED)
                        .clamp(FLY_SPEED_MIN, FLY_SPEED_MAX),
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
