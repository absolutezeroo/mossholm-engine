//! The server's schedules order every pair of our systems that touch the same data: a new
//! system that races another (which one runs first left to the executor) fails here, not in
//! a game. Pairs between library systems alone (Bevy, lightyear) are theirs to order.

use bevy::prelude::*;
use game_server::{ServerPlugin, publish_metrics};

#[test]
fn the_server_schedules_have_no_ambiguity_involving_our_systems() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ServerPlugin));
    // What the `game` binary adds on top of the plugin (its sink is the mailbox to its client).
    publish_metrics(&mut app, |_| {});
    app.finish();
    app.cleanup();
    let found = game_sim::ambiguities(&mut app, &["game_"]).unwrap();
    let listed: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert!(
        found.is_empty(),
        "order these systems (`before`/`after`), or `ambiguous_with` with the reason the order \
         does not matter:\n{}",
        listed.join("\n")
    );
}
