//! `/role`, `/grant` and `/revoke` (step D5-5c1, ADR 0031): a player's role and its single
//! grants, on an **online** player named by its number (`/whoami` shows it). The five rules
//! (`roles::rules`) decide, from the issuer's rights and the target's rank; a change is
//! recorded in the tick's batch (`ChunkSaves::record_permission_change`, after the player
//! rows, its audit row with it) and applied at once: the target's [`Rights`] computed again
//! and its [`StoredRights`] kept in step, so clearing and revoking are decided from what the
//! database holds plus what this run recorded, never from a fresh read. While the saves are
//! halted nothing changes. Replies are keys the client renders (`mossholm.role.*`,
//! `mossholm.grant.*`, `mossholm.revoke.*`, `mossholm.remember.*`, `mossholm.rule.*`, `mossholm.target.*`). The
//! dedicated server's operator console (step D5-6) acts as `Actor::Console` (on anyone) and is
//! recorded as `PermissionActor::Console`.
//!
//! A LAN guest's changes last its session (step D5-5c2b, ADR 0031): while nothing of it is
//! stored, they go to its [`SessionGrants`], never recorded, gone when it leaves (a device id
//! read on the LAN must not keep a role for good). `/remember <player>` records its session
//! changes; from then on (something of it stored) its changes are recorded like anyone's.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{
    MAX_GRANTS, PermissionActor, PermissionChange, StoredCapability, StoredGrants,
};
use game_protocol::{PlayerId, ReplyText};
use lightyear::prelude::ControlledBy;

