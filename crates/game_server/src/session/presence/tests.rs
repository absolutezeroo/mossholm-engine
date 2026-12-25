//! The condition itself; `tests/connection/lifecycle.rs` drives it with a client that comes and goes.

use bevy::ecs::system::RunSystemOnce;
use game_protocol::PlayerId;

use super::*;

#[test]
fn time_passes_while_someone_plays_or_where_the_server_says_so() {
    let passes = |runs_when_empty, players: u32| {
        let mut world = World::new();
        world.insert_resource(WorldLimits {
            world_clock_runs_when_empty: runs_when_empty,
            ..WorldLimits::default()
        });
        let mut sessions = Sessions::default();
        for id in 1..=players {
            sessions.mark_online(PlayerId::new(id).unwrap(), Entity::PLACEHOLDER);
        }
        world.insert_resource(sessions);
        world.run_system_once(time_passes).unwrap()
    };
    assert!(!passes(false, 0), "nobody plays");
    assert!(passes(false, 1));
    assert!(passes(false, 2));
    assert!(passes(true, 0), "the server's choice");
    assert!(passes(true, 1));
    assert!(!WorldLimits::default().world_clock_runs_when_empty);
}
