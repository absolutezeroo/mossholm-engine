//! End to end, in one process (the [`Game`] harness of `edits.rs`: the real server and real
//! clients over crossbeam, manual time): what each client sees of the other player, a block
//! refused because another player stands in its cell, and one identity on two connections.

use bevy::prelude::*;
use game_net::WriteMoveInput;
use game_protocol::{Edit, MoveInput};
use game_server::edit::EditLimiter;
use game_server::{HostLink, JoinRefusal, LinkIdentity, Sessions};
use game_sim::{EDIT_COOLDOWN_TICKS, SimPos};
use game_voxel::{BlockId, BlockPos, ChunkRevision, Face, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::{
    Connected, Controlled, ControlledBy, PeerId, Predicted, RemoteId, Replicated,
};

use super::conditions::{Held, write_held};
use super::edits::{ExtraClient, Game};
use super::harness::MAX_STEPS;
use crate::app_state::AppState;
use crate::coords::sub_block_to_vec3;
use crate::net::world_sync::ChunkRevisions;
use crate::player::control::LocalPlayer;

/// Feet on the floor of the flat world, centred on the column of block (`x`, `z`).
fn feet(x: i32, z: i32) -> SubBlockPos {
    let u = SUB_BLOCK_UNITS;
    SubBlockPos::new(x * u + u / 2, u, z * u + u / 2)
}

/// Steps until `done`, which may query the apps, within [`MAX_STEPS`].
fn step_until(game: &mut Game, mut done: impl FnMut(&mut Game) -> bool) {
    for _ in 0..MAX_STEPS {
        if done(game) {
            return;
        }
        game.step();
    }
    panic!("condition not reached after {MAX_STEPS} steps");
}

/// A client: the players it received from the server, its own included.
fn received(client: &mut App) -> usize {
    let world = client.world_mut();
    world
        .query_filtered::<Entity, (With<SimPos>, With<Replicated>)>()
        .iter(world)
        .count()
}

/// A client: the feet of the players it received and neither predicts nor controls (the
/// others), as the server sent them.
fn others(client: &mut App) -> Vec<SubBlockPos> {
    let world = client.world_mut();
    world
        .query_filtered::<&SimPos, (With<Replicated>, Without<Predicted>, Without<Controlled>)>()
        .iter(world)
        .map(|pos| pos.0)
        .collect()
}

/// A client: where the one other player is drawn.
fn other_drawn(client: &mut App) -> Vec3 {
    let world = client.world_mut();
    world
        .query_filtered::<&Transform, (With<SimPos>, With<Replicated>, Without<Predicted>)>()
        .single(world)
        .unwrap()
        .translation
}

/// A client: the players it predicts, each with its feet, whether it controls it and whether
/// it is its local player.
fn predicted(client: &mut App) -> Vec<(SubBlockPos, bool, bool)> {
    let world = client.world_mut();
    world
        .query_filtered::<(&SimPos, Has<Controlled>, Has<LocalPlayer>), With<Predicted>>()
        .iter(world)
        .map(|(pos, controlled, local)| (pos.0, controlled, local))
        .collect()
}

/// Server: the feet of the player of netcode client `client_id`.
fn server_feet(game: &mut Game, client_id: u64) -> SubBlockPos {
    let player = game.server_player(client_id);
    game.server.world().get::<SimPos>(player).unwrap().0
}

/// Server: the players `link` controls.
fn players_of(game: &mut Game, link: Entity) -> usize {
    let world = game.server.world_mut();
    world
        .query::<&ControlledBy>()
        .iter(world)
        .filter(|owner| owner.owner == link)
        .count()
}

fn is_connected(client: &ExtraClient) -> bool {
    client.app.world().get::<Connected>(client.client).is_some()
}

/// Each client predicts exactly its own player (the server makes a player predicted for its
/// owner only, `game_net::replicated_player`) and gets the other one as a replicated copy.
/// Teleported on the server, player 2 reaches its new place on client 0, and client 1's
/// prediction follows the server. Client 0 draws it a little later (`net::players::smoothing`),
/// at the old place then at the new one, never on the way.
#[test]
fn each_client_sees_the_other_player_move_and_predicts_only_its_own() {
    let mut game = Game::new();
    step_until(&mut game, |game| {
        game.clients
            .iter_mut()
            .all(|(client, _)| received(client) == 2)
    });
    for (i, (client, _)) in game.clients.iter_mut().enumerate() {
        let own = predicted(client);
        assert_eq!(own.len(), 1, "client {i} predicts one player");
        let (_, controlled, local) = own[0];
        assert!(
            controlled && local,
            "client {i} predicts the player it controls"
        );
        assert_eq!(
            others(client).len(),
            1,
            "client {i}: the other is not predicted"
        );
    }

    let target = feet(5, 3);
    let before = server_feet(&mut game, 2);
    assert_ne!(target, before);
    assert_eq!(
        other_drawn(&mut game.clients[0].0),
        sub_block_to_vec3(before)
    );
    game.teleport(2, target);
    let mut places = Vec::new();
    step_until(&mut game, |game| {
        places.push(other_drawn(&mut game.clients[0].0));
        others(&mut game.clients[0].0) == [target]
            && predicted(&mut game.clients[1].0)[0].0 == target
    });
    assert_eq!(server_feet(&mut game, 2), target, "it stays there");
    step_until(&mut game, |game| {
        places.push(other_drawn(&mut game.clients[0].0));
        places.last() == Some(&sub_block_to_vec3(target))
    });
    let ends = [before, target].map(sub_block_to_vec3);
    assert!(
        places.iter().all(|place| ends.contains(place)),
        "{places:?}"
    );

    // Player 1 did not move: both clients agree with the server on it.
    let first = server_feet(&mut game, 1);
    assert_ne!(first, target);
    assert_eq!(predicted(&mut game.clients[0].0)[0].0, first);
    assert_eq!(others(&mut game.clients[1].0), [first]);
}

/// Player 2 walks; client 0 draws four frames per tick. Between two updates the player drawn
/// moves on a little at every frame, by about a frame's share of its speed, while its `SimPos`
/// is always one the server sent: the prediction of client 0's edits reads that one.
#[test]
fn another_player_moves_a_little_at_every_frame() {
    const FRAMES: u32 = 4;
    /// To reach the walking speed, and for the drawing clock to settle.
    const WARM_UP: usize = 60;
    const WATCHED: usize = 30;

    let mut game = Game::new();
    step_until(&mut game, |game| received(&mut game.clients[0].0) == 2);
    game.clients[1]
        .0
        .insert_resource(Held(MoveInput::FORWARD))
        .add_systems(FixedPreUpdate, write_held.in_set(WriteMoveInput));
    // Where the server had player 2 after each tick.
    let mut sent = Vec::new();
    for _ in 0..WARM_UP {
        game.step_in_frames(FRAMES, |_| {});
        sent.push(server_feet(&mut game, 2));
    }
    let [.., before, now] = sent[..] else {
        panic!("warmed up");
    };
    let share = (sub_block_to_vec3(before).z - sub_block_to_vec3(now).z) / FRAMES as f32;
    assert!(share > 0.02, "it walks: {before:?} to {now:?}");

    let mut last = other_drawn(&mut game.clients[0].0);
    for _ in 0..WATCHED {
        game.step_in_frames(FRAMES, |game| {
            let drawn = other_drawn(&mut game.clients[0].0);
            // The clock goes at half to twice the normal speed; a tenth more for the rounding.
            let moved = last.z - drawn.z;
            assert!(
                (0.4 * share..2.2 * share).contains(&moved),
                "a frame moved it by {moved}, its share is {share}"
            );
            last = drawn;
            let [at] = others(&mut game.clients[0].0)[..] else {
                panic!("one other player");
            };
            assert!(sent.contains(&at), "{at:?} was never sent");
        });
        sent.push(server_feet(&mut game, 2));
    }
}

/// `game_sim::try_edit` never places a block in a player's box, end to end. Player 2 is
/// moved into the cell on the server and client 0 clicks before it has seen that (a player
/// walking in while the click is in flight): its prediction places the block, the server
/// refuses it (`EditError::ObstructedByPlayer`), client 0 rolls back and client 1 never sees
/// the block. The same edit once player 2 has left is accepted: its body was the only
/// obstacle (same editor, cell and reach).
#[test]
fn a_block_is_never_placed_in_another_players_body() {
    let mut game = Game::new();
    let stone = game.stone;
    let cell = BlockPos::new(2, 1, 0);
    let place = Edit::Place {
        against: BlockPos::new(2, 0, 0),
        face: Face::PosY,
        block: stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let inside = feet(cell.x, cell.z);
    game.teleport(2, inside);
    assert!(!others(&mut game.clients[0].0).contains(&inside));
    game.edit(0, place);
    assert_eq!(
        Game::block(&game.clients[0].0, cell),
        Some(stone),
        "predicted: client 0 has not seen player 2 there yet"
    );
    assert_eq!(game.pending(0), 1);

    game.step_until(|game| game.pending(0) == 0);
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(
            Game::block(app, cell),
            Some(BlockId::AIR),
            "refused everywhere"
        );
    }
    for (client, _) in &game.clients {
        let revisions = client.world().resource::<ChunkRevisions>();
        assert_eq!(revisions.get(cell.chunk()), Some(ChunkRevision(0)));
    }
    let link = game.server_link(1);
    let limiter = game.server.world().get::<EditLimiter>(link).unwrap();
    assert_eq!((limiter.accepted, limiter.rejected), (0, 1));

    // Player 2 leaves, client 0 sees it leave and its own cooldown pass: the same edit is
    // accepted.
    let away = feet(6, 0);
    game.teleport(2, away);
    step_until(&mut game, |game| others(&mut game.clients[0].0) == [away]);
    for _ in 0..EDIT_COOLDOWN_TICKS {
        game.step();
    }
    game.edit(0, place);
    assert_eq!(Game::block(&game.clients[0].0, cell), Some(stone));
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(stone)
    });
    assert_eq!(Game::block(&game.server, cell), Some(stone));
    let limiter = game.server.world().get::<EditLimiter>(link).unwrap();
    assert_eq!((limiter.accepted, limiter.rejected), (1, 1));
}