use super::{
    AppCommandExt, CommandCall, CommandResult, Rights, ServerRights, SessionGrants, StoredRights,
    merged_grants, now_ms,
};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::roles::Roles;
use crate::roles::rules::{
    Actor, RuleRefusal, Target, may_act_on, may_assign_role, may_grant_capability,
};
use crate::session::{LinkControls, LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;
use game_persistence::IdentityProvider;

/// The capability of `/role`.
pub const ASSIGN: &str = "mossholm.role.assign";
/// The capability of `/grant` and `/revoke`.
pub const GRANT: &str = "mossholm.capability.grant";
/// Longest grant, in minutes (a year); none: no end.
pub const MAX_GRANT_MINUTES: i64 = 525_600;

pub(super) fn register(app: &mut App) {
    let player = || {
        ArgSpec::required(
            "player",
            ArgKind::Integer {
                min: 1,
                max: i64::from(u32::MAX),
            },
        )
    };
    app.add_command(
        CommandSpec {
            name: "role".to_owned(),
            description: "Give a player a role below your own".to_owned(),
            capability: ASSIGN.to_owned(),
            args: vec![player(), ArgSpec::required("role", ArgKind::Word)],
        },
        set_role,
    )
    .add_command(
        CommandSpec {
            name: "grant".to_owned(),
            description: "Grant a player one capability you hold, for some minutes or for good"
                .to_owned(),
            capability: GRANT.to_owned(),
            args: vec![
                player(),
                ArgSpec::required("capability", ArgKind::Word),
                ArgSpec::optional(
                    "minutes",
                    ArgKind::Integer {
                        min: 1,
                        max: MAX_GRANT_MINUTES,
                    },
                ),
            ],
        },
        grant,
    )
    .add_command(
        CommandSpec {
            name: "revoke".to_owned(),
            description: "Take back a capability granted to a player".to_owned(),
            capability: GRANT.to_owned(),
            args: vec![player(), ArgSpec::required("capability", ArgKind::Word)],
        },
        revoke,
    )
    .add_command(
        CommandSpec {
            name: "remember".to_owned(),
            description: "Keep a LAN guest's role and grants after it leaves".to_owned(),
            capability: ASSIGN.to_owned(),
            args: vec![player()],
        },
        remember,
    );
}

/// What the three commands read and change.
#[derive(SystemParam)]
struct PermissionContext<'w, 's> {
    server: Res<'w, ServerRights>,
    saves: ResMut<'w, ChunkSaves>,
    sessions: Res<'w, Sessions>,
    players: Query<'w, 's, (&'static SessionPlayer, &'static ControlledBy)>,
    controls: Query<'w, 's, &'static LinkControls>,
    links: Query<
        'w,
        's,
        (
            &'static mut Rights,
            &'static mut StoredRights,
            &'static LinkIdentity,
            &'static mut SessionGrants,
        ),
    >,
}

/// A target found online: its player and link, and its rank now.
struct Found {
    player: PlayerId,
    link: Entity,
    rank: i32,
}

impl PermissionContext<'_, '_> {
    /// The issuer's player number (every link that runs commands has a player).
    fn issuer(&self, link: Entity) -> Option<PlayerId> {
        self.controls
            .get(link)
            .ok()?
            .iter()
            .find_map(|entity| self.players.get(entity).ok())
            .map(|(session, _)| session.player)
    }

    /// The issuer as the rules see it and as the audit row names it: a player by its number,
    /// or the operator console (step D5-6), which acts on anyone and has no player.
    fn actor<'c>(&self, call: &'c CommandCall) -> Result<(Actor<'c>, PermissionActor), ReplyText> {
        let Some(link) = call.link() else {
            return Ok((Actor::Console, PermissionActor::Console));
        };
        let issuer = self
            .issuer(link)
            .ok_or_else(|| ReplyText::new("mossholm.target.offline", &[]))?;
        let actor = Actor::Player {
            player: issuer,
            rank: call.rights.rank,
            capabilities: &call.rights.capabilities,
        };
        Ok((actor, PermissionActor::Player(issuer)))
    }

    /// The online player numbered `raw`, its link and rank.
    fn target(&self, raw: i64) -> Result<Found, ReplyText> {
        let number = raw.to_string();
        let not_online = || ReplyText::new("mossholm.target.offline", &[&number]);
        let player = u32::try_from(raw)
            .ok()
            .and_then(PlayerId::new)
            .ok_or_else(not_online)?;
        let entity = self.sessions.player_entity(player).ok_or_else(not_online)?;
        let (_, owner) = self.players.get(entity).map_err(|_| not_online())?;
        let (rights, _, _, _) = self.links.get(owner.owner).map_err(|_| not_online())?;
        Ok(Found {
            player,
            link: owner.owner,
            rank: rights.rank,
        })
    }

    /// Whether `link`'s changes last its session only: a LAN guest with nothing stored (not
    /// remembered, step D5-5c2b).
    fn session_only(&self, link: Entity) -> bool {
        self.links.get(link).is_ok_and(|(_, stored, identity, _)| {
            identity.0.provider() == IdentityProvider::LanDevice
                && stored.0 == StoredGrants::default()
        })
    }

    /// Whether what `link`'s player is given would count: not when anybody may join as that
    /// player ([`ServerRights::proves_identity`]). Refused then, where it would be recorded and
    /// answered as done while changing nothing.
    fn identity_proven(&self, link: Entity) -> Result<(), ReplyText> {
        let proven = self
            .links
            .get(link)
            .is_ok_and(|(_, _, identity, _)| self.server.proves_identity(identity.0.provider()));
        if proven {
            Ok(())
        } else {
            Err(ReplyText::new("mossholm.rule.unproven_identity", &[]))
        }
    }

    /// What a change of `link` is decided against: its session changes while they are the
    /// ones that change, else what is stored (a clear or a revoke must find its row).
    fn view(&self, link: Entity) -> StoredGrants {
        let session = self.session_only(link);
        self.links
            .get(link)
            .map(|(_, stored, _, overlay)| {
                if session {
                    overlay.0.clone()
                } else {
                    stored.0.clone()
                }
            })
            .unwrap_or_default()
    }

    /// Applies `change` to `target`'s link: recorded and stored, or, for a LAN guest not
    /// remembered, its session's only (nothing recorded); then its rights. Answers whether it
    /// lasts the session only.
    fn apply(
        &mut self,
        target: &Found,
        change: PermissionChange,
        update: impl FnOnce(&mut StoredGrants),
    ) -> Result<bool, ReplyText> {
        // The link first: a change recorded but not applied would leave `StoredRights` out of
        // step, and a later clear or revoke from it would halt the saves.
        if !self.links.contains(target.link) {
            return Err(ReplyText::new("mossholm.target.offline", &[]));
        }
        let session = self.session_only(target.link);
        if !session && !self.saves.record_permission_change(change) {
            return Err(ReplyText::new("mossholm.saves.halted", &[]));
        }
        let Ok((mut rights, mut stored, identity, mut overlay)) = self.links.get_mut(target.link)
        else {
            // Never: checked above, in the same system.
            return Err(ReplyText::new("mossholm.target.offline", &[]));
        };
        if session {
            update(&mut overlay.0);
        } else {
            update(&mut stored.0);
        }
        *rights = self.server.rights_for(
            identity.0.provider(),
            Some(target.player),
            &merged_grants(&stored.0, Some(&overlay)),
            now_ms(),
        );
        Ok(session)
    }
}

