//! End to end under a degraded network: the real server and two real clients
//! of [`Game`], every link conditioned by lightyear's `LinkConditionerConfig` (latency, jitter,
//! loss) once the clients are connected and hold the spawn area. The prediction comes to rest
//! where the server's player is, and no edit is lost.
//!
//! # Where the conditioner sits
//!
//! lightyear 0.31.0 conditions the **receiving** side: `Link::recv.conditioner`, fed by the
//! crossbeam transport's receive system (`LinkReceiver::push`). [`Game::condition_links`] puts
//! one on each client's link (what the server sends) and on the server's link of each client
//! (what that client sends).
//!
//! # Time: paced steps
//!
//! The conditioner schedules a packet at `Instant::now() + latency ± jitter` and releases it
//! once `Instant::now()` passes that instant (`LinkPlugin::apply_link_conditioner`): the wall
//! clock, not the harness's manual time (lightyear's mock clock only exists with its
//! `test_utils` feature, which this workspace does not enable). lightyear's pings, hence its
//! RTT estimate, the client's lead over the server and the resend delays, use the wall clock
//! too. So once the links are conditioned, each [`Game::step`] lasts at least one tick of wall
//! time (it sleeps the rest): this is the one place where these tests wait in real time. A
//! packet received during step `p` is then released by step `p + 1 + ceil(d / tick)`, `d` its
//! delay, whatever the machine's speed (a slow machine releases it in fewer steps, never more):
//! every step count below is an upper bound, none is asserted as a lower one.
//!
//! # Randomness
//!
//! The conditioner draws its jitter and losses from `rand::rng()`, the thread's RNG
//! (`LinkConditioner::condition_packet`): it cannot be seeded. So nothing here asserts an
//! exact position or step count. The tests assert what holds for every draw (the predicted
//! player comes to rest exactly on the server's, every edit is answered and accepted, all
//! worlds agree) within step budgets whose failure probability is stated where they are set.

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;
use game_net::{LocalInputMarker, MoveAction, MoveActionState, WriteMoveInput};
use game_protocol::{Edit, MoveInput};
use game_server::{MainState as _, WorldClock, WorldDay};
use game_sim::{EDIT_COOLDOWN_TICKS, HOUR, SimPos, SimVel, Skies, TICK_DURATION};
use game_voxel::{BlockId, BlockPos, ChunkRevision, SUB_BLOCK_UNITS};
use lightyear::prelude::{Controlled, Link, LinkConditionerConfig, Predicted};

use super::edits::Game;
use crate::net::connection::ConnectionSettings;
use crate::net::world_sync::ChunkRevisions;
use crate::skies::SkyTime;

/// Netcode id of client 0, the one that walks and edits.
pub(super) const CLIENT_ID: u64 = 1;

/// The most steps a packet with a delay of at most `latency + jitter` spends between the step
/// it is sent in and the step it is read in: one step to reach the other app (the server
/// updates after the clients), one more after its due instant (see the module doc).
fn max_delay_steps(config: &LinkConditionerConfig) -> usize {
    let delay = config.incoming_latency + config.incoming_jitter;
    let ticks = delay.as_nanos().div_ceil(TICK_DURATION.as_nanos());
    usize::try_from(ticks).unwrap() + 2
}

/// The buttons a client holds, sent as its input at every tick (yaw 0: forward is −z).
#[derive(Resource, Default)]
pub(super) struct Held(pub(super) u8);

pub(super) fn write_held(
    held: Res<'_, Held>,
    mut inputs: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>,
) {
    for mut action in &mut inputs {
        action.0 = MoveAction(MoveInput {
            yaw: 0,
            buttons: held.0,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        });
    }
}

/// Client 0's predicted player.
pub(super) fn predicted(game: &mut Game) -> (SimPos, SimVel) {
    let world = game.clients[0].0.world_mut();
    let mut players =
        world.query_filtered::<(&SimPos, &SimVel), (With<Controlled>, With<Predicted>)>();
    let (pos, vel) = players.single(world).unwrap();
    (*pos, *vel)
}

/// Client 0's player on the server: the authoritative state.
pub(super) fn authoritative(game: &mut Game) -> (SimPos, SimVel) {
    let player = game.server_player(CLIENT_ID);
    let world = game.server.world();
    (
        *world.get::<SimPos>(player).unwrap(),
        *world.get::<SimVel>(player).unwrap(),
    )
}

/// The server and both clients.
fn apps(game: &Game) -> [&App; 3] {
    [&game.server, &game.clients[0].0, &game.clients[1].0]
}

