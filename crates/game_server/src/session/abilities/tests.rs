//! Movement abilities from rights (step D5-5d): flight with `core.fly` only, at the rights'
//! quota, never where the world forbids cheats; and the system that keeps them in step with
//! the rights of changed links only.

use bevy::prelude::*;
use game_persistence::{IdentityProvider, PlayerSession, StoredCapability, StoredGrants};
use game_protocol::PlayerId;
use game_sim::{FLY_SPEED_MAX, MoveAbilities};
use lightyear::prelude::{ControlledBy, Lifetime};

use super::{follow_rights, move_abilities};
use crate::commands::{Rights, ServerRights};
use crate::roles::{ADMIN, DEFAULT_MAX_FLY_SPEED, FLY, MODERATOR};
use crate::session::SessionPlayer;

fn server(cheats_allowed: bool) -> ServerRights {
    let mut server = ServerRights::builtin();
    server.cheats_allowed = cheats_allowed;
    server
}

fn stored(role: Option<&str>, grants: &[&str]) -> StoredGrants {
    StoredGrants {
        role: role.map(str::to_owned),
        capabilities: grants
            .iter()
            .map(|name| StoredCapability {
                name: (*name).to_owned(),
                expires_ms: None,
            })
            .collect(),
    }
}

fn abilities_of(
    server: &ServerRights,
    provider: IdentityProvider,
    grants: &StoredGrants,
) -> MoveAbilities {
    move_abilities(server, &server.rights_with(provider, grants, 0))
}

fn flying(max_fly_speed: i8) -> MoveAbilities {
    MoveAbilities {
        fly: true,
        max_fly_speed,
        noclip: false,
    }
}

/// In a world that allows cheats: the owner flies at every level, an admin too (its role's
/// quota), a player only with a grant of `core.fly`, at its role's quota; without it, the
/// default abilities whatever the quota.
#[test]
fn flight_comes_with_core_fly_at_the_rights_quota() {
    let server = server(true);
    let none = StoredGrants::default();
    assert_eq!(
        abilities_of(&server, IdentityProvider::LocalHost, &none),
        flying(FLY_SPEED_MAX),
        "the owner"
    );
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(Some(ADMIN), &[])
        ),
        flying(FLY_SPEED_MAX),
        "admin's quota"
    );
    assert_eq!(
        abilities_of(&server, IdentityProvider::DevClient, &none),
        MoveAbilities::default(),
        "the default role does not fly"
    );
    assert_eq!(
        abilities_of(&server, IdentityProvider::LanDevice, &stored(None, &[FLY])),
        flying(DEFAULT_MAX_FLY_SPEED),
        "a grant, at the default role's quota"
    );
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(Some(MODERATOR), &[FLY])
        ),
        flying(DEFAULT_MAX_FLY_SPEED),
        "a grant, at the moderator's quota"
    );
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(Some(MODERATOR), &["core.kick"])
        ),
        MoveAbilities::default(),
        "another capability gives no flight"
    );
}

/// Flying is a cheat: where the world forbids cheats nobody flies, the owner, an admin and a
/// player granted `core.fly` included.
#[test]
fn nobody_flies_where_the_world_forbids_cheats() {
    let server = server(false);
    for (provider, grants) in [
        (IdentityProvider::LocalHost, StoredGrants::default()),
        (IdentityProvider::DevClient, stored(Some(ADMIN), &[])),
        (IdentityProvider::DevClient, stored(None, &[FLY])),
    ] {
        assert_eq!(
            abilities_of(&server, provider, &grants),
            MoveAbilities::default(),
            "{provider:?} {grants:?}"
        );
    }
}

/// A link and the player it controls, with the default abilities.
fn link_and_player(app: &mut App, raw: u32, rights: Rights) -> (Entity, Entity) {
    let link = app.world_mut().spawn(rights).id();
    let player = app
        .world_mut()
        .spawn((
            SessionPlayer {
                player: PlayerId::new(raw).unwrap(),
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
            MoveAbilities::default(),
        ))
        .id();
    (link, player)
}

/// `follow_rights` sets the abilities of the player whose link's rights changed, at once, and
/// looks at no other: a player whose rights did not change keeps what it has.
#[test]
fn abilities_follow_the_rights_of_changed_links_only() {
    let mut app = App::new();
    app.insert_resource(server(true))
        .add_systems(Update, follow_rights);
    let (guest, granted) = {
        let server = app.world().resource::<ServerRights>();
        (
            server.rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0),
            server.rights_with(IdentityProvider::DevClient, &stored(None, &[FLY]), 0),
        )
    };
    let (changing, changing_player) = link_and_player(&mut app, 1, guest.clone());
    let (_, still_player) = link_and_player(&mut app, 2, guest.clone());
    app.update();
    let abilities = |app: &App, player| *app.world().get::<MoveAbilities>(player).unwrap();
    assert_eq!(abilities(&app, changing_player), MoveAbilities::default());
    // A value the system must not touch while its link's rights stay as they are.
    let untouched = flying(-1);
    *app.world_mut()
        .get_mut::<MoveAbilities>(still_player)
        .unwrap() = untouched;

    *app.world_mut().get_mut::<Rights>(changing).unwrap() = granted;
    app.update();
    assert_eq!(
        abilities(&app, changing_player),
        flying(DEFAULT_MAX_FLY_SPEED),
        "granted: flies at once"
    );
    assert_eq!(abilities(&app, still_player), untouched, "rights unchanged");

    // Inserted again (a grant that ended is computed again that way): revoked at once.
    app.world_mut().entity_mut(changing).insert(guest);
    app.update();
    assert_eq!(abilities(&app, changing_player), MoveAbilities::default());
}