/// The player number argument.
fn number(args: &[ArgValue], index: usize) -> i64 {
    match args.get(index) {
        Some(ArgValue::Integer(value)) => *value,
        _ => 0,
    }
}

/// A word argument.
fn word(args: &[ArgValue], index: usize) -> &str {
    match args.get(index) {
        Some(ArgValue::Word(value)) => value,
        _ => "",
    }
}

/// A rule's refusal, as the client renders it.
fn refusal(refusal: RuleRefusal) -> ReplyText {
    let key = match refusal {
        RuleRefusal::RoleNotBelow => "mossholm.rule.role_not_below",
        RuleRefusal::RoleExceedsActor => "mossholm.rule.role_exceeds_actor",
        RuleRefusal::NotHeld => "mossholm.rule.not_held",
        RuleRefusal::MayNotGrant => "mossholm.rule.may_not_grant",
        RuleRefusal::MayNotAssign => "mossholm.rule.may_not_assign",
        RuleRefusal::TargetNotBelow => "mossholm.rule.target_not_below",
        RuleRefusal::SelfChange => "mossholm.rule.self_change",
        RuleRefusal::Owner => "mossholm.rule.owner",
    };
    ReplyText::new(key, &[])
}

/// `/role <player> <role>`: the target's role becomes `role` (the default role clears the
/// stored one).
fn set_role(In(call): In<CommandCall>, mut context: PermissionContext<'_, '_>) -> CommandResult {
    let role_id = word(&call.args, 1).to_owned();
    let target = context.target(number(&call.args, 0))?;
    let (actor, recorded_actor) = context.actor(&call)?;
    let server = &context.server;
    let role = server
        .roles
        .get(&role_id)
        .ok_or_else(|| ReplyText::new("mossholm.role.unknown", &[&role_id]))?;
    let assign = server
        .capabilities
        .id(ASSIGN)
        .ok_or_else(|| refusal(RuleRefusal::MayNotAssign))?;
    // What the role gives in this world (review of D5-5c1): its cheats count for nobody
    // where the world forbids them, so they never make a role exceed its assigner.
    let role_capabilities =
        Roles::effective(role, &[], &server.capabilities, server.cheats_allowed);
    may_assign_role(
        &actor,
        Target {
            player: target.player,
            rank: target.rank,
        },
        role.rank,
        &role_capabilities,
        assign,
    )
    .map_err(refusal)?;
    // A configured admin stays admin whatever is stored (review of D5-5c2a): a lower role
    // would be recorded and answered as set while changing nothing. Refused instead.
    let configured = server.initial_admins.contains(&target.player)
        && server
            .roles
            .get(crate::roles::ADMIN)
            .is_some_and(|admin| admin.rank > role.rank);
    if configured {
        return Err(ReplyText::new("mossholm.rule.configured_admin", &[]));
    }
    let raises = server
        .roles
        .get(&server.default_role)
        .is_none_or(|default| role.rank > default.rank);
    if raises {
        context.identity_proven(target.link)?;
    }
    let default = role.id == server.default_role;
    let shown = target.player.get().to_string();
    let stored_role = context.view(target.link).role;
    let actor = recorded_actor;
    let change = match (default, stored_role) {
        // Already so: nothing to record.
        (true, None) => {
            return Ok(ReplyText::new(
                "mossholm.role.unchanged",
                &[&shown, &role_id],
            ));
        }
        (false, Some(stored)) if stored == role_id => {
            return Ok(ReplyText::new(
                "mossholm.role.unchanged",
                &[&shown, &role_id],
            ));
        }
        (true, Some(_)) => PermissionChange::ClearRole {
            actor,
            target: target.player,
        },
        (false, _) => PermissionChange::SetRole {
            actor,
            target: target.player,
            role: role_id.clone(),
        },
    };
    let stored = (!default).then(|| role_id.clone());
    let session = context.apply(&target, change, |grants| grants.role = stored)?;
    Ok(ReplyText::new(
        set_key("mossholm.role.set", session),
        &[&shown, &role_id],
    ))
}

