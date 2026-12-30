//! What a link may do (ADR 0031): the rights that its role and its grants give it on this server, and what they
//! come to for its player. `roles` holds the capabilities and the roles; `commands` changes who has what.

use std::collections::{BTreeMap, BTreeSet};

use bevy::log::{debug, error};
use bevy::prelude::*;
use game_content::modes::ModeRules;
use game_persistence::{IdentityProvider, StoredGrants};
use game_protocol::PlayerId;
use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};

use crate::command::CommandSpec;
use crate::roles::{
    ADMIN, BUILD, Capabilities, CapabilityId, CapabilitySet, INTERACT, OWNER_RANK, PLAYER, Roles,
    builtin_roles,
};

/// This run's capabilities and roles (built-in until D5-5 reads them from configuration).
#[derive(Resource)]
pub struct ServerRights {
    pub capabilities: Capabilities,
    pub roles: Roles,
    /// The role of anyone without a stored one.
    pub default_role: String,
    /// Players who are at least `admin` on this server whatever their stored role
    /// (`server.ron`'s `admins`): applied at run time, never stored; the owner
    /// changes them through the configuration.
    pub initial_admins: BTreeSet<PlayerId>,
    /// Whether the world allows cheats (ADR 0031): its `world.ron`, set by
    /// [`insert_world_rules`](crate::insert_world_rules) in both binaries. `false` until then
    /// (fail closed: a server that never read its world's rules grants no cheat).
    pub cheats_allowed: bool,
    /// Whether anybody may join as any development identity here
    /// ([`ServerConfig::identities_are_forgeable`](crate::ServerConfig::identities_are_forgeable)):
    /// what the world stored for one, on this server or on an earlier run, then gives nothing
    /// above the default role.
    pub forgeable_identities: bool,
}

impl ServerRights {
    /// The built-in capabilities and roles.
    pub fn builtin() -> Self {
        let capabilities = Capabilities::builtin();
        let roles = match Roles::build(&capabilities, &builtin_roles()) {
            Ok((roles, _)) => roles,
            Err(error) => {
                // Never: the built-in tables are tested (`roles::tests`).
                error!("the built-in roles are invalid: {error}");
                Roles::default()
            }
        };
        Self {
            capabilities,
            roles,
            default_role: PLAYER.to_owned(),
            initial_admins: BTreeSet::new(),
            cheats_allowed: false,
            forgeable_identities: false,
        }
    }

    /// Whether an identity of `provider` proves who holds it on this server. One that does not
    /// is worth what anybody gets ([`Self::forgeable_identities`]).
    pub fn proves_identity(&self, provider: IdentityProvider) -> bool {
        provider != IdentityProvider::DevClient || !self.forgeable_identities
    }

    /// What is left of `grants` when anybody may claim the identity they were given to: a role
    /// below the default one, which only takes rights away.
    fn without_proof(&self, grants: &StoredGrants) -> StoredGrants {
        let rank = |id: &str| self.roles.get(id).map(|role| role.rank);
        StoredGrants {
            role: grants
                .role
                .clone()
                .filter(|id| rank(id) < rank(&self.default_role)),
            capabilities: Vec::new(),
        }
    }

    /// The rights of a link of `provider` with nothing stored: the owner for the world's
    /// host, else the default role, its cheats removed where the world forbids them.
    pub fn rights_of(&self, provider: IdentityProvider) -> Rights {
        self.rights_with(provider, &StoredGrants::default(), 0)
    }

    /// The rights of a link of `provider` whose player holds `grants` in the world database,
    /// at `now_ms` (Unix ms, wall clock): the owner for the world's host (never stored),
    /// else its stored role if this run defines it (a role no longer defined is inert: the
    /// default one), plus its grants of registered capabilities that have not ended, minus
    /// the cheats where the world forbids them.
    pub fn rights_with(
        &self,
        provider: IdentityProvider,
        grants: &StoredGrants,
        now_ms: i64,
    ) -> Rights {
        self.rights_for(provider, None, grants, now_ms)
    }

    /// [`Self::rights_with`] for the player `player`: one of the configured
    /// [`initial_admins`](Self::initial_admins) is at least `admin` (its stored role counts
    /// when it ranks higher; its grants count as for anyone). None of that where the identity
    /// proves nothing ([`Self::proves_identity`]).
    pub fn rights_for(
        &self,
        provider: IdentityProvider,
        player: Option<PlayerId>,
        grants: &StoredGrants,
        now_ms: i64,
    ) -> Rights {
        if provider == IdentityProvider::LocalHost {
            let mut capabilities = self.capabilities.all();
            if !self.cheats_allowed {
                capabilities.remove_all(&self.capabilities.cheats());
            }
            return Rights {
                role: "owner".to_owned(),
                rank: OWNER_RANK,
                capabilities,
                until_ms: None,
                max_fly_speed: FLY_SPEED_MAX,
            };
        }
        let left = (!self.proves_identity(provider)).then(|| self.without_proof(grants));
        let (player, grants) = match &left {
            None => (player, grants),
            Some(left) => (None, left),
        };
        let stored_role = grants.role.as_deref().and_then(|id| self.roles.get(id));
        if let Some(id) = &grants.role
            && stored_role.is_none()
        {
            debug!(role = %id, "a stored role this run does not define: the default one");
        }
        let current = || {
            grants
                .capabilities
                .iter()
                .filter(move |grant| grant.expires_ms.is_none_or(|end| end > now_ms))
        };
        let extra: Vec<CapabilityId> = current()
            .filter_map(|grant| self.capabilities.id(&grant.name))
            .collect();
        // The next end among the grants that count: the rights are computed again then.
        let until_ms = current().filter_map(|grant| grant.expires_ms).min();
        let role = stored_role.or_else(|| self.roles.get(&self.default_role));
        let admin = player
            .filter(|player| self.initial_admins.contains(player))
            .and_then(|_| self.roles.get(ADMIN));
        let role = match (role, admin) {
            (Some(role), Some(admin)) if admin.rank > role.rank => Some(admin),
            (None, Some(admin)) => Some(admin),
            (role, _) => role,
        };
        match role {
            Some(role) => Rights {
                role: role.id.clone(),
                rank: role.rank,
                capabilities: Roles::effective(
                    role,
                    &extra,
                    &self.capabilities,
                    self.cheats_allowed,
                ),
                until_ms,
                max_fly_speed: role.max_fly_speed,
            },
            // A default role nobody defined: no rights at all (fail closed).
            None => Rights {
                role: self.default_role.clone(),
                rank: i32::MIN,
                capabilities: CapabilitySet::default(),
                until_ms: None,
                max_fly_speed: FLY_SPEED_MIN,
            },
        }
    }

