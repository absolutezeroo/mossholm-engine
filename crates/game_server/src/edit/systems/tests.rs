//! What the edit systems read of the players.

use bevy::ecs::system::RunSystemOnce;
use game_persistence::{IdentityProvider, PlayerSession, StoredGrants};
use game_sim::{BodyId, BodyMotion, Posture, PostureBox, Postures};
use game_voxel::{BlockId, BlockPos, Cell, ChunkStorage, SubBlockPos};
use lightyear::prelude::Lifetime;

use super::*;
use crate::world::ChunkMessages;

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

/// The box of each player is where it is, as its posture leaves it; the dead have none, and are not felt.
#[test]
fn the_dead_are_in_the_way_of_nothing() {
    let mut world = World::new();
    let low = PostureBox {
        half_width: 1000,
        height: 4000,
        eyes: 3000,
    };
    let body = BodyMotion {
        postures: Postures {
            sneaking: Some(low),
            ..Postures::default()
        },
        ..BodyMotion::DEFAULT
    };
    world.insert_resource(Bodies::with_players(body));
    let feet = |x| SubBlockPos::from_block(BlockPos::new(x, 2, 3));
    let sneaking = BodyState {
        body: BodyId(1),
        posture: Posture::Sneaking,
    };
    let id = |raw| SessionPlayer {
        player: PlayerId::new(raw).unwrap(),
        session: PlayerSession::FIRST,
    };
    world.spawn((SimPos(feet(1)), id(1)));
    world.spawn((SimPos(feet(5)), id(2), sneaking));
    world.spawn((SimPos(feet(9)), id(3), Dead::default()));
    let lowered = BodyMotion {
        half_width: low.half_width,
        height: low.height,
        ..body
    };
    let expected = vec![body.aabb(feet(1)), lowered.aabb(feet(5))];
    let boxes = world.run_system_once(|standings: Standings<'_, '_>| {
        let mut boxes = standings.bodies();
        boxes.sort_by_key(|within| within.min.x);
        boxes
    });
    assert_eq!(boxes.unwrap(), expected);
}

/// A frame is lost when the world changed and the journal was not told: settling failed on the way
/// (a caught panic), or did not run at all.
#[test]
fn a_frame_that_did_not_reach_the_journal_is_known() {
    let mut saves = ChunkSaves::default();
    let mut calm = FrameEdits::default();
    assert!(!calm.is_unjournaled(), "nothing happened");
    calm.begin_settling();
    assert!(calm.is_unjournaled(), "stopped on the way");
    calm.journal(&mut saves, 16, Tick(1));
    assert!(!calm.is_unjournaled());
    assert!(saves.accepts_edits());
    calm.begin_settling();
    assert!(
        calm.is_unjournaled(),
        "settled again, and stopped on the way"
    );

    let pos = BlockPos::new(1, 2, 3);
    let mut messages = ChunkMessages::default();
    let message = crate::chunk_data(pos.chunk(), &ChunkStorage::default()).unwrap();
    messages.0.insert(pos.chunk(), message);
    let mut changed = FrameEdits::default();
    changed.record(&mut messages, pos, [Cell::default(); 2], BlockId::AIR);
    assert!(changed.has_changes());
    assert!(changed.is_unjournaled(), "never settled");
}
