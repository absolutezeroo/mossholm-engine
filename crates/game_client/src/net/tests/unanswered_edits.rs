//! Predicted edits the server never answers (audit CLIENT-05): it drops the requests past its
//! cap per frame without a word, and no later edit may come whose ack would end them.

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use game_protocol::{Edit, EditResult, WorldToClient};
use game_server::edit::EditLimits;
use game_sim::EDIT_COOLDOWN_TICKS;
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision};

use super::edits::Game;
use super::{Net, one_block_world, uniform};
use crate::net::connection::ConnectionSettings;
use crate::net::edit_trace::{EditTrace, ServerAnswer};
use crate::net::edits::PredictedEdits;
use crate::net::world_sync::ChunkRevisions;
use crate::player::control::{LocalEditCooldown, predict_edit};
use crate::terrain::meshing::MeshingSettings;

/// In the spawn chunk of [`Game`], about 2 blocks from the spawn eye.
const NEAR: BlockPos = BlockPos::new(2, 0, 0);
/// The one block of [`one_block_world`].
const BLOCK: BlockPos = BlockPos::new(5, 5, 5);
/// How long the client of [`waiting_net`] waits for an answer, and the steps that takes (33 ms
/// each), with some to spare.
const WAIT_MS: u64 = 500;
const WAIT_STEPS: usize = 25;

fn answer(app: &App) -> Option<ServerAnswer> {
    let trace = app.world().resource::<EditTrace>();
    trace.entries().last().map(|edit| edit.answer)
}

/// The real server drops a break without a word. Failed before: the hole stayed on that client
/// alone, until its next edit. The hole outlives the longest silence of a link that lives
/// (netcode's 3 s), then the server's block is back; the next edit goes through.
#[test]
fn an_edit_the_server_drops_is_undone() {
    /// netcode's timeout, in ticks.
    const LONGEST_SILENCE: usize = 3 * game_sim::TICK_HZ as usize;
    let mut game = Game::new();
    let stone = game.stone;
    game.server.insert_resource(EditLimits {
        max_requests_per_frame: 0,
        ..EditLimits::default()
    });
    game.edit(0, Edit::Break { block: NEAR });
    for step in 0..LONGEST_SILENCE {
        game.step();
        assert_eq!(
            Game::block(&game.clients[0].0, NEAR),
            Some(BlockId::AIR),
            "given up after {step} steps: an answer could still come"
        );
    }
    assert_eq!(answer(&game.clients[0].0), Some(ServerAnswer::Awaiting));
    game.step_until(|game| game.pending(0) == 0);
    assert_eq!(Game::block(&game.clients[0].0, NEAR), Some(stone));
    assert_eq!(Game::block(&game.server, NEAR), Some(stone));
    assert_eq!(answer(&game.clients[0].0), Some(ServerAnswer::NoAnswer));

    game.server.insert_resource(EditLimits::default());
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| game.pending(0) == 0);
    assert_eq!(answer(&game.clients[0].0), Some(ServerAnswer::Accepted));
    assert_eq!(Game::block(&game.server, NEAR), Some(BlockId::AIR));
    assert_eq!(Game::block(&game.clients[0].0, NEAR), Some(BlockId::AIR));
}

/// A client holding [`one_block_world`], which waits [`WAIT_MS`] for an answer, and its block.
fn waiting_net() -> (Net, BlockId) {
    let mut net = Net::with_client(|client| {
        client
            .init_resource::<LocalEditCooldown>()
            .insert_resource(ConnectionSettings {
                edit_answer_timeout_ms: WAIT_MS,
                ..ConnectionSettings::default()
            });
    });
    let stone = net.block("mossholm_survival:stone");
    net.send(one_block_world(stone));
    net.step_until(|net| net.client_world().block(BLOCK) == Some(stone));
    // Past the cooldown of an edit made at tick 0.
    for _ in 0..EDIT_COOLDOWN_TICKS {
        net.step();
    }
    (net, stone)
}

/// The client breaks [`BLOCK`], its first edit (`seq` 0).
fn break_block(net: &mut Net) {
    net.client
        .world_mut()
        .run_system_once_with(predict_edit, Some(Edit::Break { block: BLOCK }))
        .unwrap();
    assert_eq!(net.client_world().block(BLOCK), Some(BlockId::AIR));
    assert_eq!(pending(net), 1);
}

fn pending(net: &Net) -> usize {
    net.client.world().resource::<PredictedEdits>().pending()
}

/// The server's messages once it accepted the break.
fn accepted() -> [WorldToClient; 2] {
    [
        WorldToClient::BlockChanged {
            pos: BLOCK,
            block: BlockId::AIR,
            revision: ChunkRevision(1),
        },
        WorldToClient::EditAck {
            seq: 0,
            result: EditResult::Accepted,
        },
    ]
}

/// An answer that comes once the edit was given up leaves the client with the server's world,
/// accepted or refused.
#[test]
fn an_answer_that_comes_too_late_is_harmless() {
    for accept in [true, false] {
        let (mut net, stone) = waiting_net();
        break_block(&mut net);
        for _ in 0..WAIT_STEPS {
            net.step();
        }
        assert_eq!(pending(&net), 0);
        assert_eq!(net.client_world().block(BLOCK), Some(stone), "undone");

        let (messages, expected) = if accept {
            (accepted().to_vec(), BlockId::AIR)
        } else {
            let refused = EditResult::Rejected {
                pos: BLOCK,
                actual: stone,
                actual_second: BlockId::AIR,
                actual_fluid: BlockId::AIR,
            };
            let ack = WorldToClient::EditAck {
                seq: 0,
                result: refused,
            };
            (vec![ack], stone)
        };
        net.send(messages);
        net.step_until(|net| answer(&net.client) != Some(ServerAnswer::NoAnswer));
        assert_eq!(net.client_world().block(BLOCK), Some(expected));
        assert_eq!(pending(&net), 0);
        let revisions = net.client.world().resource::<ChunkRevisions>();
        assert!(revisions.stale().is_empty());
        assert_eq!(
            revisions.get(BLOCK.chunk()),
            Some(ChunkRevision(u32::from(accept)))
        );
    }
}

/// An answer received in time but waiting behind the chunks that came before it (the frame's
/// arrival budget) is not late: the block never comes back in between.
#[test]
fn an_answer_waiting_in_the_inbox_is_not_late() {
    let (mut net, _) = waiting_net();
    // One message a frame: the ack is applied long after the wait.
    net.client.insert_resource(MeshingSettings {
        arrival_budget_ms: 0.0,
        min_arrivals_per_frame: 1,
        ..MeshingSettings::default()
    });
    break_block(&mut net);
    let before = i32::try_from(2 * WAIT_STEPS).unwrap();
    net.send((0..before).map(|x| uniform(ChunkPos::new(10 + x, 0, 0), BlockId::AIR)));
    net.send(accepted());
    let mut steps = 0;
    while pending(&net) > 0 {
        net.step();
        steps += 1;
        assert_eq!(
            net.client_world().block(BLOCK),
            Some(BlockId::AIR),
            "undone at step {steps}"
        );
    }
    assert!(steps > WAIT_STEPS, "the ack waited: {steps} steps");
    assert_eq!(answer(&net.client), Some(ServerAnswer::Accepted));
}
