//! The block inspector end to end: the real server
//! and two clients in one process. The client's prediction and the server's answer are kept
//! apart; the server's own reason reaches a client only through the in-process mailbox the
//! `game` binary installs for its host (`game_server::publish_edit_decisions` into
//! `edit_decisions`), here bridged by hand for client 0, as `game::integrated` does.

use bevy::prelude::*;
use game_protocol::Edit;
use game_server::HostLink;
use game_sim::Blocks;
use game_voxel::{BlockPos, Cell};

use super::edits::Game;
use crate::debug::block_reports::{BlockReport, BlockReports, block_reports_feed};
use crate::debug::inspector::InspectorStatus;
use crate::net::edit_decisions::{ObservedCell, ServerEditDecision, edit_decisions_feed};
use crate::net::edit_trace::{EditTrace, ServerAnswer, TracedEdit};

/// About 2 blocks from the spawn eye.
const NEAR: BlockPos = BlockPos::new(2, 0, 0);
/// 20 blocks away: the client predicts the break, the server refuses it (out of reach).
const FAR: BlockPos = BlockPos::new(20, 0, 0);

/// A game whose client 0 is the server's host and gets its decisions, as in single player.
fn single_player_game() -> Game {
    let mut game = Game::new();
    let host = game.server_link(1);
    game.server.world_mut().entity_mut(host).insert(HostLink);
    let (mut publisher, feed) = edit_decisions_feed();
    // `game::integrated::host_decision`'s conversion.
    game_server::publish_edit_decisions(&mut game.server, move |decision| {
        if decision.host {
            publisher.publish(ServerEditDecision {
                seq: decision.seq,
                refusal: decision.refusal.map(|refusal| refusal.to_string()),
                observed: decision.observed.map(|observed| ObservedCell {
                    pos: observed.pos,
                    cell: observed.cell,
                    revision: observed.revision.map(|revision| revision.0),
                }),
            });
        }
    });
    game.clients[0].0.insert_resource(feed);
    game
}

fn traced(game: &Game, i: usize) -> Vec<TracedEdit> {
    game.clients[i]
        .0
        .world()
        .resource::<EditTrace>()
        .entries()
        .cloned()
        .collect()
}

/// A refused break: predicted, "unknown" until the ack, then refused with the server's cell;
/// the host learns the reason, typed by the server (out of reach, so it read no cell), and
/// the other client, which gets no decisions, still says the reason was not sent. An accepted
/// break then carries what the server read when it decided.
#[test]
fn the_host_learns_why_the_server_refused_and_others_do_not() {
    let mut game = single_player_game();
    let stone = Cell::single(game.stone);
    game.edit(0, Edit::Break { block: FAR });
    let [first] = traced(&game, 0).try_into().expect("one edit traced");
    assert_eq!(first.seq, Some(0));
    assert_eq!(
        first.answer,
        ServerAnswer::Awaiting,
        "unknown before the ack"
    );
    assert_eq!(first.held_revision, Some(0));
    assert!(first.prediction.is_ok(), "the client's rules accept it");

    game.step_until(|game| {
        traced(game, 0)
            .first()
            .is_some_and(|edit| edit.confirmed.is_some() && edit.answer != ServerAnswer::Awaiting)
    });
    let [first] = traced(&game, 0).try_into().expect("one edit traced");
    assert_eq!(
        first.answer,
        ServerAnswer::Rejected {
            pos: FAR,
            actual: stone
        }
    );
    let confirmed = first
        .confirmed
        .clone()
        .expect("the host's decision arrived");
    assert_eq!(
        confirmed.refusal,
        Some(game_server::EditRejection::OutOfReach(FAR).to_string())
    );
    assert_eq!(
        confirmed.observed, None,
        "refused before the reach: no cell read"
    );
    // The overlay's and `game/status`'s words.
    let inspector = {
        let world = game.clients[0].0.world();
        InspectorStatus::gather(
            world.resource(),
            world.resource::<Blocks>(),
            None,
            Some(world.resource::<EditTrace>()),
            None,
        )
    };
    let server = &inspector.edits[0].server;
    assert!(server.contains("reason: block"), "{server}");
    assert!(server.contains("out of reach"), "{server}");

    // The other client is not the host: its refusal's reason stays unknown.
    game.edit(1, Edit::Break { block: FAR });
    game.step_until(|game| {
        traced(game, 1)
            .first()
            .is_some_and(|edit| edit.answer != ServerAnswer::Awaiting)
    });
    let [other] = traced(&game, 1).try_into().expect("one edit traced");
    assert_eq!(other.confirmed, None);

    // Accepted, after the cooldown: what the server read when it decided.
    for _ in 0..game_sim::EDIT_COOLDOWN_TICKS {
        game.step();
    }
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| {
        traced(game, 0)
            .last()
            .is_some_and(|edit| edit.confirmed.is_some() && edit.answer == ServerAnswer::Accepted)
    });
    let accepted = traced(&game, 0).pop().expect("two edits traced");
    assert_eq!(accepted.seq, Some(1));
    assert_eq!(
        accepted.confirmed,
        Some(ServerEditDecision {
            seq: 1,
            refusal: None,
            observed: Some(ObservedCell {
                pos: NEAR,
                cell: stone,
                revision: Some(0),
            }),
        })
    );
}

