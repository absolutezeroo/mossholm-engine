//! Developer tools, mostly behind the F3 modifier (Minecraft style, `reports/Debug
//! tooling.md`): a plain F3 tap toggles the text overlay, and the Debug page of the options (F3+F6) chooses
//! each line, graph, panel and view apart, never, with F3 or always ([`seen`]). F3+key runs a debug action;
//! F4 alone toggles the free camera. Keys are physical positions (`KeyCode`), so they stay put on AZERTY. In
//! single player the integrated server's metrics come in through [`server_metrics`].

pub mod block_reports;
pub mod capture;
pub mod diagnostics;
pub mod free_camera;
pub mod graph;
pub mod inspector;
mod interface;
pub mod lighting;
pub mod merging;
pub mod overlay;
mod panel;
pub mod particles;
pub mod profiler;
mod refresh;
#[cfg(feature = "debug_remote")]
pub mod remote;
pub mod seen;
pub mod server_metrics;
pub mod sounds;
pub mod status;
pub mod triangles;
pub mod views;

use bevy::{
    diagnostic::FrameTimeDiagnosticsPlugin,
    prelude::*,
    render::diagnostic::{MeshAllocatorDiagnosticPlugin, RenderDiagnosticsPlugin},
};

use crate::debug_options::{DebugAction, DebugSettings, chord};
use crate::schedule::ClientSet;
use crate::skies::looks;

/// F3+R also reads the files of the skies again, and of every other look that follows them.
fn read_looks_again(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut again: MessageWriter<'_, looks::ReadAgain>,
) {
    if DebugAction::wants_files(&mut actions) {
        again.write(looks::ReadAgain);
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<DebugSettings>()
        .add_message::<looks::ReadAgain>()
        .add_message::<DebugAction>();
    if !app.is_plugin_added::<FrameTimeDiagnosticsPlugin>() {
        let history = app.world().resource::<DebugSettings>().graph_history;
        app.add_plugins(FrameTimeDiagnosticsPlugin {
            max_history_length: history,
            // Bevy's default smoothing (120 samples), so the overlay's smoothed number does
            // not change with the graph length.
            ..default()
        });
    }
    if app.world().resource::<DebugSettings>().gpu_timings
        && !app.is_plugin_added::<RenderDiagnosticsPlugin>()
    {
        app.add_plugins(RenderDiagnosticsPlugin);
        if !app.is_plugin_added::<MeshAllocatorDiagnosticPlugin>() {
            app.add_plugins(MeshAllocatorDiagnosticPlugin);
        }
    }
    app.add_systems(
        Update,
        read_looks_again
            .in_set(ClientSet::Controls)
            .before(looks::ask_again)
            .before(crate::particles::looks::ask_again)
            .before(crate::sounds::looks::ask_again)
            .before(crate::statuses::looks::ask_again)
            .before(crate::creatures::looks::ask_again)
            .before(crate::critters::files::ask_again)
            .before(crate::screens::catalogue::files::ask_again),
    );
    app.add_plugins((
        chord::plugin,
        seen::plugin,
        overlay::plugin,
        free_camera::plugin,
        diagnostics::plugin,
        profiler::plugin,
        capture::plugin,
        graph::plugin,
        views::plugin,
        // The panels, in a tuple of their own: Bevy takes fifteen plugins in one.
        (
            triangles::plugin,
            sounds::plugin,
            particles::plugin,
            merging::plugin,
            lighting::plugin,
        ),
        interface::plugin,
        block_reports::plugin,
    ));
    // The local agent channel (ADR 0027), dev builds only.
    #[cfg(feature = "debug_remote")]
    app.add_plugins(remote::plugin);
}
