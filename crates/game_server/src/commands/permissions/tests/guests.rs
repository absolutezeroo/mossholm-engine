//! LAN guests: what they are given lasts their session, unless its issuer remembers it.

use bevy::prelude::*;
use game_persistence::{IdentityKey, StoredCapability, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome};

use super::{app, batch, command, done, id, online, recorded, refused_with, rights, role, stored};
use crate::commands::{ServerRights, SessionGrants};
use crate::roles::{ADMIN, MODERATOR, PLAYER};
use crate::world::ChunkSaves;

/// A LAN guest (player 3) next to the host (player 1).
fn host_and_lan_guest() -> (App, Entity, Entity) {
    let mut app = app();
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let guest = online(
        &mut app,
        3,
        IdentityKey::lan_device([7; 16]),
        StoredGrants::default(),
    );
    (app, host, guest)
}

pub(super) fn session(app: &App, link: Entity) -> StoredGrants {
    app.world().get::<SessionGrants>(link).unwrap().0.clone()
}

/// Step D5-5c2b: a LAN guest's changes last its session: they count at once, nothing is
/// recorded, nothing stored; a revoke and a clear work on the session's too.
#[test]
fn a_lan_guests_changes_last_its_session() {
    let (mut app, host, guest) = host_and_lan_guest();
    assert_eq!(
        command(&mut app, host, "role 3 moderator"),
        done("mossholm.role.set.session", &["3", MODERATOR])
    );
    assert_eq!(
        command(&mut app, host, "grant 3 mossholm.role.assign"),
        done(
            "mossholm.grant.done.session",
            &["3", "mossholm.role.assign"]
        )
    );
    let held = rights(&app, guest);
    assert_eq!(held.role, MODERATOR);
    let server = app.world().resource::<ServerRights>();
    assert!(
        held.capabilities
            .contains(server.capabilities.id("mossholm.role.assign").unwrap())
    );
    assert!(!recorded(&app, 3), "nothing recorded");
    assert!(batch(&mut app).is_empty());
    assert_eq!(stored(&app, guest), StoredGrants::default());
    assert_eq!(session(&app, guest).role.as_deref(), Some(MODERATOR));
    assert_eq!(
        command(&mut app, host, "revoke 3 mossholm.role.assign"),
        done("mossholm.revoke.done", &["3", "mossholm.role.assign"])
    );
    assert_eq!(
        command(&mut app, host, "role 3 player"),
        done("mossholm.role.set.session", &["3", PLAYER])
    );
    assert_eq!(session(&app, guest), StoredGrants::default());
    assert_eq!(rights(&app, guest).role, PLAYER);
    assert!(batch(&mut app).is_empty(), "still nothing recorded");
}

/// `/remember` records the guest's session changes, all of them, and from then on its
/// changes are recorded like anyone's.
#[test]
fn remember_keeps_a_lan_guests_changes_and_later_ones_are_recorded() {
    use game_persistence::{PermissionActor, PermissionChange};
    let (mut app, host, guest) = host_and_lan_guest();
    command(&mut app, host, "role 3 moderator");
    command(&mut app, host, "grant 3 mossholm.role.assign 10");
    assert_eq!(
        command(&mut app, host, "remember 3"),
        done("mossholm.remember.done", &["3"])
    );
    let changes = batch(&mut app);
    let actor = PermissionActor::Player(id(1));
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert_eq!(
        changes[0],
        PermissionChange::SetRole {
            actor,
            target: id(3),
            role: MODERATOR.to_owned(),
        }
    );
    assert!(matches!(
        &changes[1],
        PermissionChange::Grant { capability, expires_ms: Some(_), .. }
            if capability == "mossholm.role.assign"
    ));
    assert_eq!(stored(&app, guest).role.as_deref(), Some(MODERATOR));
    assert_eq!(session(&app, guest), StoredGrants::default());
    assert_eq!(
        rights(&app, guest).role,
        MODERATOR,
        "unchanged by remembering"
    );
    // Remembered: the next change is recorded.
    assert_eq!(
        command(&mut app, host, "grant 3 mossholm.kick"),
        done("mossholm.grant.done", &["3", "mossholm.kick"])
    );
    assert_eq!(batch(&mut app).len(), 1);
}

