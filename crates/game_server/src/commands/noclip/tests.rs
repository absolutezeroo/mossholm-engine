//! `/noclip` headless: links with their rights, player entities with their latest input, the
//! command run as the dispatcher runs it.

use bevy::prelude::*;
use game_persistence::{IdentityKey, PlayerSession, StoredCapability, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, MoveInput, PlayerId, ReplyText};
use game_sim::PlayerInput;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use crate::roles::NOCLIP;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

/// A server app; `cheats` is the world's `allow_cheats`.
fn server_app(cheats: bool) -> App {
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = cheats;
    app
}

/// A player `raw` online through a link of `identity` holding `grants`, its latest input
/// holding `modes`: returns the link.
fn online(
    app: &mut App,
    raw: u32,
    identity: IdentityKey,
    grants: &StoredGrants,
    modes: u8,
) -> Entity {
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_with(identity.provider(), grants, 0);
    let link = app
        .world_mut()
        .spawn((rights, LinkIdentity(identity.clone())))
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
            PlayerInput(MoveInput {
                modes,
                ..MoveInput::default()
            }),
        ))
        .id();
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_online(id(raw), player);
    sessions.mark_known(identity, id(raw));
    link
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn done(key: &str) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(key, &[]))
}

fn refused_with(outcome: &CommandOutcome, key: &str) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == key
    )
}

fn unknown(outcome: &CommandOutcome) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed {
            failure: CommandFailure::UnknownCommand,
            ..
        }
    )
}

#[test]
fn the_owner_turns_noclip_on_and_off_explicitly_or_the_other_way() {
    let mut app = server_app(true);
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        &StoredGrants::default(),
        0,
    );
    assert_eq!(
        command(&mut app, host, "noclip"),
        done("mossholm.noclip.on")
    );
    assert_eq!(
        command(&mut app, host, "noclip on"),
        done("mossholm.noclip.on")
    );
    assert_eq!(
        command(&mut app, host, "noclip off"),
        done("mossholm.noclip.off")
    );
    // The latest input holds the mode: the other way is off.
    let mut app = server_app(true);
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        &StoredGrants::default(),
        MoveInput::NOCLIP,
    );
    assert_eq!(
        command(&mut app, host, "noclip"),
        done("mossholm.noclip.off")
    );
    assert_eq!(
        command(&mut app, host, "noclip on"),
        done("mossholm.noclip.on")
    );
}

#[test]
fn nobody_without_the_capability_nor_where_cheats_are_forbidden() {
    let mut app = server_app(true);
    let player = online(
        &mut app,
        2,
        IdentityKey::dev_client(2),
        &StoredGrants::default(),
        0,
    );
    assert!(unknown(&command(&mut app, player, "noclip on")));
    // The owner of a world without cheats holds no cheat.
    let mut app = server_app(false);
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        &StoredGrants::default(),
        0,
    );
    assert!(unknown(&command(&mut app, host, "noclip on")));
}

#[test]
fn noclip_without_the_right_to_fly_is_refused() {
    let mut app = server_app(true);
    let grants = StoredGrants {
        role: None,
        capabilities: vec![StoredCapability {
            name: NOCLIP.to_owned(),
            expires_ms: None,
        }],
    };
    let player = online(&mut app, 2, IdentityKey::dev_client(2), &grants, 0);
    let outcome = command(&mut app, player, "noclip on");
    assert!(
        refused_with(&outcome, "mossholm.noclip.needs_fly"),
        "{outcome:?}"
    );
    // Off works without flight (a flight grant that ended must not leave the toggle on).
    assert_eq!(
        command(&mut app, player, "noclip off"),
        done("mossholm.noclip.off")
    );
}

/// Failed before: the player was looked up by the identity alone, so a second link of an online
/// identity, which was given no player (INV-28), was answered from the first one's input.
#[test]
fn a_second_link_of_an_online_identity_has_no_noclip() {
    let mut app = server_app(true);
    let host = online(
        &mut app,
        1,
        IdentityKey::local_host(),
        &StoredGrants::default(),
        0,
    );
    let rights = app.world().get::<Rights>(host).unwrap().clone();
    let second = app
        .world_mut()
        .spawn((rights, LinkIdentity(IdentityKey::local_host())))
        .id();
    let outcome = command(&mut app, second, "noclip on");
    assert!(
        refused_with(&outcome, "mossholm.noclip.no_player"),
        "{outcome:?}"
    );
}

#[test]
fn the_console_and_a_link_without_a_player_have_no_noclip() {
    let mut app = server_app(true);
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(game_persistence::IdentityProvider::LocalHost);
    let outcome = run_as(app.world_mut(), Issuer::Console, &rights, "noclip on", 256);
    assert!(
        refused_with(&outcome, "mossholm.noclip.no_player"),
        "{outcome:?}"
    );
    let link = app
        .world_mut()
        .spawn((rights.clone(), LinkIdentity(IdentityKey::local_host())))
        .id();
    let outcome = run(app.world_mut(), link, &rights, "noclip on", 256);
    assert!(
        refused_with(&outcome, "mossholm.noclip.no_player"),
        "{outcome:?}"
    );
}