/// One netcode client id on two connections: netcode is the first fence. Its server ignores
/// a connection request whose client id is connected (`Error::ClientIdInUse`, lightyear_netcode
/// 0.31.0 `server.rs`, `process_connection_request`), so the twin's link never gets
/// `Connected`: no `RemoteId`, no identity, no join, no player, and `Sessions` never sees it
/// (its refuse-new fence is the next test's). A fresh client id connecting at the same time is
/// the control: the twin is given as long again as the fresh client took to get its player.
#[test]
fn a_second_connection_of_a_connected_client_id_gets_no_player() {
    let mut game = Game::new();
    let mut fresh = game.extra_client(3, 6103);
    let mut twin = game.extra_client(1, 6101);
    let mut steps = 0;
    loop {
        assert!(!is_connected(&twin), "netcode let the twin connect");
        if is_connected(&fresh) && players_of(&mut game, fresh.link) == 1 {
            break;
        }
        assert!(steps < MAX_STEPS, "the fresh client got no player");
        game.step_with(&mut [&mut fresh.app, &mut twin.app]);
        steps += 1;
    }
    for _ in 0..steps {
        game.step_with(&mut [&mut fresh.app, &mut twin.app]);
        assert!(!is_connected(&twin), "netcode let the twin connect");
    }

    let world = game.server.world();
    assert!(world.get::<Connected>(twin.link).is_none());
    assert!(world.get::<RemoteId>(twin.link).is_none());
    assert!(world.get::<LinkIdentity>(twin.link).is_none());
    let sessions = world.resource::<Sessions>();
    assert_eq!(sessions.online(), 3, "clients 1, 2 and 3");
    assert_eq!(sessions.refused(), 0, "netcode refused it before any join");
    let world = game.server.world_mut();
    let ones = world
        .query::<&RemoteId>()
        .iter(world)
        .filter(|remote| remote.0 == PeerId::Netcode(1))
        .count();
    assert_eq!(ones, 1, "one connected link of client id 1");
    let first = game.server_link(1);
    assert_eq!(players_of(&mut game, first), 1);
    assert_eq!(players_of(&mut game, twin.link), 0);

    // The twin received nothing; client 0 still plays its player.
    assert_eq!(received(&mut twin.app), 0);
    let (client, entity) = &mut game.clients[0];
    assert!(client.world().get::<Connected>(*entity).is_some());
    assert_eq!(predicted(client).len(), 1);
}

