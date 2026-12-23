//! The whole client's schedules, assembled as `build_app` does but without a window nor a GPU.

use std::collections::BTreeSet;

use bevy::asset::AssetEventSystems;
use bevy::ecs::schedule::{ScheduleLabel, SystemKey};
use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::{RenderCreation, WgpuSettings};
use bevy::winit::WinitPlugin;

use super::ClientSet;
use crate::content;
use crate::settings::ClientSettings;

/// The windowed client, not run yet. Without a GPU there is no render sub-app: its schedules
/// are not looked at.
fn windowed_app() -> App {
    let content_dir = content::default_content_dir();
    let platform = DefaultPlugins
        .set(crate::asset_plugin(&content_dir))
        .set(RenderPlugin {
            render_creation: RenderCreation::Automatic(Box::new(WgpuSettings {
                backends: None,
                ..default()
            })),
            ..default()
        })
        // Its event loop must be made on the main thread; a test runs on another.
        .disable::<WinitPlugin>()
        // One logger per process.
        .disable::<LogPlugin>();
    let mut app = crate::assemble(
        ClientSettings::from_env(&|_| None).unwrap(),
        content::load_block_textures(&content_dir).unwrap(),
        content::load_player_character(&content_dir).unwrap(),
        content::load_pack_options(&content_dir).unwrap(),
        platform,
        // The `game` binary's way, which adds a system of ours.
        crate::stop::StopRequests::Flag(std::sync::Arc::default()),
    );
    app.finish();
    app.cleanup();
    app
}

/// The library systems that take the whole `World` (the network's receive and the rollback):
/// every unordered `PreUpdate` system conflicts with them on paper.
const EXCLUSIVE_LIBRARY_SYSTEMS: [&str; 2] = [
    "bevy_replicon::client::receive_replication",
    "lightyear_prediction::rollback::run_rollback",
];

/// Our `PreUpdate` systems whose order against [`EXCLUSIVE_LIBRARY_SYSTEMS`] does not matter,
/// one by one so that a new one is looked at. The keys, chords and decision counters are read by
/// no replicated component nor replayed tick. `validate_inputs` and `mark_local_input` handle
/// the inputs' own components (`game_net`). The handshake does install and remove the `Blocks`
/// the replayed ticks read, but no predicted player exists before the first, and the second
/// happens once the link is lost: there is nothing to replay.
const INDIFFERENT_TO_THE_LIBRARY: [&str; 12] = [
    "game_client::console::open_console",
    "game_client::console::swallow_keys",
    "game_client::debug::chord::read_chords",
    "game_client::debug::edit_decisions::read_edit_decisions",
    "game_client::input::label::learn_labels",
    "game_client::menu::options::keys::capture_key",
    "game_client::menu::options::leave_on_escape",
    "game_client::menu::pause::toggle_pause",
    "game_client::net::pre_game::answer_pre_game",
    "game_client::net::pre_game::follow_phase",
    "game_net::input::validate_inputs",
    "game_net::input::mark_local_input",
];

/// The two systems of `bevy_enhanced_input` that write the actions' values and send their events:
/// they ask for whole entities, so they conflict on paper with every `PreUpdate` system, but
/// touch only the actions' own entities, which none of [`INDIFFERENT_TO_THE_LIBRARY`] reads.
fn applies_actions(system: &str) -> bool {
    system.contains("bevy_enhanced_input::action::fns::ActionFns")
        && (system.ends_with("(in set Apply)") || system.ends_with("(in set Trigger)"))
}

/// Whether `found` is one of the documented pairs above.
fn is_indifferent(found: &game_sim::Ambiguity) -> bool {
    let names = |list: &[&str]| {
        found.systems.iter().any(|system| {
            // Bevy appends the sets: `path::system (in set X)`.
            let path = system.split(' ').next().unwrap_or_default();
            list.contains(&path)
        })
    };
    let library = found.data.is_empty() && names(&EXCLUSIVE_LIBRARY_SYSTEMS)
        || found.systems.iter().any(|system| applies_actions(system));
    found.schedule == "PreUpdate" && library && names(&INDIFFERENT_TO_THE_LIBRARY)
}