/// `/grant <player> <capability> [minutes]`: the target holds `capability` on top of its
/// role, until the end if one is given; granted again, the end is replaced.
fn grant(In(call): In<CommandCall>, mut context: PermissionContext<'_, '_>) -> CommandResult {
    let name = word(&call.args, 1).to_owned();
    let minutes = match call.args.get(2) {
        Some(ArgValue::Integer(minutes)) => Some(*minutes),
        _ => None,
    };
    let target = context.target(number(&call.args, 0))?;
    let (actor, recorded_actor) = context.actor(&call)?;
    let server = &context.server;
    let capability = server
        .capabilities
        .id(&name)
        .ok_or_else(|| ReplyText::new("mossholm.capability.unknown", &[&name]))?;
    // Held by nobody where the world forbids cheats: never granted, the console included
    // (its rule never checks what it holds; the row would be inert and its audit misleading).
    let forbidden_cheat = !server.cheats_allowed
        && server
            .capabilities
            .def(capability)
            .is_some_and(|def| def.cheat);
    if forbidden_cheat {
        return Err(refusal(RuleRefusal::NotHeld));
    }
    let grant_id = server
        .capabilities
        .id(GRANT)
        .ok_or_else(|| refusal(RuleRefusal::MayNotGrant))?;
    may_grant_capability(
        &actor,
        Target {
            player: target.player,
            rank: target.rank,
        },
        capability,
        grant_id,
    )
    .map_err(refusal)?;
    context.identity_proven(target.link)?;
    let shown = target.player.get().to_string();
    let view = context.view(target.link);
    let present = view.capabilities.iter().any(|grant| grant.name == name);
    if !present && view.capabilities.len() >= MAX_GRANTS {
        return Err(ReplyText::new("mossholm.grant.full", &[&shown]));
    }
    let expires_ms = minutes.map(|minutes| now_ms().saturating_add(minutes * 60_000));
    let change = PermissionChange::Grant {
        actor: recorded_actor,
        target: target.player,
        capability: name.clone(),
        expires_ms,
    };
    let stored_name = name.clone();
    let session = context.apply(&target, change, move |grants| {
        grants
            .capabilities
            .retain(|grant| grant.name != stored_name);
        grants.capabilities.push(StoredCapability {
            name: stored_name,
            expires_ms,
        });
        grants.capabilities.sort_by(|a, b| a.name.cmp(&b.name));
    })?;
    Ok(ReplyText::new(
        set_key("mossholm.grant.done", session),
        &[&shown, &name],
    ))
}

/// `/revoke <player> <capability>`: the target no longer holds `capability` as a grant (its
/// role may still give it). Who may grant a capability may take it back; a name no longer
/// registered is revocable by a higher rank.
fn revoke(In(call): In<CommandCall>, mut context: PermissionContext<'_, '_>) -> CommandResult {
    let name = word(&call.args, 1).to_owned();
    let target = context.target(number(&call.args, 0))?;
    let (actor, recorded_actor) = context.actor(&call)?;
    let on = Target {
        player: target.player,
        rank: target.rank,
    };
    // The same rule as a grant for a registered capability (security review of D5-5c1):
    // only who may grant it takes it back. A name no longer registered (a removed mod's,
    // inert, or a cheat the world forbids) needs a higher rank and the grant capability,
    // which running `/revoke` proves.
    // A cheat the world forbids is held by nobody: inert here, like a name no longer
    // registered (else no one could ever take it back).
    let server = &context.server;
    let live = server.capabilities.id(&name).filter(|id| {
        server.cheats_allowed || !server.capabilities.def(*id).is_some_and(|def| def.cheat)
    });
    match live {
        Some(capability) => {
            let grant_id = context
                .server
                .capabilities
                .id(GRANT)
                .ok_or_else(|| refusal(RuleRefusal::MayNotGrant))?;
            may_grant_capability(&actor, on, capability, grant_id).map_err(refusal)?;
        }
        None => may_act_on(&actor, on).map_err(refusal)?,
    }
    let shown = target.player.get().to_string();
    let granted = context
        .view(target.link)
        .capabilities
        .iter()
        .any(|grant| grant.name == name);
    if !granted {
        return Err(ReplyText::new("mossholm.revoke.none", &[&shown, &name]));
    }
    let change = PermissionChange::Revoke {
        actor: recorded_actor,
        target: target.player,
        capability: name.clone(),
    };
    let revoked = name.clone();
    context.apply(&target, change, move |grants| {
        grants.capabilities.retain(|grant| grant.name != revoked);
    })?;
    Ok(ReplyText::new("mossholm.revoke.done", &[&shown, &name]))
}