#[test]
fn remember_refuses_what_it_cannot_keep() {
    let (mut app, host, _) = host_and_lan_guest();
    let _ = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants::default(),
    );
    let refused = |app: &mut App, line: &str, key: &str| {
        let outcome = command(app, host, line);
        assert!(refused_with(&outcome, key), "{line}: {outcome:?}");
    };
    refused(&mut app, "remember 3", "mossholm.remember.nothing");
    refused(&mut app, "remember 2", "mossholm.remember.not_guest");
    refused(&mut app, "remember 9", "mossholm.target.offline");
    command(&mut app, host, "role 3 moderator");
    command(&mut app, host, "remember 3");
    refused(&mut app, "remember 3", "mossholm.remember.already");
    // The saves halted: nothing is remembered (all or none).
    let (mut app, host, guest) = host_and_lan_guest();
    command(&mut app, host, "role 3 moderator");
    app.world_mut().resource_mut::<ChunkSaves>().halt("test");
    let outcome = command(&mut app, host, "remember 3");
    assert!(
        refused_with(&outcome, "mossholm.saves.halted"),
        "{outcome:?}"
    );
    assert_eq!(stored(&app, guest), StoredGrants::default());
    assert_eq!(session(&app, guest).role.as_deref(), Some(MODERATOR));
}

/// Without the assign capability, `/remember` is unknown to a player.
#[test]
fn remember_follows_the_rules() {
    let (mut app, host, _) = host_and_lan_guest();
    command(&mut app, host, "role 3 admin");
    let moderator = online(&mut app, 4, IdentityKey::dev_client(4), role(MODERATOR));
    // A moderator lacks mossholm.role.assign: the command is unknown to it.
    assert!(matches!(
        command(&mut app, moderator, "remember 3"),
        CommandOutcome::Failed {
            failure: CommandFailure::UnknownCommand,
            ..
        }
    ));
}

/// The merge: a session role replaces the stored one, a session grant replaces the stored
/// grant of its name; grants by name.
#[test]
fn session_grants_count_on_top_of_the_stored_ones() {
    use crate::commands::merged_grants;
    let grant = |name: &str, expires_ms| StoredCapability {
        name: name.to_owned(),
        expires_ms,
    };
    let stored = StoredGrants {
        role: Some(MODERATOR.to_owned()),
        capabilities: vec![
            grant("mossholm.kick", None),
            grant("mossholm.teleport", Some(5)),
        ],
    };
    let overlay = SessionGrants(StoredGrants {
        role: Some(ADMIN.to_owned()),
        capabilities: vec![
            grant("mossholm.teleport", None),
            grant("mossholm.fly", Some(9)),
        ],
    });
    let merged = merged_grants(&stored, Some(&overlay));
    assert_eq!(merged.role.as_deref(), Some(ADMIN));
    assert_eq!(
        merged.capabilities,
        [
            grant("mossholm.fly", Some(9)),
            grant("mossholm.kick", None),
            grant("mossholm.teleport", None)
        ]
    );
    assert_eq!(merged_grants(&stored, None), stored);
    assert_eq!(
        merged_grants(&stored, Some(&SessionGrants::default())),
        stored
    );
}

/// Security review of D5-5c2b: `/remember` never makes lasting what its issuer could not give:
/// a grant the owner gave a guest for the session is refused when an admin without that
/// capability remembers it, and nothing is recorded.
#[test]
fn remember_keeps_only_what_its_issuer_could_give() {
    let (mut app, host, guest) = host_and_lan_guest();
    // A moderator given the assign capability (so it may run `/remember`) but not the grant
    // one: it could never grant mossholm.kick itself, so it cannot make the owner's grant last.
    let limited = online(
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
    command(&mut app, host, "grant 3 mossholm.kick");
    let outcome = command(&mut app, limited, "remember 3");
    assert!(
        refused_with(&outcome, "mossholm.remember.owner_only"),
        "{outcome:?}"
    );
    assert!(batch(&mut app).is_empty(), "nothing recorded");
    assert_eq!(stored(&app, guest), StoredGrants::default());
    // The owner may: it gave it.
    assert_eq!(
        command(&mut app, host, "remember 3"),
        done("mossholm.remember.done", &["3"])
    );
}

/// Review of D5-5c2b (ADR 0031: the host chooses): only the owner remembers a guest. An admin
/// (here a guest made admin for the session by the host) cannot make anyone's rights last.
#[test]
fn only_the_owner_remembers_a_guest() {
    let (mut app, host, _) = host_and_lan_guest();
    let admin_guest = online(
        &mut app,
        4,
        IdentityKey::lan_device([9; 16]),
        StoredGrants::default(),
    );
    command(&mut app, host, "role 4 admin");
    command(&mut app, host, "role 3 moderator");
    let outcome = command(&mut app, admin_guest, "remember 3");
    assert!(
        refused_with(&outcome, "mossholm.remember.owner_only"),
        "{outcome:?}"
    );
    assert!(batch(&mut app).is_empty(), "nothing recorded");
    assert_eq!(
        command(&mut app, host, "remember 3"),
        done("mossholm.remember.done", &["3"])
    );
}