/// 100 ms ± 20 ms each way (an RTT of about 200 ms), no loss: client 0 walks forward for
/// `WALK_TICKS`, then stops. Within `CONVERGENCE_STEPS` its predicted player is at rest on
/// the exact position of the server's player, and stays there (no late correction).
#[test]
fn the_prediction_comes_to_rest_on_the_server_state_under_latency_and_jitter() {
    /// Forward input this long: about two blocks.
    const WALK_TICKS: usize = 15;
    let conditions = LinkConditionerConfig::default()
        .with_incoming_latency(Duration::from_millis(100))
        .with_incoming_jitter(Duration::from_millis(20));
    // 120 ms is at most 4 ticks: 6 steps.
    let delay = max_delay_steps(&conditions);
    // After the last forward input is written: the client's lead over the server (lightyear
    // keeps about RTT / 2 + 4 × jitter, 6 ticks here; its rollback window, 20 ticks, bounds
    // it) or, if the input comes late, its delay (6 steps); then the server's player slows
    // down to rest (ground momentum 0.668 per tick: the walking speed, 588 units per tick,
    // falls under the velocity epsilon, 8, in 11 ticks), then its last state reaches the
    // client (6 steps), which rolls back to it. 20 + 11 + 6 = 37, with margin.
    const CONVERGENCE_STEPS: usize = 60;

    let mut game = Game::new();
    game.clients[0]
        .0
        .init_resource::<Held>()
        .add_systems(FixedPreUpdate, write_held.in_set(WriteMoveInput));
    game.condition_links(&conditions);
    // Warm-up: lightyear's RTT estimate (a moving average of wall-clock samples, each at least
    // 2 × 80 ms now) takes the latency in, so the client runs ahead of the server as it would
    // on such a link.
    let rtt = |game: &Game| {
        let (app, client) = &game.clients[0];
        app.world().get::<Link>(*client).unwrap().stats.rtt
    };
    game.step_until(|game| rtt(game) >= conditions.incoming_latency);
    let (spawn, _) = authoritative(&mut game);

    game.clients[0].0.insert_resource(Held(MoveInput::FORWARD));
    for _ in 0..WALK_TICKS {
        game.step();
    }
    game.clients[0].0.insert_resource(Held(0));
    let mut converged = None;
    for step in 1..=CONVERGENCE_STEPS {
        game.step();
        let server = authoritative(&mut game);
        if server.1 == SimVel::default() && predicted(&mut game) == server {
            converged = Some((step, server.0));
            break;
        }
    }
    let Some((steps, rest)) = converged else {
        panic!(
            "not at rest on the server's state {CONVERGENCE_STEPS} steps after the input \
             stopped: predicted {:?}, server {:?}",
            predicted(&mut game),
            authoritative(&mut game)
        );
    };
    let u = SUB_BLOCK_UNITS;
    assert!(
        rest.0.z <= spawn.0.z - u,
        "walked at least a block towards −z: {rest:?} from {spawn:?}"
    );
    assert_eq!((rest.0.x, rest.0.y), (spawn.0.x, spawn.0.y), "{rest:?}");
    // Every state the server sent before has arrived by now: none moves the prediction.
    for _ in 0..2 * delay {
        game.step();
        let at_rest = (rest, SimVel::default());
        assert_eq!(authoritative(&mut game), at_rest);
        assert_eq!(
            predicted(&mut game),
            at_rest,
            "converged after {steps} steps, then corrected"
        );
    }
}

