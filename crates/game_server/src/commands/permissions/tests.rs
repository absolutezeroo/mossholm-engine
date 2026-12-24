//! `/role`, `/grant` and `/revoke` headless: links with their rights and stored grants, player
//! entities they control, and the commands run as the dispatcher runs them. Each rule's refusal
//! changes nothing; each change is recorded (its target unconfirmed) and applied at once.

mod flight;
mod guests;

use bevy::prelude::*;
use game_persistence::{IdentityKey, MAX_GRANTS, PlayerSession, StoredCapability, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId, ReplyText};
use game_sim::Tick;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{
    CommandLimiter, CommandLimits, Rights, ServerRights, SessionGrants, StoredRights, plugin, run,
};
use crate::roles::{ADMIN, MODERATOR, PLAYER};
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn app() -> App {
    let mut app = App::new();
    // The stages: `end_grants` (stage `Join`) runs before `follow_rights` (stage `Commands`).
    app.add_plugins((crate::schedule::plugin, plugin))
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>();
    app
}

/// A player `raw` online, its link of `identity` holding `grants`: returns the link.
fn online(app: &mut App, raw: u32, identity: IdentityKey, grants: StoredGrants) -> Entity {
    let rights =
        app.world()
            .resource::<ServerRights>()
            .rights_with(identity.provider(), &grants, 0);
    let link = app
        .world_mut()
        .spawn((
            rights,
            StoredRights(grants),
            SessionGrants::default(),
            LinkIdentity(identity),
            CommandLimiter::new(Tick(0), &CommandLimits::default()),
        ))
        .id();
    let player = app
        .world_mut()
        .spawn((
            SessionPlayer {
                player: id(raw),
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
        ))
        .id();
    app.world_mut()
        .resource_mut::<Sessions>()
        .mark_online(id(raw), player);
    link
}

fn role(name: &str) -> StoredGrants {
    StoredGrants {
        role: Some(name.to_owned()),
        capabilities: Vec::new(),
    }
}

/// The host (owner, player 1) and a guest (player 2, default role).
fn host_and_guest() -> (App, Entity, Entity) {
    let mut app = app();
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let guest = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants::default(),
    );
    (app, host, guest)
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn done(key: &str, args: &[&str]) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(key, args))
}

/// Refused with `key`, whatever the span.
fn refused_with(outcome: &CommandOutcome, key: &str) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == key
    )
}

fn rights(app: &App, link: Entity) -> Rights {
    app.world().get::<Rights>(link).unwrap().clone()
}

fn stored(app: &App, link: Entity) -> StoredGrants {
    app.world().get::<StoredRights>(link).unwrap().0.clone()
}

fn recorded(app: &App, raw: u32) -> bool {
    app.world()
        .resource::<ChunkSaves>()
        .is_player_unconfirmed(id(raw))
}

#[test]
fn the_owner_gives_a_role_applied_at_once_and_recorded() {
    let (mut app, host, guest) = host_and_guest();
    assert_eq!(
        command(&mut app, host, "role 2 moderator"),
        done("mossholm.role.set", &["2", MODERATOR])
    );
    assert_eq!(rights(&app, guest).role, MODERATOR);
    assert_eq!(stored(&app, guest), role(MODERATOR));
    assert!(recorded(&app, 2));
    // The default role clears it.
    assert_eq!(
        command(&mut app, host, "role 2 player"),
        done("mossholm.role.set", &["2", PLAYER])
    );
    assert_eq!(rights(&app, guest).role, PLAYER);
    assert_eq!(stored(&app, guest), StoredGrants::default());
}

/// Nothing to record: the role it already has (stored, or the default with nothing stored).
#[test]
fn a_role_already_held_changes_nothing() {
    let (mut app, host, _) = host_and_guest();
    assert_eq!(
        command(&mut app, host, "role 2 player"),
        done("mossholm.role.unchanged", &["2", PLAYER])
    );
    assert!(
        !recorded(&app, 2),
        "nothing to clear: no row (it would halt the saves)"
    );
    let _ = online(&mut app, 3, IdentityKey::dev_client(3), role(MODERATOR));
    assert_eq!(
        command(&mut app, host, "role 3 moderator"),
        done("mossholm.role.unchanged", &["3", MODERATOR])
    );
    assert!(!recorded(&app, 3));
}

