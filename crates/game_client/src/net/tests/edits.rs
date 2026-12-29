//! End to end, in one process: the real server (`game_server::ServerPlugin`) and two real
//! clients over lightyear's in-memory transport, manual time, one `step()` = one tick on
//! every app (clients first). A predicted edit is accepted and seen by the other client, or
//! rejected and rolled back.

mod game;
mod light;
mod mining;
mod moves;
mod presses;
mod seen;
mod shapes;
mod strikes;

use game_protocol::Edit;
use game_server::ChunkMessages;
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, ChunkRevision, Face, SUB_BLOCK_UNITS, SubBlockPos};

use crate::net::world_sync::ChunkRevisions;

pub(super) use game::{ExtraClient, Game, flat_world};
use game::{FAR, NEAR};

#[test]
fn an_accepted_edit_is_seen_by_the_other_client() {
    let mut game = Game::new();
    let stone = game.stone;
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(Game::block(app, NEAR), Some(stone));
    }

    game.edit(0, Edit::Break { block: NEAR });
    // Predicted: client 0 shows it at once, before any network step.
    assert_eq!(Game::block(&game.clients[0].0, NEAR), Some(BlockId::AIR));
    assert_eq!(game.pending(0), 1);

    game.step_until(|game| Game::block(&game.clients[1].0, NEAR) == Some(BlockId::AIR));
    game.step_until(|game| game.pending(0) == 0);
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(
            Game::block(app, NEAR),
            Some(BlockId::AIR),
            "same world everywhere"
        );
    }
    // Both clients followed the chunk to revision 1; so did the server's cached message,
    // which a client connecting now would get.
    let chunk = NEAR.chunk();
    for (client, _) in &game.clients {
        let revisions = client.world().resource::<ChunkRevisions>();
        assert_eq!(revisions.get(chunk), Some(ChunkRevision(1)));
        assert!(revisions.stale().is_empty());
    }
    let cached = game
        .server
        .world()
        .resource::<ChunkMessages>()
        .revision(chunk);
    assert_eq!(cached, Some(ChunkRevision(1)));
}

#[test]
fn a_rejected_edit_is_rolled_back() {
    let mut game = Game::new();
    let stone = game.stone;
    game.edit(0, Edit::Break { block: FAR });
    assert_eq!(
        Game::block(&game.clients[0].0, FAR),
        Some(BlockId::AIR),
        "predicted"
    );

    game.step_until(|game| game.pending(0) == 0);
    assert_eq!(
        Game::block(&game.clients[0].0, FAR),
        Some(stone),
        "the server's block is back"
    );
    assert_eq!(Game::block(&game.server, FAR), Some(stone));
    assert_eq!(Game::block(&game.clients[1].0, FAR), Some(stone));
    let revisions = game.clients[0].0.world().resource::<ChunkRevisions>();
    assert_eq!(
        revisions.get(FAR.chunk()),
        Some(ChunkRevision(0)),
        "nothing changed"
    );
}

/// The reach and the boxes blocks may not enter are the body's (ADR 0055), on both sides: with a taller
/// one, that reaches farther, no block goes where its head is, and a block the ordinary player is
/// too far from breaks.
#[test]
fn another_body_edits_by_its_own_measures() {
    let mut game = Game::new();
    let (beside, head) = (BlockPos::new(1, 3, 0), BlockPos::new(0, 3, 0));
    let stone = game.stone;
    let apps = game.clients.iter_mut().map(|(app, _)| app);
    for app in apps.chain([&mut game.server]) {
        app.world_mut()
            .resource_mut::<VoxelWorld>()
            .set_block(beside, stone);
    }
    let far = Edit::Break {
        block: BlockPos::new(7, 0, 0),
    };
    let on_the_head = Edit::Place {
        against: beside,
        face: Face::NegX,
        block: stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::NegX),
    };
    let settle = |game: &mut Game| {
        game.step_until(|game| game.pending(0) == 0);
        for _ in 0..30 {
            game.step();
        }
    };

    game.edit(0, far);
    settle(&mut game);
    let far_at = far.targeted();
    assert_eq!(Game::block(&game.server, far_at), Some(stone), "too far");

    // The server's players are tall, and the clients do not know that body: it alone refuses, then
    // allows.
    let tall = crate::units::tall_body();
    let world = game.server.world_mut();
    for mut state in world.query::<&mut game_sim::BodyState>().iter_mut(world) {
        *state = tall.players();
    }
    game.server.insert_resource(tall);
    game.edit(0, on_the_head);
    assert_eq!(Game::block(&game.clients[0].0, head), Some(stone));
    settle(&mut game);
    assert_eq!(Game::block(&game.server, head), Some(BlockId::AIR));
    assert_eq!(Game::block(&game.clients[0].0, head), Some(BlockId::AIR));
    game.edit(0, far);
    settle(&mut game);
    assert_eq!(Game::block(&game.server, far_at), Some(BlockId::AIR));

    // Once a client knows, it refuses by itself: nothing is predicted, nor sent.
    game.clients[0].0.insert_resource(crate::units::tall_body());
    game.edit(0, on_the_head);
    assert_eq!(game.pending(0), 0);
    assert_eq!(Game::block(&game.clients[0].0, head), Some(BlockId::AIR));
}

/// Two clients edit the same cell in the same server frame: client 0's edit is refused (out
/// of reach), client 1's accepted. Whatever order the server reads them in, both clients end
/// with the server's block. (The server's link order decides which comes first; the
/// refused-then-accepted order is pinned by `game_server`'s
/// `a_refusal_ack_carries_the_block_after_the_whole_frame`.)
#[test]
fn a_refusal_carries_the_block_after_the_whole_frame() {
    let mut game = Game::new();
    let u = SUB_BLOCK_UNITS;
    // Client 1 stands next to FAR; client 0 stays at the spawn, out of reach.
    game.teleport(2, SubBlockPos::new((FAR.x - 1) * u + u / 2, u, u / 2));
    game.edit(0, Edit::Break { block: FAR });
    game.edit(1, Edit::Break { block: FAR });
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(
            Game::block(app, FAR),
            Some(BlockId::AIR),
            "same world everywhere"
        );
    }
}