/// 50 ms ± 10 ms each way and 15 % of the packets lost, both ways: client 0 breaks
/// `TARGETS` one after the other. Each edit is acknowledged and accepted, and the server and
/// both clients end with the same blocks and chunk revisions.
///
/// One edit at a time, then past the cooldown: a resent request can arrive in the same server
/// frame as the next one, which the server's cooldown (`EDIT_COOLDOWN_TICKS`) would rightly
/// refuse; this test is about losses, not about the cooldown. Five edits stay under the token
/// bucket's burst (`game_server::edit::EDIT_BURST`, 10).
///
/// Failure probability: requests (`IntentChannel`) and answers (`WorldChannel`) are ordered
/// reliable, resent every 1.5 RTT estimates until acknowledged (lightyear's
/// `ReliableSettings::default`). With estimates near 150 ms here, that is a resend every 7
/// steps or so: the `MAX_STEPS` (600) budget of each edit runs out only if its request or its
/// answer is lost some 30 times in a row, below 2 × 0.15^30 ≈ 4e-25. Even on a machine slow
/// enough to take 300 ms a step (estimates near 1 s, a resend every 45 steps), 6 tries each:
/// about 2e-5 per edit.
#[test]
fn no_edit_is_lost_under_loss() {
    /// Floor blocks around the spawn, in reach of its eye (its body's), across
    /// three chunks, none under a player.
    const TARGETS: [BlockPos; 5] = [
        BlockPos::new(2, 0, 0),
        BlockPos::new(-2, 0, 0),
        BlockPos::new(0, 0, 2),
        BlockPos::new(0, 0, -2),
        BlockPos::new(2, 0, 2),
    ];
    let conditions = LinkConditionerConfig::default()
        .with_incoming_latency(Duration::from_millis(50))
        .with_incoming_jitter(Duration::from_millis(10))
        .with_fixed_loss(0.15);

    let mut game = Game::new();
    // The budget of each edit is `MAX_STEPS`: the client does not give its answer up before.
    game.clients[0].0.insert_resource(ConnectionSettings {
        edit_answer_timeout_ms: 60_000,
        ..ConnectionSettings::default()
    });
    let stone = game.stone;
    for pos in TARGETS {
        for app in apps(&game) {
            assert_eq!(Game::block(app, pos), Some(stone), "{pos:?}");
        }
    }
    game.condition_links(&conditions);

    for pos in TARGETS {
        game.edit(0, Edit::Break { block: pos });
        assert_eq!(game.pending(0), 1, "{pos:?}: predicted and sent");
        game.step_until(|game| game.pending(0) == 0);
        // Only an accepted edit changes the server's block; a refusal would also have put
        // the server's stone back on the client.
        assert_eq!(
            Game::block(&game.server, pos),
            Some(BlockId::AIR),
            "{pos:?}"
        );
        assert_eq!(
            Game::block(&game.clients[0].0, pos),
            Some(BlockId::AIR),
            "{pos:?}: accepted"
        );
        // The server read this request at the latest in the step before the answer arrived:
        // after these steps, the next one is past both cooldowns.
        for _ in 0..=EDIT_COOLDOWN_TICKS {
            game.step();
        }
    }

    game.step_until(|game| {
        TARGETS
            .iter()
            .all(|&pos| Game::block(&game.clients[1].0, pos) == Some(BlockId::AIR))
    });
    let mut edits_per_chunk = BTreeMap::new();
    for pos in TARGETS {
        *edits_per_chunk.entry(pos.chunk()).or_insert(0) += 1;
        for app in apps(&game) {
            assert_eq!(Game::block(app, pos), Some(BlockId::AIR), "{pos:?}");
        }
    }
    // Every block change reached both clients, in order: no gap, nothing stale.
    for (client, _) in &game.clients {
        let revisions = client.world().resource::<ChunkRevisions>();
        for (&chunk, &edits) in &edits_per_chunk {
            assert_eq!(
                revisions.get(chunk),
                Some(ChunkRevision(edits)),
                "{chunk:?}"
            );
        }
        assert!(revisions.stale().is_empty());
    }
}

/// 200 ms, give or take 100, and 5 % of the packets lost, both ways: a day moved on the server
/// reaches both clients, and the clock each follows is the server's to within the ticks a client
/// is ahead by. The day is sent once: only the reliable channel brings it (failure probability: as
/// above).
#[test]
fn two_clients_agree_on_the_hour_under_jitter_and_loss() {
    /// Two seconds: what lightyear keeps a client ahead by on such a link (half the round trip and
    /// four times the jitter), with margin.
    const AHEAD: u64 = 60;
    let conditions = LinkConditionerConfig::default()
        .with_incoming_latency(Duration::from_millis(200))
        .with_incoming_jitter(Duration::from_millis(100))
        .with_fixed_loss(0.05);
    let sky = game_content::test_support::shipped().skies;
    let moment = |game: &Game, i: usize| {
        let world = game.clients[i].0.world();
        world.resource::<SkyTime>().moment()
    };
    let mut game = Game::new();
    game.step_until(|game| [0, 1].iter().all(|&i| moment(game, i).is_some()));
    // This server's world has no sky: noon for ever. It gets one, as a command would move its hour.
    for (client, _) in &mut game.clients {
        client.insert_resource(Skies(sky.clone()));
    }
    game.condition_links(&conditions);
    let now = game.server.world().resource::<WorldClock>().ticks();
    let day = WorldDay::first(sky.world().map(|(_, rules)| rules), now);
    game.server.insert_main(day.clone());
    game.step_until(|game| {
        [0, 1]
            .iter()
            .all(|&i| moment(game, i).is_some_and(|moment| moment.hour < 11.0))
    });
    // The sky catches up, and the clients' lead settles on the link as it is now.
    for _ in 0..200 {
        game.step();
    }
    let server = game.server.world().resource::<WorldClock>().ticks();
    let hour = f64::from(day.anchor().hour(server)) / f64::from(HOUR);
    let [first, second] = [0, 1].map(|i| moment(&game, i).unwrap());
    for client in [first, second] {
        assert!(
            client.clock.abs_diff(server) <= AHEAD,
            "{client:?} {server}"
        );
        assert!(
            (f64::from(client.hour) - hour).abs() < 0.05,
            "{client:?} {hour}"
        );
    }
    let apart = first.clock.abs_diff(second.clock);
    assert!(apart <= AHEAD / 2, "{first:?} {second:?}");
}
