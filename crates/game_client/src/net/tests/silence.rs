//! Audit CLIENT-08: a server that stops answering is told well before the link is given up, and
//! never while it answers.

use std::time::Duration;

use bevy::prelude::{Time, Virtual};
use game_sim::TICK_DURATION;
use lightyear::prelude::Connected;

use super::edits::Game;
use crate::net::connection::ConnectionSettings;
use crate::net::silence::ServerSilence;

fn told(game: &Game) -> bool {
    let world = game.clients[0].0.world();
    world.resource::<ServerSilence>().is_long()
}

fn is_connected(game: &Game) -> bool {
    let (app, client) = &game.clients[0];
    app.world().get::<Connected>(*client).is_some()
}

fn steps_in(time: Duration) -> usize {
    time.as_nanos().div_ceil(TICK_DURATION.as_nanos()) as usize
}

#[test]
fn a_server_that_stops_answering_is_told_until_it_answers() {
    let mut game = Game::new();
    let notice = Duration::from_millis(ConnectionSettings::default().silence_notice_ms);
    for _ in 0..steps_in(notice) * 2 {
        game.step();
        assert!(!told(&game), "it answers");
    }
    // Half of it is a hiccup.
    for _ in 0..steps_in(notice / 2) {
        game.step_server_late();
        assert!(!told(&game), "a short silence");
    }
    for _ in 0..steps_in(notice / 2) {
        game.step();
        assert!(!told(&game), "it answers again");
    }
    let mut silent_steps = 0;
    while !told(&game) {
        game.step_server_late();
        silent_steps += 1;
        assert!(silent_steps <= steps_in(notice) + 5, "never told");
    }
    assert!(silent_steps + 5 >= steps_in(notice), "{silent_steps} steps");
    assert!(is_connected(&game), "told before the link is given up");
    game.step_until(|game| !told(game));
    assert!(is_connected(&game));
}

/// Failed before, now and then on a loaded machine: the silence was measured on the clock lightyear
/// slows to keep the client in step with the server, so the player was told late, or never.
#[test]
fn a_slowed_clock_does_not_delay_the_notice() {
    let mut game = Game::new();
    game.step();
    let notice = Duration::from_millis(ConnectionSettings::default().silence_notice_ms);
    for _ in 0..steps_in(notice) + 5 {
        let world = game.clients[0].0.world_mut();
        world
            .resource_mut::<Time<Virtual>>()
            .set_relative_speed(0.5);
        game.step_server_late();
    }
    assert!(told(&game));
}
