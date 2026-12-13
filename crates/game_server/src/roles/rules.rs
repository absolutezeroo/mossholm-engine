//! The five rules of who may change whose rights (ADR 0031), pure and the only behaviour:
//!
//! 1. assign a role only if its rank is strictly below the actor's **and** the actor holds
//!    every capability the role would give (else a low role configured with high rights would
//!    hand them out; review of D5-2);
//! 2. grant a single capability only if the actor holds it and holds `mossholm.capability.grant`;
//! 3. act on a player (kick, ban, revoke, teleport, assign) only if its rank is strictly below
//!    the actor's;
//! 4. nobody changes their own role or grants;
//! 5. the owner is changed only from the console or the configuration.
//!
//! The console (the dedicated server's stdin, ADR 0031) acts as the owner, outranks everyone
//! and is the only actor allowed to change the owner.

use game_protocol::PlayerId;

use super::capability::{CapabilityId, CapabilitySet};
use super::role::OWNER_RANK;

/// Who acts.
#[derive(Clone, Debug)]
pub enum Actor<'a> {
    /// The dedicated server's operator console.
    Console,
    Player {
        player: PlayerId,
        rank: i32,
        capabilities: &'a CapabilitySet,
    },
}

/// Who is acted on.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub player: PlayerId,
    pub rank: i32,
}

/// Why a change of rights is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RuleRefusal {
    #[error("that role ranks at or above your own")]
    RoleNotBelow,
    #[error("that role gives rights you do not hold")]
    RoleExceedsActor,
    #[error("you cannot grant a capability you do not hold")]
    NotHeld,
    #[error("you may not grant capabilities")]
    MayNotGrant,
    #[error("you may not assign roles")]
    MayNotAssign,
    #[error("that player ranks at or above you")]
    TargetNotBelow,
    #[error("you cannot change your own rights")]
    SelfChange,
    #[error("the owner is changed only from the console")]
    Owner,
}

/// Rules 3 to 5: whether `actor` may act on `target` at all.
pub fn may_act_on(actor: &Actor<'_>, target: Target) -> Result<(), RuleRefusal> {
    match actor {
        Actor::Console => Ok(()),
        Actor::Player { player, rank, .. } => {
            if *player == target.player {
                Err(RuleRefusal::SelfChange)
            } else if target.rank == OWNER_RANK {
                Err(RuleRefusal::Owner)
            } else if target.rank >= *rank {
                Err(RuleRefusal::TargetNotBelow)
            } else {
                Ok(())
            }
        }
    }
}

/// Rule 1, with 3 to 5: whether `actor` may give `target` the role of `role_rank`, whose
/// effective capabilities (cheats removed where the world forbids them) are
/// `role_capabilities`; `assign` is `mossholm.role.assign`'s id.
pub fn may_assign_role(
    actor: &Actor<'_>,
    target: Target,
    role_rank: i32,
    role_capabilities: &CapabilitySet,
    assign: CapabilityId,
) -> Result<(), RuleRefusal> {
    may_act_on(actor, target)?;
    match actor {
        Actor::Console => Ok(()),
        Actor::Player {
            rank, capabilities, ..
        } => {
            if !capabilities.contains(assign) {
                Err(RuleRefusal::MayNotAssign)
            } else if role_rank >= *rank {
                Err(RuleRefusal::RoleNotBelow)
            } else if !role_capabilities.is_subset(capabilities) {
                Err(RuleRefusal::RoleExceedsActor)
            } else {
                Ok(())
            }
        }
    }
}

/// Rule 2, with 3 to 5: whether `actor` may grant (or revoke) `capability` to `target`;
/// `grant` is `mossholm.capability.grant`'s id.
pub fn may_grant_capability(
    actor: &Actor<'_>,
    target: Target,
    capability: CapabilityId,
    grant: CapabilityId,
) -> Result<(), RuleRefusal> {
    may_act_on(actor, target)?;
    match actor {
        Actor::Console => Ok(()),
        Actor::Player { capabilities, .. } => {
            if !capabilities.contains(grant) {
                Err(RuleRefusal::MayNotGrant)
            } else if !capabilities.contains(capability) {
                Err(RuleRefusal::NotHeld)
            } else {
                Ok(())
            }
        }
    }
}