/// One identity on two connected links: the `Sessions` refuse-new fence (INV-28). A
/// development client's identity is its netcode client id, which netcode already keeps to one
/// link (test above); the one way to give two connected links one identity today is the host
/// marker on both (`HostLink`: the `game` binary marks only its own link, so this is not a
/// production path but the fence that LAN devices and accounts will rely on). The first link
/// joins, the second gets no player, counted as `JoinRefusal::AlreadyOnline`, and its client
/// receives nothing: a link replicates only once its player exists (step N8-3, review; before
/// it, the refused client received every player). It is told why and goes back to the title (it
/// stayed on the loading screen for ever), while the first link keeps its player.
#[test]
fn a_second_link_of_an_online_identity_gets_no_player() {
    let mut game = Game::new();
    let mut first = game.extra_client(3, 6103);
    let mut second = game.extra_client(4, 6104);
    for link in [first.link, second.link] {
        game.server.world_mut().entity_mut(link).insert(HostLink);
    }
    let refusals = |game: &Game| {
        let sessions = game.server.world().resource::<Sessions>();
        (
            sessions.refused(),
            sessions.refused_for(JoinRefusal::AlreadyOnline),
        )
    };
    // Both handshakes done: one link joined, the other refused.
    for _ in 0..MAX_STEPS {
        if is_connected(&first) && is_connected(&second) && refusals(&game).0 > 0 {
            break;
        }
        game.step_with(&mut [&mut first.app, &mut second.app]);
    }
    assert!(is_connected(&first) && is_connected(&second));
    assert_eq!(refusals(&game), (1, 1), "the second link was refused");

    let (mut host, mut refused) = if players_of(&mut game, first.link) == 1 {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(players_of(&mut game, host.link), 1);
    assert_eq!(players_of(&mut game, refused.link), 0);
    let world = game.server.world();
    let identity = world.get::<LinkIdentity>(host.link);
    assert!(identity.is_some());
    assert_eq!(
        world.get::<LinkIdentity>(refused.link),
        identity,
        "one identity"
    );
    assert_eq!(
        world.resource::<Sessions>().online(),
        3,
        "clients 1, 2 and the host"
    );

    // The host gets the three players; the refused client none, while the same steps run.
    for _ in 0..MAX_STEPS {
        if received(&mut host.app) == 3 {
            break;
        }
        game.step_with(&mut [&mut host.app, &mut refused.app]);
    }
    assert_eq!(received(&mut host.app), 3);
    assert_eq!(
        received(&mut refused.app),
        0,
        "nothing replicated without a player"
    );
    assert!(predicted(&mut refused.app).is_empty());
    let world = refused.app.world_mut();
    let controlled = world
        .query_filtered::<Entity, With<Controlled>>()
        .iter(world)
        .count();
    assert_eq!(controlled, 0);
    let own = predicted(&mut host.app);
    assert!(matches!(own[..], [(_, true, true)]), "{own:?}");
    assert_eq!(refusals(&game), (1, 1), "refused once, never retried");

    for _ in 0..MAX_STEPS {
        if *refused.app.world().resource::<State<AppState>>().get() == AppState::Title {
            break;
        }
        game.step_with(&mut [&mut host.app, &mut refused.app]);
    }
    let notice = refused
        .app
        .world()
        .get_resource::<crate::MenuNotice>()
        .map(|notice| notice.0.clone())
        .unwrap_or_default();
    assert!(notice.contains("already in this world"), "{notice:?}");
    assert!(is_connected(&host));
    assert_eq!(players_of(&mut game, host.link), 1);
}

/// Step N8-4 (ADR 0012, decision D12; lightyear #1812): of two playing clients, one sends
/// pre-game messages out of turn until the server refuses it. It disconnects itself (the shim
/// reacts to `Refused`; the server cannot disconnect one client on 0.31.0), the server takes
/// its player away, and the other client keeps playing: still connected, its player still
/// there.
#[test]
fn a_refused_client_leaves_and_the_other_keeps_playing() {
    use game_net::PreGameChannel;
    use game_protocol::PreGameToServer;
    use lightyear::prelude::MessageSender;
    use lightyear::prelude::client::Disconnected;

    let mut game = Game::new();
    game.server_player(1);
    game.server_player(2);
    let limit = game_server::JoinLimits::default().pre_game_violation_limit;
    {
        let (app, client) = &mut game.clients[1];
        let mut sender = app
            .world_mut()
            .get_mut::<MessageSender<PreGameToServer>>(*client)
            .unwrap();
        for _ in 0..limit {
            sender.send::<PreGameChannel>(PreGameToServer::RequestSnapshot);
        }
    }
    game.step_until(|game| {
        let (app, client) = &game.clients[1];
        app.world().get::<Disconnected>(*client).is_some()
    });
    let refused_gone = |game: &mut Game| {
        let world = game.server.world_mut();
        world.query::<&ControlledBy>().iter(world).count() == 1
    };
    for _ in 0..MAX_STEPS {
        if refused_gone(&mut game) {
            break;
        }
        game.step();
    }
    assert!(
        refused_gone(&mut game),
        "the refused client's player is gone"
    );

    // The other one keeps playing.
    for _ in 0..60 {
        game.step();
    }
    let (app, client) = &game.clients[0];
    assert!(app.world().get::<Connected>(*client).is_some());
    let kept = game.server_player(1);
    assert!(game.server.world().get::<SimPos>(kept).is_some());
}
