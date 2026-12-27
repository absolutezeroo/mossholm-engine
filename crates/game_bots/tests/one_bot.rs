//! One bot against the real server in the same process, over loopback UDP (ADR 0030, step
//! LT-4): it connects, passes the pre-game handshake, gets its player, receives chunks and
//! acknowledges exactly what it received. Manual time, one step = one tick on both apps; the
//! UDP packets are real, so waits are bounded by a wall-clock deadline.

#![expect(
    clippy::unwrap_used,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

#[path = "support/server.rs"]
mod support;

use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_bots::{BotInput, BotStats, bot_app, connect, dev_authentication, udp_transport};
use game_protocol::{MoveInput, RefusalReason};
use game_server::{ChunkStream, JoinLimits, Sessions};
use game_sim::{GameModes, SimPos, TICK_DURATION};

const DEADLINE: Duration = Duration::from_secs(60);

fn stats(bot: &App) -> BotStats {
    bot.world().resource::<BotStats>().clone()
}

/// Server: the only client's chunk stream.
fn stream(server: &mut App) -> ChunkStream {
    let world = server.world_mut();
    world.query::<&ChunkStream>().single(world).unwrap().clone()
}

/// A server and one bot connecting to it, stepped together.
struct Run {
    server: App,
    bot: App,
    now: Instant,
    deadline: std::time::Instant,
}

impl Run {
    fn new(join: JoinLimits) -> Self {
        let now = Instant::now();
        let (server, address) = support::server(now, join);
        let mut bot = bot_app();
        bot.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        connect(
            bot.world_mut(),
            dev_authentication(address, 1),
            udp_transport(address),
        )
        .unwrap();
        Self {
            server,
            bot,
            now,
            deadline: std::time::Instant::now() + DEADLINE,
        }
    }

    /// One tick on both apps, the bot first.
    fn step(&mut self) {
        self.now += TICK_DURATION;
        for app in [&mut self.bot, &mut self.server] {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(self.now));
            app.update();
        }
    }

    #[track_caller]
    fn step_until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        while !done(self) {
            assert!(
                std::time::Instant::now() < self.deadline,
                "{what}: {:?}",
                stats(&self.bot)
            );
            self.step();
        }
    }

    /// Server: the bot's player's position.
    fn server_player(&mut self) -> SimPos {
        let world = self.server.world_mut();
        *world.query::<&SimPos>().single(world).unwrap()
    }
}

#[test]
fn a_bot_plays_over_udp_and_acknowledges_exactly_what_it_received() {
    let mut run = Run::new(JoinLimits::default());
    run.step_until("the bot never played", |run| {
        stats(&run.bot).in_game && stats(&run.bot).chunks_received > 0
    });
    let seen = stats(&run.bot);
    assert!(
        seen.connected && seen.snapshot_received && seen.ready_sent,
        "{seen:?}"
    );
    assert_eq!(seen.refused, None);
    assert_eq!(run.server.world().resource::<Sessions>().online(), 1);

    // Until the server has sent everything the bot's interest holds and the bot has
    // acknowledged it all: nothing left in flight.
    run.step_until("chunks stayed in flight", |run| {
        stream(&mut run.server).chunks().in_flight_len() == 0
    });
    let on_server = stream(&mut run.server);
    let seen = stats(&run.bot);
    // Loopback loses nothing: every chunk sent was received, and acknowledged once.
    assert_eq!(seen.chunks_received, u64::from(on_server.sent), "{seen:?}");
    assert_eq!(seen.chunks_acked, seen.chunks_received);
    assert_eq!(on_server.excess_acks, 0);
}

/// The bot's input reaches the server, which simulates it: the player walks there, though
/// the bot itself never simulates (it has no `Blocks`).
#[test]
fn a_bots_input_moves_its_player_on_the_server() {
    let mut run = Run::new(JoinLimits::default());
    run.step_until("the bot never played", |run| stats(&run.bot).in_game);
    let before = run.server_player();
    run.bot.insert_resource(BotInput(MoveInput {
        yaw: 0,
        buttons: MoveInput::FORWARD,
        fly_speed: 0,
        modes: 0,
        pitch: 0,
    }));
    run.step_until("the player never moved on the server", |run| {
        let now = run.server_player().0;
        now.x != before.0.x || now.z != before.0.z
    });
}

/// A refused bot disconnects itself, as the real client does: the server cannot disconnect
/// one client (lightyear #1812), so a refused link left connected would hold a netcode slot.
#[test]
fn a_refused_bot_disconnects_itself() {
    // A one-tick pre-game timeout: the snapshot round trip cannot fit in it.
    let mut run = Run::new(JoinLimits {
        pre_game_timeout_ticks: 1,
        ..JoinLimits::default()
    });
    run.step_until("the bot was never refused", |run| {
        stats(&run.bot).refused.is_some()
    });
    assert_eq!(stats(&run.bot).refused, Some(RefusalReason::Timeout));
    run.step_until("the refused bot stayed connected", |run| {
        !stats(&run.bot).connected
    });
    assert!(!stats(&run.bot).in_game);
}

/// A bot that places blocks finds one in the content the server sends, takes a stack of it from the catalogue of
/// a mode whose blocks are free, and the server accepts those it places on the ground it walked: the flat world
/// stops nothing, so it never breaks.
#[test]
fn a_settler_bot_places_blocks_and_the_server_accepts_them() {
    use game_bots::behaviour::{Behaviour, BehaviourParams, BotRng, IntentKind, Profile};

    let mut params = BehaviourParams::default();
    params.settler.interval_ticks = 30;
    let mut run = Run::new(JoinLimits::default());
    let world = run.server.world_mut();
    // As in a load test: what is placed comes out of an inventory.
    world.remove_resource::<game_server::AsksNoInventory>();
    let mode = world.resource::<GameModes>().0.named("creative");
    assert!(mode.is_some());
    world.insert_resource(game_server::WorldMode(mode));
    run.bot.insert_resource(Behaviour::new(
        Profile::Settler,
        BotRng::for_bot(1, 0),
        &params,
    ));
    let counts = |bot: &App, kind| {
        let behaviour = bot.world().resource::<Behaviour>();
        behaviour.counts().get(kind)
    };
    run.step_until("the settler's blocks were never accepted", |run| {
        counts(&run.bot, IntentKind::EditRequest).accepted >= 3
    });
    assert_eq!(counts(&run.bot, IntentKind::EditRequest).held_back, 0);
    let taken = counts(&run.bot, IntentKind::SlotAction);
    assert_eq!((taken.sent, taken.held_back), (1, 0));
}

/// A builder bot digs under its feet on the real server: its edits are accepted, one per
/// interval, from the position prediction gives it (the bot itself never simulates).
#[test]
fn a_builder_bot_digs_and_the_server_accepts_its_edits() {
    use game_bots::behaviour::{Behaviour, BehaviourParams, BotRng, IntentKind, Profile};

    let mut params = BehaviourParams::default();
    params.builder.interval_ticks = 10;
    let mut run = Run::new(JoinLimits::default());
    run.bot.insert_resource(Behaviour::new(
        Profile::Builder,
        BotRng::for_bot(1, 0),
        &params,
    ));
    let edits = |bot: &App| {
        let behaviour = bot.world().resource::<Behaviour>();
        behaviour.counts().get(IntentKind::EditRequest)
    };
    run.step_until("the builder's edits were never accepted", |run| {
        edits(&run.bot).accepted >= 3
    });
    let edits = edits(&run.bot);
    assert!(edits.sent >= edits.accepted + edits.rejected, "{edits:?}");
    assert_eq!(edits.held_back, 0);
}
