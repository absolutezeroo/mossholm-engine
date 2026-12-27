//! Fly grants: they reach the player at once, and their end stops the flight.

use bevy::prelude::*;
use game_persistence::{IdentityKey, StoredGrants};

use super::{app, command, done, id, online, rights};
use crate::commands::{Rights, ServerRights, SessionGrants, StoredRights};
use crate::roles::MODERATOR;
use crate::session::Sessions;

/// ADR 0031: a change applies at once: `/grant` of `mossholm.fly` to an online player
/// in a world that allows cheats makes it fly at the next update, at its role's quota, and
/// `/revoke` takes the flight away as fast (`session::follow_rights`, which runs after the
/// dispatcher). Fails if the abilities are set at spawn only.
#[test]
fn a_fly_grant_and_its_revoke_reach_the_player_at_once() {
    use crate::roles::{DEFAULT_MAX_FLY_SPEED, FLY};
    use game_sim::MoveAbilities;

    let mut app = app();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
    app.add_systems(Update, crate::session::follow_rights);
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        StoredGrants::default(),
    );
    let _ = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        StoredGrants::default(),
    );
    let player = app
        .world()
        .resource::<Sessions>()
        .player_entity(id(2))
        .unwrap();
    app.world_mut()
        .entity_mut(player)
        .insert(MoveAbilities::default());
    app.update();
    let abilities = |app: &App| *app.world().get::<MoveAbilities>(player).unwrap();
    assert_eq!(
        abilities(&app),
        MoveAbilities::default(),
        "the default role"
    );

    assert_eq!(
        command(&mut app, host, "grant 2 mossholm.fly"),
        done("mossholm.grant.done", &["2", FLY])
    );
    app.update();
    assert_eq!(
        abilities(&app),
        MoveAbilities {
            fly: true,
            max_fly_speed: DEFAULT_MAX_FLY_SPEED,
            noclip: false,
            inert: false,
            aloft: false,
        },
        "flies at once, at the default role's quota"
    );

    assert_eq!(
        command(&mut app, host, "revoke 2 mossholm.fly"),
        done("mossholm.revoke.done", &["2", FLY])
    );
    app.update();
    assert_eq!(abilities(&app), MoveAbilities::default(), "revoked at once");
}

/// Security review of D5-5d: an ended `mossholm.fly` grant stops the flight at its end, at the next
/// tick, without the player running any command (`end_grants`; it flew until its next command
/// before).
#[test]
fn an_ended_fly_grant_stops_the_flight_without_any_command() {
    use game_sim::MoveAbilities;

    let mut app = app();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
    app.add_systems(
        Update,
        crate::session::follow_rights
            .in_set(crate::schedule::ServerSet::Commands)
            .after(crate::commands::dispatch_commands),
    );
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
    let player = app
        .world()
        .resource::<Sessions>()
        .player_entity(id(2))
        .unwrap();
    app.world_mut()
        .entity_mut(player)
        .insert(MoveAbilities::default());
    command(&mut app, host, "grant 2 mossholm.fly 1");
    app.update();
    assert!(app.world().get::<MoveAbilities>(player).unwrap().fly);
    // The minute passes: its end moved to the past, no command sent.
    {
        let mut rights = app.world_mut().get_mut::<Rights>(guest).unwrap();
        rights.until_ms = Some(1);
    }
    {
        let mut stored = app.world_mut().get_mut::<StoredRights>(guest).unwrap();
        stored.0.capabilities[0].expires_ms = Some(1);
    }
    app.update();
    assert!(
        !app.world().get::<MoveAbilities>(player).unwrap().fly,
        "still flying after the grant's end"
    );
}

/// Review: a LAN guest's session grant of mossholm.fly also ends at its end, without a command
/// (the ended rights merge the session's grants).
#[test]
fn an_ended_session_fly_grant_stops_the_flight() {
    use game_sim::MoveAbilities;

    // Cheats allowed before anyone's rights are computed: the host holds mossholm.fly.
    let mut app = app();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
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
    app.add_systems(
        Update,
        crate::session::follow_rights
            .in_set(crate::schedule::ServerSet::Commands)
            .after(crate::commands::dispatch_commands),
    );
    let player = app
        .world()
        .resource::<Sessions>()
        .player_entity(id(3))
        .unwrap();
    app.world_mut()
        .entity_mut(player)
        .insert(MoveAbilities::default());
    assert_eq!(
        command(&mut app, host, "grant 3 mossholm.fly 1"),
        done("mossholm.grant.done.session", &["3", "mossholm.fly"])
    );
    // A session role too: it must outlive the grant's end (the end merges the session).
    command(&mut app, host, "role 3 moderator");
    app.update();
    assert!(app.world().get::<MoveAbilities>(player).unwrap().fly);
    {
        let mut rights = app.world_mut().get_mut::<Rights>(guest).unwrap();
        rights.until_ms = Some(1);
    }
    {
        let mut session = app.world_mut().get_mut::<SessionGrants>(guest).unwrap();
        session.0.capabilities[0].expires_ms = Some(1);
    }
    app.update();
    assert!(!app.world().get::<MoveAbilities>(player).unwrap().fly);
    assert_eq!(rights(&app, guest).role, MODERATOR, "the session role kept");
}
