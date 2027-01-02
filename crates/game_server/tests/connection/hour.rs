//! The hour told to a client: when it enters the world, when a command moves it, and at no other
//! time.

use game_persistence::IdentityProvider;
use game_protocol::{DayTime, WorldToClient};
use game_server::MainState as _;
use game_server::{ServerRights, WorldClock, WorldDay};
use game_sim::{HOUR, Tick};

use crate::commands::{command_replies, send_command};
use crate::support::{Net, NetOptions, Received};

/// Client: what it was told of the hour so far.
fn told(net: &Net) -> Vec<DayTime> {
    let received = net.client.world().resource::<Received>();
    (received.messages.iter())
        .filter_map(|message| match message {
            WorldToClient::DayTime(time) => Some(*time),
            _ => None,
        })
        .collect()
}

/// The world's clock as the client computes it from `time` is the server's.
#[track_caller]
fn assert_the_clock_is_known(net: &Net, time: DayTime) {
    let world = net.server.world();
    let (tick, clock) = (world.resource::<Tick>().0, world.resource::<WorldClock>());
    assert!(time.running);
    let passed = u64::from(tick.wrapping_sub(time.tick));
    assert_eq!(time.clock + passed, clock.ticks());
}

#[test]
fn a_client_is_told_the_hour_as_it_enters_and_when_it_is_moved() {
    let mut net = Net::with(NetOptions {
        allow_cheats: true,
        ..NetOptions::near()
    });
    // Before any chunk.
    net.step_until(|net| net.received().1 > 0);
    let entered = told(&net);
    assert!(!entered.is_empty());
    // The clock may start only with the player: told again then, and never as time passes.
    net.step_until(|net| told(net).last().is_some_and(|time| time.running));
    let known = told(&net);
    assert!(known.len() <= 2, "{known:?}");
    net.steps(120);
    assert_eq!(told(&net), known);
    assert_the_clock_is_known(&net, known[known.len() - 1]);

    // Without the right, nothing moves.
    send_command(&mut net, 1, "time set 0");
    net.step_until(|net| command_replies(net).len() == 1);
    net.steps(5);
    assert_eq!(told(&net), known);

    let owner = net
        .server
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    send_command(&mut net, 2, "time set 18:00");
    net.step_until(|net| told(net).len() > known.len());
    let moved = told(&net)[known.len()];
    assert_the_clock_is_known(&net, moved);
    let day = net
        .server
        .world()
        .main_state::<WorldDay>()
        .unwrap()
        .anchor();
    assert_eq!((moved.day, moved.ticks), (0, day.ticks));
    let hour = day.hour(moved.clock);
    assert!(
        (18 * HOUR..18 * HOUR + HOUR / 100).contains(&hour),
        "{hour}"
    );
    net.steps(60);
    assert_eq!(told(&net).len(), known.len() + 1);
}
