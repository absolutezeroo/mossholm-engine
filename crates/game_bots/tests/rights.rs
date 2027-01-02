//! A commander bot against the real server: it waits for the right its command needs,
//! says which player it is, and plays once that right is given on the server's console, as
//! `cargo xtask load-test` gives it. A bot that is given nothing never tries.

#![expect(
    clippy::unwrap_used,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

#[path = "support/server.rs"]
mod support;

use std::sync::Arc;
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_bots::behaviour::{Behaviour, BehaviourParams, BotRng, IntentCounts, IntentKind, Profile};
use game_bots::{bot_app, connect, dev_authentication, udp_transport};
use game_server::{
    BlockUpdates, ConsoleInput, FlowRules, FlowUpdates, JoinLimits, MainState as _,
    OperatorConsole, ServerMetrics, ServerRights, console_channel,
};
use game_sim::TICK_DURATION;

const DEADLINE: Duration = Duration::from_secs(60);
const RIGHT: &str = "mossholm.fluid";

fn commander(index: u64) -> Behaviour {
    let mut params = BehaviourParams::default();
    params.commander.line = "pour water".to_owned();
    params.commander.interval_ticks = 20;
    params.commander.needs = vec![RIGHT.to_owned()];
    Behaviour::new(Profile::Commander, BotRng::for_bot(1, index), &params)
}

fn commands(bot: &App) -> IntentCounts {
    let behaviour = bot.world().resource::<Behaviour>();
    behaviour.counts().get(IntentKind::Command)
}

fn wants(bot: &App) -> Option<u32> {
    let behaviour = bot.world().resource::<Behaviour>();
    behaviour.wants().map(|(player, needs)| {
        assert_eq!(needs, [RIGHT.to_owned()]);
        player
    })
}

#[test]
fn only_the_bot_given_the_right_runs_its_command() {
    let mut now = Instant::now();
    let (mut server, address) = support::server(now, JoinLimits::default());
    server
        .world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
    // The flat test world comes without the content's rules: what is poured would stand still.
    let content = game_content::test_support::shipped();
    let rules = FlowRules::new(
        &content.rules.fluids,
        &content.rules.floodable,
        &content.registry,
    );
    let mut updates = server.main_state_mut::<BlockUpdates>().unwrap();
    updates.flow = FlowUpdates::new(Arc::new(rules));
    let (console, lines) = console_channel();
    server.insert_resource(OperatorConsole::new(lines, Box::new(std::io::sink())));

    let mut bots = [1, 2].map(|id| {
        let mut bot = bot_app();
        bot.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        bot.insert_resource(commander(id));
        connect(
            bot.world_mut(),
            dev_authentication(address, id),
            udp_transport(address),
        )
        .unwrap();
        bot
    });
    let deadline = std::time::Instant::now() + DEADLINE;
    let mut step = |server: &mut App, bots: &mut [App; 2]| {
        assert!(
            std::time::Instant::now() < deadline,
            "{:?}",
            bots.each_ref().map(commands)
        );
        now += TICK_DURATION;
        for app in bots.iter_mut().chain([server]) {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(now));
            app.update();
        }
    };

    while bots.iter().any(|bot| wants(bot).is_none()) {
        step(&mut server, &mut bots);
    }
    let [first, second] = bots.each_ref().map(|bot| wants(bot).unwrap());
    assert_ne!(first, second, "each says its own player");
    // Several intervals without the right: nobody tries, nothing is refused.
    let asked = bots.each_ref().map(commands);
    for _ in 0..100 {
        step(&mut server, &mut bots);
    }
    assert_eq!(bots.each_ref().map(commands), asked);
    assert!(asked.iter().all(|counts| counts.rejected == 0), "{asked:?}");
    assert_eq!(
        server
            .world()
            .resource::<ServerMetrics>()
            .counters
            .blocks
            .fluid_steps,
        0
    );

    console
        .try_send(ConsoleInput::Line(format!("grant {first} {RIGHT}")))
        .unwrap();
    while commands(&bots[0]).accepted < asked[0].accepted + 3 {
        step(&mut server, &mut bots);
    }
    let [given, other] = bots.each_ref().map(commands);
    assert_eq!((given.rejected, given.held_back), (0, 0), "{given:?}");
    assert_eq!(other, asked[1], "the other bot was given nothing");
    let flowed = server
        .world()
        .resource::<ServerMetrics>()
        .counters
        .blocks
        .fluid_steps;
    assert!(flowed > 0, "what it poured flows");
}