/// The rules refuse, and a refusal changes and records nothing: an equal rank, a role at or
/// above one's own, oneself, the owner.
#[test]
fn the_rules_refuse_and_change_nothing() {
    let mut app = app();
    let owner = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let admin = online(&mut app, 2, IdentityKey::dev_client(2), role(ADMIN));
    let other_admin = online(&mut app, 3, IdentityKey::dev_client(3), role(ADMIN));
    let guest = online(
        &mut app,
        4,
        IdentityKey::dev_client(4),
        StoredGrants::default(),
    );
    let _ = other_admin;
    let cases = [
        (admin, "role 3 moderator", "mossholm.rule.target_not_below"),
        (admin, "role 4 admin", "mossholm.rule.role_not_below"),
        (admin, "role 2 moderator", "mossholm.rule.self_change"),
        (admin, "role 1 player", "mossholm.rule.owner"),
        (
            admin,
            "grant 3 mossholm.kick",
            "mossholm.rule.target_not_below",
        ),
        (admin, "revoke 1 mossholm.kick", "mossholm.rule.owner"),
        (
            admin,
            "revoke 3 mossholm.kick",
            "mossholm.rule.target_not_below",
        ),
        (admin, "revoke 2 mossholm.kick", "mossholm.rule.self_change"),
    ];
    for (link, line, key) in cases {
        let outcome = command(&mut app, link, line);
        assert!(refused_with(&outcome, key), "{line}: {outcome:?}");
    }
    for raw in 1..=4 {
        assert!(
            !recorded(&app, raw),
            "player {raw} changed by a refused command"
        );
    }
    assert_eq!(rights(&app, guest).role, PLAYER);
    // An admin may give a role below its own.
    assert_eq!(
        command(&mut app, admin, "role 4 moderator"),
        done("mossholm.role.set", &["4", MODERATOR])
    );
    let _ = owner;
}

/// A player without the capability does not even see the command.
#[test]
fn a_player_without_the_capability_cannot_run_them() {
    let (mut app, _, guest) = host_and_guest();
    for line in [
        "role 1 admin",
        "grant 1 mossholm.kick",
        "revoke 1 mossholm.kick",
    ] {
        assert!(matches!(
            command(&mut app, guest, line),
            CommandOutcome::Failed {
                failure: CommandFailure::UnknownCommand,
                ..
            }
        ));
    }
}

#[test]
fn a_grant_counts_at_once_until_its_end_and_a_revoke_takes_it_back() {
    let (mut app, host, guest) = host_and_guest();
    let kick = app
        .world()
        .resource::<ServerRights>()
        .capabilities
        .id("mossholm.kick")
        .unwrap();
    assert_eq!(
        command(&mut app, host, "grant 2 mossholm.kick 10"),
        done("mossholm.grant.done", &["2", "mossholm.kick"])
    );
    let granted = rights(&app, guest);
    assert!(granted.capabilities.contains(kick));
    assert!(granted.until_ms.is_some(), "an end: computed again then");
    assert_eq!(stored(&app, guest).capabilities.len(), 1);
    assert!(recorded(&app, 2));
    // Granted again for good: the end goes.
    command(&mut app, host, "grant 2 mossholm.kick");
    assert_eq!(
        stored(&app, guest).capabilities,
        [StoredCapability {
            name: "mossholm.kick".to_owned(),
            expires_ms: None,
        }]
    );
    assert_eq!(
        command(&mut app, host, "revoke 2 mossholm.kick"),
        done("mossholm.revoke.done", &["2", "mossholm.kick"])
    );
    assert!(!rights(&app, guest).capabilities.contains(kick));
    assert!(stored(&app, guest).capabilities.is_empty());
}

