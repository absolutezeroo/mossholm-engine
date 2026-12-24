//! The loading screen (step M0-7): from the start of a session until the local player is in
//! the world, an opaque screen says what the client waits for (the world starting, the
//! connection, the server's content, the player), so the empty sky before the first chunks
//! and the player is never seen. It goes when the local player appears, or with the session.

use bevy::prelude::*;

use super::escape::EscapePresses;
use super::title::{screen_root_in, text};
use crate::ClientPhase;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use crate::app_state::AppState;
use crate::player::control::LocalPlayer;
use crate::session::LeaveSession;
use crate::ui::button::button;
use crate::ui::theme::UiTheme;

/// The loading screen's root.
#[derive(Component)]
pub(super) struct LoadingScreen;

/// The loading screen's Cancel.
#[derive(Component)]
struct CancelLoading;

/// Its line saying what is awaited.
#[derive(Component)]
pub(super) struct LoadingText;

pub fn plugin(app: &mut App) {
    app.add_systems(OnEnter(AppState::Session), open_loading)
        .add_systems(
            Update,
            follow_loading
                .run_if(in_state(AppState::Session))
                .run_if(any_with_component::<LoadingScreen>)
                .in_set(crate::schedule::ClientSet::Ui)
                // Each screen writes its own line.
                .ambiguous_with(super::saving::follow_leaving)
                // And a mod screen its own texts.
                .ambiguous_with(crate::screens::ScreenView),
        )
        .add_observer(cancel_loading);
}

/// What the client waits for in `phase` (`None`: the session's phase is not known yet).
pub fn loading_text(phase: Option<ClientPhase>) -> &'static str {
    match phase {
        None | Some(ClientPhase::Offline) => "Preparing the world...",
        Some(ClientPhase::Connecting) => "Connecting...",
        Some(ClientPhase::AwaitingAnnounce) => "Waiting for the server...",
        Some(ClientPhase::LoadingContent) => "Loading the server's content...",
        Some(ClientPhase::InGame) => "Entering the world...",
    }
}

fn open_loading(mut commands: Commands<'_, '_>, theme: Res<'_, UiTheme>) {
    let theme = theme.clone();
    commands
        .spawn((
            screen_root_in(
                &theme,
                theme.loading_backdrop,
                DespawnOnExit(AppState::Session),
            ),
            LoadingScreen,
        ))
        .with_children(|screen| {
            screen.spawn(text("Voxel MMO", theme.title_font_size, theme.text));
            screen.spawn((
                text(loading_text(None), theme.button_font_size, theme.text),
                LoadingText,
            ));
            screen.spawn((
                button("cancel-loading", "Cancel", &theme),
                CancelLoading,
                EscapePresses::Screen,
            ));
        });
}

/// Cancel leaves the session (`LeaveSession` acts only in a session, once).
fn cancel_loading(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, Has<InteractionDisabled>, With<CancelLoading>>,
    mut commands: Commands<'_, '_>,
) {
    if buttons.get(activate.entity) == Ok(false) {
        commands.trigger(LeaveSession);
    }
}

/// Keeps the line in step with the phase; removes the screen once the local player exists.
pub(super) fn follow_loading(
    phase: Option<Res<'_, State<ClientPhase>>>,
    players: Query<'_, '_, (), With<LocalPlayer>>,
    screens: Query<'_, '_, Entity, With<LoadingScreen>>,
    mut lines: Query<'_, '_, &mut Text, With<LoadingText>>,
    mut commands: Commands<'_, '_>,
) {
    if !players.is_empty() {
        for screen in &screens {
            commands.entity(screen).despawn();
        }
        return;
    }
    let wanted = loading_text(phase.map(|phase| *phase.get()));
    for mut line in &mut lines {
        if line.0 != wanted {
            wanted.clone_into(&mut line.0);
        }
    }
}

#[cfg(test)]
mod tests;
