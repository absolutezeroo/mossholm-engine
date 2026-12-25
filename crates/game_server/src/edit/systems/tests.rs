//! What the edit systems read of the players.

use bevy::ecs::system::RunSystemOnce;
use game_persistence::{IdentityProvider, PlayerSession, StoredGrants};
use game_sim::BodyMotion;
use game_voxel::{BlockPos, SubBlockPos};
use lightyear::prelude::Lifetime;

use super::*;

/// Whom the blocks of `world` feel.
fn who(world: &mut World) -> Vec<PlayerId> {
    let players = world.run_system_once(|standings: Standings<'_, '_>| standings.felt());
    players
        .unwrap()
        .into_iter()
        .map(|(player, _)| player)
        .collect()
}

/// A visitor may press nothing (ADR 0041), so it opens nothing by walking either; nor does a
/// player whose link is gone, or whose rights are not known.
#[test]
fn blocks_feel_those_who_may_interact() {
    let server = ServerRights::builtin();
    let role = |name: &str| {
        let grants = StoredGrants {
            role: Some(name.to_owned()),
            capabilities: Vec::new(),
        };
        server.rights_with(IdentityProvider::DevClient, &grants, 0)
    };
    let (player, visitor) = (role("player"), role("visitor"));
    let mut world = World::new();
    // The boxes are the players' body's (ADR 0055), whatever it is.
    let body = BodyMotion {
        half_width: 700,
        height: 9000,
        ..BodyMotion::DEFAULT
    };
    world.insert_resource(Bodies::with_players(body));
    let id = |raw| PlayerId::new(raw).unwrap();
    let mut links = Vec::new();
    for (raw, rights) in [(1, Some(player)), (2, Some(visitor)), (3, None)] {
        let link = world.spawn_empty().id();
        if let Some(rights) = rights {
            world.entity_mut(link).insert(rights);
        }
        links.push((raw, Some(link)));
    }
    links.push((4, None));
    for (raw, link) in links {
        let standing = (
            SimPos(SubBlockPos::from_block(BlockPos::new(1, 2, 3))),
            SessionPlayer {
                player: id(raw),
                session: PlayerSession::FIRST,
            },
        );
        let mut entity = world.spawn(standing);
        if let Some(owner) = link {
            let lifetime = Lifetime::SessionBased;
            entity.insert(ControlledBy { owner, lifetime });
        }
    }
    assert!(who(&mut world).is_empty(), "no server rights: no one");
    world.insert_resource(server);
    assert_eq!(who(&mut world), [id(1)]);
    let at = body.aabb(SubBlockPos::from_block(BlockPos::new(1, 2, 3)));
    let boxes = world.run_system_once(|standings: Standings<'_, '_>| {
        let felt = standings.felt().into_iter().map(|(_, felt)| felt);
        (felt.collect::<Vec<_>>(), standings.bodies())
    });
    assert_eq!(boxes.unwrap(), (vec![at], vec![at; 4]));
}