/// The host asks why the block it aims at did what it did, and gets the server's words: the break it
/// just made there. Without the overlay it asks nothing.
#[test]
fn the_host_sees_why_the_block_it_aims_at_changed() {
    use crate::debug::overlay::OverlayState;
    use crate::debug_options::shown::{Shown, When};
    use crate::player::aim::TargetedBlock;

    let mut game = single_player_game();
    let (mut wanted, publisher, reports) = block_reports_feed();
    // `game::integrated`'s wiring.
    game_server::publish_block_reports(
        &mut game.server,
        move || wanted.read(),
        move |report| {
            publisher.publish(BlockReport {
                pos: report.pos,
                lines: report.lines,
                light: report.light,
            });
        },
    );
    let lines = |game: &Game| {
        let world = game.clients[0].0.world();
        world.resource::<BlockReports>().lines(NEAR).to_vec()
    };
    let client = &mut game.clients[0].0;
    // As a plugin it would come too late: the app is finished.
    crate::debug::block_reports::plugin(client);
    client.insert_resource(reports);
    client.insert_resource(TargetedBlock(Some(game_voxel::raycast::RayHit {
        block: NEAR,
        face: Some(game_voxel::Face::PosY),
        point: [2.5, 1.0, 0.5],
        distance: 1.0,
    })));
    client.insert_resource(OverlayState::default());
    client.insert_resource(Shown {
        inspector: When::WithF3,
        ..Shown::default()
    });
    for _ in 0..30 {
        game.step();
    }
    assert!(lines(&game).is_empty(), "the overlay is hidden");
    let client = &mut game.clients[0].0;
    client.world_mut().resource_mut::<OverlayState>().shown = true;
    game.step_until(|game| !lines(game).is_empty());
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| {
        let said = lines(game);
        said.iter()
            .any(|line| line.contains("broken by a player: it is gone"))
    });
}

/// A click the client's own rules refuse is traced as not sent, and sends nothing.
#[test]
fn a_local_refusal_is_traced_and_never_sent() {
    let mut game = Game::new();
    // Air above the floor: nothing to break.
    game.edit(
        0,
        Edit::Break {
            block: BlockPos::new(2, 5, 0),
        },
    );
    assert_eq!(game.pending(0), 0, "nothing sent");
    let [refused] = traced(&game, 0).try_into().expect("one edit traced");
    assert_eq!(refused.seq, None);
    assert_eq!(refused.answer, ServerAnswer::NotSent);
    assert_eq!(refused.prediction, Err(game_sim::EditError::BreakAir));
}

/// A placement goes through the traced resolver (`game_sim::try_edit_traced`) when the trace
/// is on, every step kept, and is accepted; a client whose trace is off (capacity 0) records
/// nothing and still sends its edit.
#[test]
fn a_placement_keeps_its_resolver_steps_and_an_off_trace_records_nothing() {
    use game_sim::{Obstruction, PlaceBranch, PlaceStep};
    use game_voxel::Face;

    let mut game = Game::new();
    game.clients[1]
        .0
        .insert_resource(EditTrace::with_capacity(0));
    let above = BlockPos::new(NEAR.x, 1, NEAR.z);
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: game.stone,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    let [placed] = traced(&game, 0).try_into().expect("one edit traced");
    assert!(placed.steps.contains(&PlaceStep::Destination {
        branch: PlaceBranch::Beside,
        pos: above,
        before: Cell::single(game_voxel::BlockId::AIR),
    }));
    assert_eq!(
        placed.steps.last(),
        Some(&PlaceStep::Players(Obstruction::Free))
    );
    game.step_until(|game| {
        traced(game, 0)
            .first()
            .is_some_and(|edit| edit.answer == ServerAnswer::Accepted)
    });

    game.edit(
        1,
        Edit::Break {
            block: BlockPos::new(3, 0, 0),
        },
    );
    assert_eq!(game.pending(1), 1, "sent all the same");
    assert!(traced(&game, 1).is_empty(), "nothing recorded");
}