/// A change's reply key: the session-only form (`<key>.session`) tells the host it goes
/// with the guest unless remembered.
fn set_key(key: &'static str, session: bool) -> &'static str {
    match (key, session) {
        ("mossholm.role.set", true) => "mossholm.role.set.session",
        ("mossholm.grant.done", true) => "mossholm.grant.done.session",
        (key, _) => key,
    }
}

/// `/remember <player>`: a LAN guest's session changes are recorded, so its role and grants
/// outlast its session; from then on its changes are recorded like anyone's. Refused for
/// another kind of player (always recorded), a guest already remembered, or one with nothing
/// to remember. All recorded together, or none (the saves halted).
fn remember(In(call): In<CommandCall>, mut context: PermissionContext<'_, '_>) -> CommandResult {
    // ADR 0031: the host chooses to remember a guest. Only the owner (the world's host, or a
    // dedicated server's console, which runs with the owner's rights) may: else a guest made
    // admin for the session could make rights last for good (review of D5-5c2b).
    if call.rights.rank != crate::roles::OWNER_RANK {
        return Err(ReplyText::new("mossholm.remember.owner_only", &[]));
    }
    let target = context.target(number(&call.args, 0))?;
    let (actor, recorded_actor) = context.actor(&call)?;
    may_act_on(
        &actor,
        Target {
            player: target.player,
            rank: target.rank,
        },
    )
    .map_err(refusal)?;
    let shown = target.player.get().to_string();
    let Ok((_, stored, identity, overlay)) = context.links.get(target.link) else {
        return Err(ReplyText::new("mossholm.target.offline", &[&shown]));
    };
    if identity.0.provider() != IdentityProvider::LanDevice {
        return Err(ReplyText::new("mossholm.remember.not_guest", &[&shown]));
    }
    if stored.0 != StoredGrants::default() {
        return Err(ReplyText::new("mossholm.remember.already", &[&shown]));
    }
    let kept = overlay.0.clone();
    if kept == StoredGrants::default() {
        return Err(ReplyText::new("mossholm.remember.nothing", &[&shown]));
    }
    // Each kept item passes the rule of the command that would give it (security review of
    // D5-5c2b): remembering never makes lasting what the issuer could not give itself (a role
    // or a grant a higher player gave for the session). All pass, or nothing is kept.
    let server = &context.server;
    let on = Target {
        player: target.player,
        rank: target.rank,
    };
    if let Some(role_id) = &kept.role {
        let role = server
            .roles
            .get(role_id)
            .ok_or_else(|| ReplyText::new("mossholm.role.unknown", &[role_id]))?;
        let assign = server
            .capabilities
            .id(ASSIGN)
            .ok_or_else(|| refusal(RuleRefusal::MayNotAssign))?;
        let role_capabilities =
            Roles::effective(role, &[], &server.capabilities, server.cheats_allowed);
        may_assign_role(&actor, on, role.rank, &role_capabilities, assign).map_err(refusal)?;
    }
    if !kept.capabilities.is_empty() {
        let grant_id = server
            .capabilities
            .id(GRANT)
            .ok_or_else(|| refusal(RuleRefusal::MayNotGrant))?;
        for grant in &kept.capabilities {
            let capability = server
                .capabilities
                .id(&grant.name)
                .ok_or_else(|| ReplyText::new("mossholm.capability.unknown", &[&grant.name]))?;
            may_grant_capability(&actor, on, capability, grant_id).map_err(refusal)?;
        }
    }
    if context.saves.halted() {
        return Err(ReplyText::new("mossholm.saves.halted", &[]));
    }
    let actor = recorded_actor;
    let mut changes = Vec::new();
    if let Some(role) = &kept.role {
        changes.push(PermissionChange::SetRole {
            actor,
            target: target.player,
            role: role.clone(),
        });
    }
    for grant in &kept.capabilities {
        changes.push(PermissionChange::Grant {
            actor,
            target: target.player,
            capability: grant.name.clone(),
            expires_ms: grant.expires_ms,
        });
    }
    for change in changes {
        // Not halted a moment ago, in the same system: every one is recorded.
        if !context.saves.record_permission_change(change) {
            return Err(ReplyText::new("mossholm.saves.halted", &[]));
        }
    }
    if let Ok((_, mut stored, _, mut overlay)) = context.links.get_mut(target.link) {
        stored.0 = kept;
        overlay.0 = StoredGrants::default();
    }
    Ok(ReplyText::new("mossholm.remember.done", &[&shown]))
}

#[cfg(test)]
mod tests;
