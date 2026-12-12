//! The client's top-level state (ADR 0028, step M0-1): the title menu, a session with a
//! server, or leaving one. Everything that belongs to a session hangs below
//! [`AppState::Session`]: the connection's [`ClientPhase`](crate::ClientPhase) is its
//! sub-state, so it does not exist on the title screen.

use bevy::prelude::*;
use bevy::state::app::StatesPlugin;

/// Where the client is, above any connection detail.
#[derive(States, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum AppState {
    /// The title menu: no connection, no server, no world.
    #[default]
    Title,
    /// Connected or connecting to a server (solo, network or LAN): `ClientPhase` exists.
    Session,
    /// Leaving a session: the integrated server saves and closes its world, the client's
    /// session state is reset; then back to `Title` (step M0-3b).
    Leaving,
}

pub fn plugin(app: &mut App) {
    // `DefaultPlugins` has it; a headless app (`MinimalPlugins`) does not.
    if !app.is_plugin_added::<StatesPlugin>() {
        app.add_plugins(StatesPlugin);
    }
    app.init_state::<AppState>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ClientPhase;

    fn headless() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::ClientCorePlugin))
            .init_resource::<Assets<Mesh>>();
        app.finish();
        app.cleanup();
        app
    }

    /// The title has no session: nothing that reads the connection's phase runs (an absent
    /// state read by a system panics), and entering a session starts it `Offline`.
    #[test]
    fn the_title_has_no_session_and_a_session_starts_offline() {
        let mut app = headless();
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(
            *app.world().resource::<State<AppState>>().get(),
            AppState::Title
        );
        assert!(app.world().get_resource::<State<ClientPhase>>().is_none());
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set_if_different(AppState::Session);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(
            *app.world().resource::<State<ClientPhase>>().get(),
            ClientPhase::Offline
        );
    }
}
