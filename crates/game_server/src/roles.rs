//! Capabilities and ranked roles (ADR 0031): the pure core, without Bevy or
//! storage. A capability is a namespaced right (`mossholm.build`, `mymod.warp.use`) registered at
//! start-up ([`Capabilities`]); a role bundles capabilities and has a rank ([`Roles`], built
//! from [`RoleDef`]s: the built-in ones, later overridable by configuration), and quotas
//! (its fly speed); a player's effective rights are a [`CapabilitySet`], checked
//! in constant time. Who may change whose
//! rights is decided by the five rules of [`rules`], the only behaviour (never opt-in).

mod capability;
mod role;
pub mod rules;

pub use capability::{
    BODY, BUILD, CREATURE, Capabilities, CapabilityId, CapabilitySet, DANGER, FLUID, FLY, GAUGE,
    GIVE, HELD, IMPROVE, INTERACT, MODE, NOCLIP, PARTICLES, PVP, REALM, REALMS, REPAIR, SCRIPTS,
    SOUNDS, TIME, TRACE, WEATHER, valid_capability_name,
};
#[cfg(test)]
pub(crate) use capability::{
    BUILTIN_CAPABILITIES, CapabilityDef, CapabilityError, MAX_CAPABILITY_NAME_LEN,
};
pub use role::{
    ADMIN, DEFAULT_MAX_FLY_SPEED, DefaultRoleFlight, OWNER_RANK, PLAYER, Roles, builtin_roles,
};
#[cfg(test)]
pub(crate) use role::{MODERATOR, RoleDef, RoleError, VISITOR};

#[cfg(test)]
mod tests;