/// A new system that races another (which one runs first left to the executor) fails here, not
/// in a game. Bevy hides conflicts on `Assets<T>` (`init_asset` allows them) and a system's
/// deferred `Commands` are not data it touches: those orders need a test of their own, as below.
#[test]
fn the_client_schedules_have_no_ambiguity_involving_our_systems() {
    let mut app = windowed_app();
    let listed: Vec<String> = game_sim::ambiguities(&mut app, &["game_"])
        .unwrap()
        .into_iter()
        .filter(|found| !is_indifferent(found))
        .map(|found| found.to_string())
        .collect();
    assert!(
        listed.is_empty(),
        "order these systems (`before`/`after`), or `ambiguous_with` with the reason the order \
         does not matter:\n{}",
        listed.join("\n")
    );
}

/// The systems of the built `label` in their running order, each with whether it is in a stage.
fn running_order(app: &mut App, label: impl ScheduleLabel) -> Vec<(String, bool)> {
    app.world_mut().schedule_scope(label, |world, schedule| {
        schedule.initialize(world).unwrap();
        let graph = schedule.graph();
        let staged: BTreeSet<SystemKey> = ClientSet::ALL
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
        schedule
            .systems()
            .unwrap()
            .map(|(key, system)| (system.name().to_string(), staged.contains(&key)))
            .collect()
    })
}

/// `Update`'s systems of this crate.
fn update_systems(app: &mut App) -> Vec<(String, bool)> {
    let mut systems = running_order(app, Update);
    systems.retain(|(name, _)| name.contains("game_client::"));
    systems
}

#[test]
fn every_update_system_of_the_client_is_in_a_stage() {
    let systems = update_systems(&mut windowed_app());
    assert!(!systems.is_empty());
    let unstaged: Vec<&str> = systems
        .iter()
        .filter(|(_, staged)| !staged)
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(
        unstaged.is_empty(),
        "put these `Update` systems in a stage (`.in_set(ClientSet::...)`):\n{}",
        unstaged.join("\n")
    );
}

/// What the server sent is applied, lit, meshed, then measured and shown, all in one frame: a
/// chunk is queued the frame it arrives, and a falling structure starts the frame it is told.
#[test]
fn an_arrival_reaches_the_scene_in_its_frame() {
    let systems = update_systems(&mut windowed_app());
    let at = |name: &str| {
        systems
            .iter()
            .position(|(system, _)| system.strip_prefix("game_client::") == Some(name))
            .unwrap_or_else(|| panic!("{name} is not in Update"))
    };
    for path in [
        &[
            "net::world_sync::apply_world_messages",
            "terrain::light::apply_light_results",
            "terrain::meshing::run_meshing",
            "debug::diagnostics::measure",
            "debug::overlay::update_text",
        ][..],
        &[
            "terrain::far::inbox::apply_far_messages",
            "terrain::far::meshing::run_far_meshing",
        ],
        &[
            "net::world_sync::apply_world_messages",
            "terrain::fall::spawn_falls",
            "terrain::fall::columns::spawn_drops",
        ],
        &[
            "net::world_sync::apply_world_messages",
            "terrain::fall::columns::land_drops",
            "terrain::light::apply_light_results",
            "terrain::fall::columns::animate_drops",
        ],
        &[
            "net::world_sync::apply_world_messages",
            "console::read_replies",
        ],
    ] {
        for pair in path.windows(2) {
            assert!(at(pair[0]) < at(pair[1]), "{} before {}", pair[0], pair[1]);
        }
    }
}

/// Whether `PostUpdate` still builds when the asset events are told to run before `writer`.
fn asset_events_may_run_before<M>(writer: impl IntoSystemSet<M>) -> bool {
    let mut app = windowed_app();
    app.configure_sets(PostUpdate, AssetEventSystems.before(writer));
    app.world_mut()
        .schedule_scope(PostUpdate, |world, schedule| schedule.initialize(world))
        .is_ok()
}

/// The renderer uploads a buffer when an asset event names it: written after the events went
/// out, the held light would trail the player by a frame. The conflict is on `Assets<T>`, which
/// the ambiguity test cannot see, and the order a build happens to pick proves nothing: the
/// opposite order is asked for, which is a cycle only when ours is declared.
#[test]
fn the_buffers_written_in_post_update_are_uploaded_in_their_frame() {
    // Asking for an order is not in itself an error.
    assert!(asset_events_may_run_before(crate::shading::fog::fit_fog));
    assert!(!asset_events_may_run_before(
        crate::shading::held_light::follow_held_light
    ));
    assert!(!asset_events_may_run_before(
        crate::terrain::far::mask::write_drawn_mask
    ));
    assert!(!asset_events_may_run_before(
        crate::terrain::material::follow_tints
    ));
}