/// Nothing granted, nothing to revoke (a revoke without its row would halt the saves); an
/// unknown capability, an offline player, a cheat the world forbids are refused.
#[test]
fn what_cannot_be_granted_or_revoked_is_refused() {
    let (mut app, host, _) = host_and_guest();
    let refused = |app: &mut App, line: &str, key: &str| {
        let outcome = command(app, host, line);
        assert!(refused_with(&outcome, key), "{line}: {outcome:?}");
    };
    refused(&mut app, "revoke 2 mossholm.kick", "mossholm.revoke.none");
    refused(
        &mut app,
        "grant 2 mymod.nothing",
        "mossholm.capability.unknown",
    );
    refused(&mut app, "grant 9 mossholm.kick", "mossholm.target.offline");
    refused(&mut app, "role 9 moderator", "mossholm.target.offline");
    refused(&mut app, "role 2 emperor", "mossholm.role.unknown");
    // No cheats in this world: the owner does not hold mossholm.fly, so cannot grant it.
    refused(&mut app, "grant 2 mossholm.fly", "mossholm.rule.not_held");
    assert!(!recorded(&app, 2));
}

#[test]
fn a_player_holds_at_most_max_grants() {
    let mut app = app();
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let full = StoredGrants {
        role: None,
        capabilities: (0..MAX_GRANTS)
            .map(|i| StoredCapability {
                name: format!("mod.cap_{i}"),
                expires_ms: None,
            })
            .collect(),
    };
    let _ = online(&mut app, 2, IdentityKey::dev_client(2), full);
    let outcome = command(&mut app, host, "grant 2 mossholm.kick");
    assert!(refused_with(&outcome, "mossholm.grant.full"), "{outcome:?}");
}

/// While the saves are halted nothing changes (a change that cannot be recorded must not be
/// applied either).
#[test]
fn nothing_changes_while_the_saves_are_halted() {
    let (mut app, host, guest) = host_and_guest();
    app.world_mut().resource_mut::<ChunkSaves>().halt("test");
    let outcome = command(&mut app, host, "role 2 moderator");
    assert!(
        refused_with(&outcome, "mossholm.saves.halted"),
        "{outcome:?}"
    );
    assert_eq!(rights(&app, guest).role, PLAYER);
    assert_eq!(stored(&app, guest), StoredGrants::default());
}

/// The changes recorded, in order (the batch the tick would send).
fn batch(app: &mut App) -> Vec<game_persistence::PermissionChange> {
    let mut sent = Vec::new();
    app.world_mut().resource_mut::<ChunkSaves>().send_with(
        &crate::world::ChunkMessages::default(),
        crate::world::SaveSchedule {
            budget: 0,
            age_ticks: u32::MAX,
            max_journal_rows: usize::MAX,
            now: Tick(0),
            clock: None,
        },
        |request| {
            if let game_persistence::Request::CommitTick(batch) = request {
                sent = batch.permissions;
            }
            Ok(game_persistence::RequestId(1))
        },
    );
    sent
}

/// Review of D5-5c1: in a world without cheats (the default) the owner names an admin: the
/// role's cheats count for nobody there, so they never make it exceed the owner's rights.
#[test]
fn the_owner_names_an_admin_in_a_world_without_cheats() {
    let (mut app, host, guest) = host_and_guest();
    assert!(!app.world().resource::<ServerRights>().cheats_allowed);
    assert_eq!(
        command(&mut app, host, "role 2 admin"),
        done("mossholm.role.set", &["2", ADMIN])
    );
    assert_eq!(rights(&app, guest).role, ADMIN);
}