    /// Whether `rights` let one run `spec`: its capability is registered and held.
    pub fn may_run(&self, rights: &Rights, spec: &CommandSpec) -> bool {
        self.capabilities
            .id(&spec.capability)
            .is_some_and(|id: CapabilityId| rights.capabilities.contains(id))
    }
}

/// `server.ron`'s `admins`: player numbers, each at least `admin` on this
/// server whatever its stored role. Checked at load (`ServerConfig::initial_admins`): at most
/// [`MAX_INITIAL_ADMINS`], none 0, no duplicate.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(transparent)]
pub struct AdminList(pub Vec<u32>);

/// Most players `admins` may list.
pub const MAX_INITIAL_ADMINS: usize = 64;

impl std::fmt::Display for AdminList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let numbers: Vec<String> = self.0.iter().map(u32::to_string).collect();
        write!(f, "[{}]", numbers.join(", "))
    }
}

/// What the world database holds of a link's player's role and grants, as
/// loaded at its join and kept in step with the changes recorded since: whether a clear or a
/// revoke has a row to remove is decided from it, never from a fresh read (a change in flight
/// would not be seen; a clear without its row halts the saves).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredRights(pub StoredGrants);

/// Changes of a link's role and grants that last its session only (ADR 0031):
/// a LAN guest's, unless the host remembers it (`/remember`). Never stored; they count on top
/// of [`StoredRights`] ([`merged_grants`]) and go with the link.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionGrants(pub StoredGrants);

/// What counts for a link: its stored role and grants with its session's on top (a session
/// role replaces the stored one, a session grant replaces the stored grant of its name),
/// grants by name.
pub fn merged_grants(stored: &StoredGrants, session: Option<&SessionGrants>) -> StoredGrants {
    let Some(session) = session.filter(|session| session.0 != StoredGrants::default()) else {
        return stored.clone();
    };
    let mut capabilities: BTreeMap<&str, Option<i64>> = stored
        .capabilities
        .iter()
        .map(|grant| (grant.name.as_str(), grant.expires_ms))
        .collect();
    for grant in &session.0.capabilities {
        capabilities.insert(grant.name.as_str(), grant.expires_ms);
    }
    StoredGrants {
        role: session.0.role.clone().or_else(|| stored.role.clone()),
        capabilities: capabilities
            .into_iter()
            .map(|(name, expires_ms)| game_persistence::StoredCapability {
                name: name.to_owned(),
                expires_ms,
            })
            .collect(),
    }
}

/// Now, in Unix milliseconds (grants' ends; the wall clock is the server's, never the
/// simulation's).
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        // A clock before 1970 ends every grant with an end (fail closed).
        .map_or(i64::MAX, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// A link's rights: its role, rank, effective capabilities and quotas. Its player's movement
/// abilities follow them whenever they change (`joining::follow_rights`).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Rights {
    pub role: String,
    pub rank: i32,
    pub capabilities: CapabilitySet,
    /// The next end (Unix ms) among the grants these rights count: past it, they are
    /// computed again from [`StoredRights`] before the link's next command (review of
    /// D5-5b2: a grant must stop counting at its end, not at the next login).
    pub until_ms: Option<i64>,
    /// The fastest fly speed level it allows: its role's quota, every level for
    /// the owner. Counts only while `mossholm.fly` is held (`joining::move_abilities`).
    pub max_fly_speed: i8,
}

/// What `rights` and the mode of these `rules` allow an editor (ADR 0041, ADR 0099): `(may_build,
/// may_interact)`, from `mossholm.build` and `mossholm.interact`, which the mode must let it do too; unknown
/// rights, or no `ServerRights`, allow nothing (fail closed).
pub(crate) fn edit_rights(
    server: Option<&ServerRights>,
    rights: Option<&Rights>,
    rules: &ModeRules,
) -> (bool, bool) {
    let holds = |name| holds(server, rights, name);
    (
        rules.builds && holds(BUILD),
        rules.interacts && holds(INTERACT),
    )
}

/// Whether `rights` and the mode of these `rules` let a player strike (ADR 0101): what its role lets it use, and
/// what its mode says of blows alone.
pub(crate) fn may_strike(
    server: Option<&ServerRights>,
    rights: Option<&Rights>,
    rules: &ModeRules,
) -> bool {
    rules.strikes && holds(server, rights, INTERACT)
}

fn holds(server: Option<&ServerRights>, rights: Option<&Rights>, name: &str) -> bool {
    server
        .and_then(|server| server.capabilities.id(name))
        .zip(rights)
        .is_some_and(|(id, rights)| rights.capabilities.contains(id))
}
