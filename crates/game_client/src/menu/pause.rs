//! The pause menu (step M0-8 of `reports/First game menu M0.md`, ADR 0028): Escape in game
//! opens a translucent screen over the world (which keeps rendering and simulating behind it:
//! the pause does not freeze the simulation, that is step P-1), with Resume and a quit button
//! that leaves the session ([`LeaveSession`]). The quit button says "Save and quit to title"
//! when this process plays the world ([`LocalWorld`], the `game` binary's integrated server)
//! and "Disconnect" against a remote server.
//!
//! While paused, no gameplay system reads the keys or the mouse
//! (`crate::player::input_gate::player_controls_active`), the cursor is released and the aimed
//! block forgotten. Resuming leaves the cursor free: the next click grabs it, as on entering
//! the game (`player::camera::grab_cursor`), and that click edits nothing.
//!
//! Escape: one press does one thing. [`toggle_pause`] reads it in `PreUpdate`, after the input
//! systems and the F3 chord reader, before the F4 free camera's own Escape (`RunFixedMainLoop`):
//! while the free camera is on, Escape only leaves it (the pause neither opens nor closes),
//! and while a text field has focus it opens nothing. Run before `StateTransition`, the pause
//! opens in the frame of the press, before any gameplay system of that frame reads the keys.

use bevy::input::InputSystems;
use bevy::input_focus::AutoFocus;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::title::text;
use crate::ClientPhase;
use crate::player::aim::TargetedBlock;
use crate::player::input_gate::PlayerControls;
use crate::session::{LeaveSession, LocalWorld};
use crate::ui::button::wide_button;
use crate::ui::theme::UiTheme;

/// Whether the game is paused: a sub-state of [`ClientPhase::InGame`] (ADR 0028's state
/// graph), so it exists only in game, starts `Running` in each game, and ends (with its
/// screen) when the game does, whether the player quits or the connection is lost.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(ClientPhase = ClientPhase::InGame)]
pub enum Pause {
    #[default]
    Running,
    /// The pause menu is open: gameplay input is off.
    Paused,
}

/// What a pause menu button does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum PauseAction {
    Resume,
    Quit,
}

/// The screen's own state. `quitting` is written at once by the observer (its commands apply
/// later), so a second activation of the quit button in the same frame leaves nothing twice.
#[derive(Resource, Default)]
struct PauseScreen {
    quitting: bool,
}

pub fn plugin(app: &mut App) {
    // The source state (`ClientPhase`) is the net plugin's; a state's systems only need it
    // to exist once the app runs, not when this one is added.
    app.add_sub_state::<Pause>()
        .init_resource::<PauseScreen>()
        .add_systems(
            PreUpdate,
            toggle_pause
                // Only in game: `Pause` exists only there.
                .run_if(state_exists::<Pause>)
                .after(InputSystems)
                // F3+Escape is a chord: its Escape is swallowed first.
                .after(crate::debug::chord::read_chords),
        )
        .add_systems(
            OnEnter(Pause::Paused),
            (
                open_pause,
                crate::player::camera::release_cursor,
                forget_target,
            ),
        )
        .add_observer(on_activate);
}

/// Escape opens the pause in game and closes it (Resume) while it is open; neither while the
/// F4 free camera is on (its Escape leaves it) nor while a text field has focus.
fn toggle_pause(
    keys: Res<'_, ButtonInput<KeyCode>>,
    controls: PlayerControls<'_, '_>,
    pause: Res<'_, State<Pause>>,
    mut next: ResMut<'_, NextState<Pause>>,
) {
    if !keys.just_pressed(KeyCode::Escape) || !controls.camera_attached() || controls.typing() {
        return;
    }
    next.set_if_different(match pause.get() {
        Pause::Running => Pause::Paused,
        Pause::Paused => Pause::Running,
    });
}

/// No highlighted block behind the pause (aiming is off until it closes).
fn forget_target(targeted: Option<ResMut<'_, TargetedBlock>>) {
    if let Some(mut targeted) = targeted {
        targeted.0 = None;
    }
}

fn open_pause(
    mut commands: Commands<'_, '_>,
    mut state: ResMut<'_, PauseScreen>,
    theme: Res<'_, UiTheme>,
    local: Option<Res<'_, LocalWorld>>,
) {
    *state = PauseScreen::default();
    let quit = if local.is_some() {
        "Save and quit to title"
    } else {
        "Disconnect"
    };
    let theme = theme.clone();
    commands
        .spawn((
            // The title's `screen_root` layout, scoped to the pause instead of a title screen;
            // the theme's backdrop is translucent, so the world shows behind it.
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(theme.gap),
                ..default()
            },
            BackgroundColor(theme.backdrop),
            TabGroup::default(),
            DespawnOnExit(Pause::Paused),
        ))
        .with_children(|screen| {
            screen.spawn((
                text("Paused", theme.title_font_size * 0.6, theme.text),
                Node {
                    margin: UiRect::bottom(px(theme.gap)),
                    ..default()
                },
            ));
            screen.spawn((
                wide_button("resume", "Resume", &theme),
                PauseAction::Resume,
                AutoFocus,
            ));
            screen.spawn((
                wide_button("quit-to-title", quit, &theme),
                PauseAction::Quit,
            ));
        });
}

/// A pause button was activated (click, or Enter or Space while focused).
fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&PauseAction, Has<InteractionDisabled>)>,
    pause: Option<Res<'_, State<Pause>>>,
    mut state: ResMut<'_, PauseScreen>,
    mut next: ResMut<'_, NextState<Pause>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    // A disabled button never acts, whoever triggered its `Activate`.
    if disabled || pause.is_none_or(|pause| *pause.get() != Pause::Paused) {
        return;
    }
    match action {
        PauseAction::Resume => next.set_if_different(Pause::Running),
        PauseAction::Quit => {
            if !state.quitting {
                state.quitting = true;
                commands.trigger(LeaveSession);
            }
        }
    }
}

#[cfg(test)]
mod tests;