/// A role giving what its assigner does not hold is refused, whatever the ranks: here a
/// configured role below the issuer's, carrying a capability the issuer lacks.
#[test]
fn a_role_beyond_the_assigners_rights_is_refused() {
    use crate::roles::{RoleDef, Roles};
    let mut app = app();
    {
        let mut server = app.world_mut().resource_mut::<ServerRights>();
        let mut defs = crate::roles::builtin_roles();
        defs.push(RoleDef {
            id: "warden".to_owned(),
            rank: 100,
            parent: Some(PLAYER.to_owned()),
            capabilities: vec!["mossholm.kick".to_owned(), "mossholm.see_hidden".to_owned()],
            all: false,
            max_fly_speed: None,
        });
        server.roles = Roles::build(&server.capabilities, &defs).unwrap().0;
    }
    // A builder (rank 0 role + the assign grant) that lacks mossholm.kick, over a visitor.
    let issuer = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants {
            role: Some(MODERATOR.to_owned()),
            capabilities: vec![StoredCapability {
                name: "mossholm.role.assign".to_owned(),
                expires_ms: None,
            }],
        },
    );
    let _ = online(&mut app, 3, IdentityKey::dev_client(3), role("visitor"));
    // The moderator holds mossholm.kick: warden (kick, see_hidden) is within its rights.
    assert_eq!(
        command(&mut app, issuer, "role 3 warden"),
        done("mossholm.role.set", &["3", "warden"])
    );
    // Without mossholm.see_hidden it would exceed them: a player with only the assign grant.
    let weak = online(
        &mut app,
        4,
        IdentityKey::dev_client(4),
        StoredGrants {
            role: None,
            capabilities: vec![StoredCapability {
                name: "mossholm.role.assign".to_owned(),
                expires_ms: None,
            }],
        },
    );
    let _ = online(&mut app, 5, IdentityKey::dev_client(5), role("visitor"));
    let outcome = command(&mut app, weak, "role 5 warden");
    assert!(
        refused_with(&outcome, "mossholm.rule.role_not_below")
            || refused_with(&outcome, "mossholm.rule.role_exceeds_actor"),
        "{outcome:?}"
    );
    // At a rank above warden's, only the rights are missing.
    {
        let mut rights = app.world_mut().get_mut::<Rights>(weak).unwrap();
        rights.rank = 150;
    }
    let outcome = command(&mut app, weak, "role 5 warden");
    assert!(
        refused_with(&outcome, "mossholm.rule.role_exceeds_actor"),
        "{outcome:?}"
    );
}

/// What is recorded: the issuer as the actor, the target, the variant, the end.
#[test]
fn the_recorded_changes_name_the_issuer_and_the_end() {
    use game_persistence::{PermissionActor, PermissionChange};
    let (mut app, host, _) = host_and_guest();
    command(&mut app, host, "role 2 moderator");
    command(&mut app, host, "role 2 player");
    let before = crate::commands::now_ms();
    command(&mut app, host, "grant 2 mossholm.kick 10");
    let after = crate::commands::now_ms();
    command(&mut app, host, "revoke 2 mossholm.kick");
    let changes = batch(&mut app);
    let actor = PermissionActor::Player(id(1));
    assert_eq!(changes.len(), 4, "{changes:?}");
    assert_eq!(
        changes[0],
        PermissionChange::SetRole {
            actor,
            target: id(2),
            role: MODERATOR.to_owned(),
        }
    );
    assert_eq!(
        changes[1],
        PermissionChange::ClearRole {
            actor,
            target: id(2),
        }
    );
    let PermissionChange::Grant {
        actor: grant_actor,
        target,
        capability,
        expires_ms: Some(end),
    } = &changes[2]
    else {
        panic!("{:?}", changes[2]);
    };
    assert_eq!(
        (*grant_actor, *target, capability.as_str()),
        (actor, id(2), "mossholm.kick")
    );
    assert!(
        (before + 600_000..=after + 600_000).contains(end),
        "ten minutes from now: {end}"
    );
    assert_eq!(
        changes[3],
        PermissionChange::Revoke {
            actor,
            target: id(2),
            capability: "mossholm.kick".to_owned(),
        }
    );
}

/// Security review of D5-5c1: only who may grant a capability takes it back. A moderator given
/// the grant capability cannot revoke one it does not hold from a lower player.
#[test]
fn only_who_may_grant_a_capability_revokes_it() {
    let mut app = app();
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let moderator = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants {
            role: Some(MODERATOR.to_owned()),
            capabilities: vec![StoredCapability {
                name: "mossholm.capability.grant".to_owned(),
                expires_ms: None,
            }],
        },
    );
    let _ = online(
        &mut app,
        3,
        IdentityKey::dev_client(3),
        StoredGrants::default(),
    );
    assert_eq!(
        command(&mut app, host, "grant 3 mossholm.role.assign"),
        done("mossholm.grant.done", &["3", "mossholm.role.assign"])
    );
    let outcome = command(&mut app, moderator, "revoke 3 mossholm.role.assign");
    assert!(
        refused_with(&outcome, "mossholm.rule.not_held"),
        "{outcome:?}"
    );
    // What the moderator holds, it may take back.
    command(&mut app, host, "grant 3 mossholm.kick");
    assert_eq!(
        command(&mut app, moderator, "revoke 3 mossholm.kick"),
        done("mossholm.revoke.done", &["3", "mossholm.kick"])
    );
}

