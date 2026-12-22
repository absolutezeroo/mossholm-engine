//! Who turns the operating system's stop requests (Ctrl+C, a closed console) into `AppExit`
//! (step S4b-8 of `reports/Chunk persistence S4b.md`).
//!
//! The standalone network client keeps Bevy's own `TerminalCtrlCHandlerPlugin`: it has
//! nothing to save. The `game` binary starts `game_server::signals` instead (only tokio's
//! Windows handler keeps the console close grace period, which the integrated server needs to
//! save the world); Bevy's plugin is then disabled, since two Ctrl+C handlers fight over who
//! answers first, and its replacement is [`exit_on_stop_request`]: the flag the signals
//! thread raises becomes `AppExit::Success`, and the client returns, then the integrated
//! server stops and saves, as when the window is closed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::app::PluginGroupBuilder;
use bevy::prelude::*;

/// Who handles stop requests for [`crate::build_app`].
#[derive(Clone, Debug)]
pub enum StopRequests {
    /// Bevy's `TerminalCtrlCHandlerPlugin` (Ctrl+C only).
    Bevy,
    /// The caller's signal handling raises this flag, and calls
    /// `TerminalCtrlCHandlerPlugin::gracefully_exit` **once** to wake a sleeping window loop
    /// (a second call quits at once).
    Flag(Arc<AtomicBool>),
}

/// The raised flag of [`StopRequests::Flag`].
#[derive(Resource, Debug)]
pub struct StopRequest(pub Arc<AtomicBool>);

/// `DefaultPlugins` (with `plugins` applied by the caller) without Bevy's Ctrl+C handler when
/// the caller handles stop requests.
pub(crate) fn default_plugins(
    plugins: PluginGroupBuilder,
    requests: &StopRequests,
) -> PluginGroupBuilder {
    match requests {
        StopRequests::Bevy => plugins,
        // The plugin exists only where Bevy builds it (`disable` panics on a missing one).
        #[cfg(any(all(unix, not(target_os = "horizon")), windows))]
        StopRequests::Flag(_) => plugins.disable::<bevy::app::TerminalCtrlCHandlerPlugin>(),
        #[cfg(not(any(all(unix, not(target_os = "horizon")), windows)))]
        StopRequests::Flag(_) => plugins,
    }
}

/// Adds [`exit_on_stop_request`] for [`StopRequests::Flag`].
pub(crate) fn plugin(app: &mut App, requests: StopRequests) {
    if let StopRequests::Flag(flag) = requests {
        app.insert_resource(StopRequest(flag)).add_systems(
            Update,
            exit_on_stop_request.in_set(crate::schedule::ClientSet::Session),
        );
    }
}

/// Writes `AppExit::Success` once the stop flag is raised.
pub fn exit_on_stop_request(request: Res<'_, StopRequest>, mut exit: MessageWriter<'_, AppExit>) {
    if request.0.load(Ordering::Relaxed) {
        exit.write(AppExit::Success);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raised_stop_flag_exits_the_app_successfully() {
        let flag = Arc::new(AtomicBool::new(false));
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        plugin(&mut app, StopRequests::Flag(Arc::clone(&flag)));
        app.update();
        assert_eq!(app.should_exit(), None);
        flag.store(true, Ordering::Relaxed);
        app.update();
        assert_eq!(app.should_exit(), Some(AppExit::Success));
    }

    /// The `game` binary's Ctrl+C path needs Bevy's handler gone: registered after tokio's, it
    /// would answer first (Windows calls the last handler first) and tokio would never see it.
    #[cfg(any(all(unix, not(target_os = "horizon")), windows))]
    #[test]
    fn the_flag_disables_bevys_ctrl_c_handler_and_bevy_keeps_it() {
        use bevy::app::TerminalCtrlCHandlerPlugin;

        let flag = StopRequests::Flag(Arc::new(AtomicBool::new(false)));
        assert!(
            !default_plugins(DefaultPlugins.build(), &flag).enabled::<TerminalCtrlCHandlerPlugin>()
        );
        assert!(
            default_plugins(DefaultPlugins.build(), &StopRequests::Bevy)
                .enabled::<TerminalCtrlCHandlerPlugin>()
        );
    }

    #[test]
    fn bevy_keeps_its_own_handler_otherwise() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        plugin(&mut app, StopRequests::Bevy);
        assert!(app.world().get_resource::<StopRequest>().is_none());
    }
}
