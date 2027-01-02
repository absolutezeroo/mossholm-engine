//! The server's schedules order every pair of our systems that touch the same data: a new
//! system that races another (which one runs first left to the executor) fails here, not in
//! a game. Pairs between library systems alone (Bevy, lightyear) are theirs to order.

use std::collections::BTreeSet;

use bevy::ecs::schedule::SystemKey;
use bevy::prelude::*;
use game_server::{PackScript, ServerPlugin, ServerSet, insert_scripts, publish_metrics};

/// The server's app as the `game` binary and the dedicated server build it, not run yet.
fn server_app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, ServerPlugin));
    // What the `game` binary adds on top of the plugin (its sink is the mailbox to its client).
    publish_metrics(&mut app, |_| {});
    // What a pack with a script adds (ADR 0050).
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: "blocks.on_broken(function() end)".to_owned(),
        data_version: 0,
        realms: false,
    };
    insert_scripts(&mut app, &[script], &[]);
    app.finish();
    app.cleanup();
    app
}

#[test]
fn the_server_schedules_have_no_ambiguity_involving_our_systems() {
    let mut app = server_app();
    let found = game_sim::ambiguities(&mut app, &["game_"]).unwrap();
    let listed: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert!(
        found.is_empty(),
        "order these systems (`before`/`after`), or `ambiguous_with` with the reason the order \
         does not matter:\n{}",
        listed.join("\n")
    );
}

/// The blocks are a realm's (`RealmBlocks`). The client has them as a resource, so a system that asks for
/// `Option<Res<VoxelWorld>>` compiles here too, and would do nothing: a type that a built schedule asks for is
/// known to the world.
#[test]
fn no_system_of_the_server_asks_for_the_blocks_as_a_resource() {
    let mut app = server_app();
    game_sim::ambiguities(&mut app, &["game_"]).unwrap();
    assert!(app.world().component_id::<game_sim::VoxelWorld>().is_none());
}

/// Every `Update` system of the server is in a stage of the tick ([`ServerSet`]): the order
/// between domains is written once (`src/schedule.rs`), never as one module naming another's
/// systems.
#[test]
fn every_update_system_of_the_server_is_in_a_stage() {
    let mut app = server_app();
    let unstaged = app.world_mut().schedule_scope(Update, |world, schedule| {
        if let Err(error) = schedule.initialize(world) {
            panic!(
                "Update does not build: {}",
                error.to_string(schedule.graph(), world)
            );
        }
        let graph = schedule.graph();
        let staged: BTreeSet<SystemKey> = ServerSet::ALL
            .iter()
            .flat_map(|stage| {
                graph
                    .systems_in_set(stage.intern())
                    .into_iter()
                    .flatten()
                    .copied()
            })
            .collect();
        // The built schedule's systems: a build moves them out of the graph.
        let Ok(systems) = schedule.systems() else {
            panic!("Update is not built");
        };
        let mut unstaged: Vec<String> = systems
            .filter(|(key, _)| !staged.contains(key))
            .map(|(_, system)| system.name().to_string())
            .filter(|name| name.starts_with("game_server::"))
            .collect();
        unstaged.sort();
        unstaged
    });
    assert!(
        unstaged.is_empty(),
        "put these `Update` systems in a stage (`.in_set(ServerSet::...)`):\n{}",
        unstaged.join("\n")
    );
}

/// Rights whose grants ended are gone before anything judges with them: the edits (edit
/// rights), the command dispatcher and `follow_rights` (abilities) run after `end_grants`. Each
/// pair touches `Rights`, so the ambiguity test above proves it is ordered; the built schedule's
/// order (a topological order) gives the direction.
#[test]
fn ended_grants_are_gone_before_anything_judges_with_rights() {
    let mut app = server_app();
    let order: Vec<String> = app.world_mut().schedule_scope(Update, |world, schedule| {
        if let Err(error) = schedule.initialize(world) {
            panic!(
                "Update does not build: {}",
                error.to_string(schedule.graph(), world)
            );
        }
        let Ok(systems) = schedule.systems() else {
            panic!("Update is not built");
        };
        systems
            .map(|(_, system)| system.name().to_string())
            .collect()
    });
    let at = |name: &str| {
        order
            .iter()
            .position(|system| system == name)
            .unwrap_or_else(|| panic!("{name} is not in Update"))
    };
    let end_grants = at("game_server::commands::end_grants");
    for later in [
        "game_server::edit::systems::apply_edit_requests",
        "game_server::commands::dispatch_commands",
        "game_server::joining::abilities::follow_rights",
    ] {
        assert!(end_grants < at(later), "end_grants must run before {later}");
    }
}