/// Review of D5-5c2a: a configured admin keeps the floor after a command changes it (the
/// command computes its rights with its number), and is never "demoted" by `/role`: refused,
/// nothing recorded (the reply would have said set while nothing changed).
#[test]
fn a_configured_admin_keeps_its_floor_and_is_not_demoted_by_a_command() {
    let (mut app, host, guest) = host_and_guest();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .initial_admins
        .insert(id(2));
    // Its rights at spawn would be admin; here the grant computes them again.
    assert_eq!(
        command(&mut app, host, "grant 2 mossholm.kick"),
        done("mossholm.grant.done", &["2", "mossholm.kick"])
    );
    assert_eq!(rights(&app, guest).role, ADMIN);
    let changes_before = batch(&mut app).len();
    assert_eq!(changes_before, 1);
    let outcome = command(&mut app, host, "role 2 moderator");
    assert!(
        refused_with(&outcome, "mossholm.rule.configured_admin"),
        "{outcome:?}"
    );
    assert!(batch(&mut app).is_empty(), "nothing recorded");
    assert_eq!(rights(&app, guest).role, ADMIN);
}

/// An inert name (no longer registered, or a cheat the world forbids) is revocable by a
/// higher rank, not by an equal one.
#[test]
fn an_inert_grant_is_revoked_by_a_higher_rank_only() {
    let mut app = app();
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let admin = online(&mut app, 2, IdentityKey::dev_client(2), role(ADMIN));
    let inert = StoredGrants {
        role: Some(ADMIN.to_owned()),
        capabilities: vec![
            StoredCapability {
                name: "mossholm.fly".to_owned(),
                expires_ms: None,
            },
            StoredCapability {
                name: "mymod.gone".to_owned(),
                expires_ms: None,
            },
        ],
    };
    let _ = online(&mut app, 3, IdentityKey::dev_client(3), inert);
    let outcome = command(&mut app, admin, "revoke 3 mymod.gone");
    assert!(
        refused_with(&outcome, "mossholm.rule.target_not_below"),
        "{outcome:?}"
    );
    // No cheats here: mossholm.fly is held by nobody, yet the owner takes it back.
    for name in ["mymod.gone", "mossholm.fly"] {
        assert_eq!(
            command(&mut app, host, &format!("revoke 3 {name}")),
            done("mossholm.revoke.done", &["3", name])
        );
    }
}

/// Where anybody can join as the player, giving it rights is refused, not recorded and answered
/// as done; what an earlier run stored can still be taken back.
#[test]
fn a_player_anybody_can_pass_for_is_given_nothing() {
    let mut app = app();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .forgeable_identities = true;
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let guest = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants {
            role: Some(ADMIN.to_owned()),
            capabilities: vec![StoredCapability {
                name: "mossholm.kick".to_owned(),
                expires_ms: None,
            }],
        },
    );
    assert_eq!(rights(&app, guest).role, PLAYER);
    for line in ["role 2 moderator", "grant 2 mossholm.kick"] {
        let outcome = command(&mut app, host, line);
        assert!(
            refused_with(&outcome, "mossholm.rule.unproven_identity"),
            "{line}: {outcome:?}"
        );
    }
    assert!(batch(&mut app).is_empty(), "nothing recorded");
    assert_eq!(
        command(&mut app, host, "revoke 2 mossholm.kick"),
        done("mossholm.revoke.done", &["2", "mossholm.kick"])
    );
    assert_eq!(
        command(&mut app, host, "role 2 player"),
        done("mossholm.role.set", &["2", PLAYER])
    );
    assert_eq!(stored(&app, guest), StoredGrants::default());
}
