//! Capabilities and ranked roles (step D5-2, ADR 0031): the pure core, without Bevy or
//! storage. A capability is a namespaced right (`mossholm.build`, `mymod.warp.use`) registered at
//! start-up ([`Capabilities`]); a role bundles capabilities and has a rank ([`Roles`], built
//! from [`RoleDef`]s: the built-in ones, later overridable by configuration), and quotas
//! (its fly speed, step D5-5d); a player's effective rights are a [`CapabilitySet`], checked
//! in constant time. Who may change whose
//! rights is decided by the five rules of [`rules`], the only behaviour (never opt-in).

mod capability;
mod role;
pub mod rules;

pub use capability::{
    BODY, BUILD, BUILTIN_CAPABILITIES, Capabilities, CapabilityDef, CapabilityError, CapabilityId,
    CapabilitySet, FLUID, FLY, GIVE, INTERACT, MAX_CAPABILITY_NAME_LEN, NOCLIP,
    valid_capability_name,
};
pub use role::{
    ADMIN, DEFAULT_MAX_FLY_SPEED, DefaultRoleFlight, MODERATOR, OWNER_RANK, PLAYER, ResolvedRole,
    RoleDef, RoleError, Roles, VISITOR, builtin_roles,
};

#[cfg(test)]
mod tests;
