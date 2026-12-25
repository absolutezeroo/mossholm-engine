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
//! and while a text field has focus it opens nothing. While the command console is open its
//! Escape closes the console only: `crate::console::swallow_keys` runs first and hides the
//! key, and [`toggle_pause`] also ignores Escape while the console is open. It runs before
//! Bevy's focus dispatch, where a text field lets go of the focus on Escape: "a field has
//! focus" is read as it was when the key went down.
//! Run before `StateTransition`, the pause opens in the frame of the press, before any
//! gameplay system of that frame reads the keys.
//!
//! With `LocalWorld` it also offers "Open to LAN" (steps LAN-1 and LAN-2c) and a line
//! following `LanStatus` (the address and the access code once open).

use bevy::input::InputSystems;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{AutoFocus, FocusCause, InputFocus, InputFocusSystems};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::title::text;
use crate::ClientPhase;
use crate::lan::{LanStatus, OpenLan};
use crate::player::aim::TargetedBlock;
use crate::player::input_gate::PlayerControls;
use crate::session::{LeaveSession, LocalWorld};
use crate::texts::Texts;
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
    /// The options, opened from the pause menu (`super::options`): still paused.
    Options,
}

/// What a pause menu button does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PauseAction {
    Resume,
    OpenLan,
    Options,
    Quit,
}

/// The pause menu's LAN line.
#[derive(Component)]
pub(crate) struct LanLine;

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
                .after(crate::debug::chord::read_chords)
                // The console's Escape closes the console and nothing else.
                .after(crate::console::swallow_keys)
                // Nor does the Escape that answers a question or gives up the loading.
                .after(super::escape::press_back)
                // The focus as it was when the key went down: a field that lets go of it on
                // Escape does not also pause the game.
                .before(InputFocusSystems::Dispatch),
        )
        .add_systems(
            OnEnter(Pause::Paused),
            (
                open_pause,
                crate::player::camera::release_cursor,
                forget_target,
            ),
        )
        .add_observer(on_activate)
        .add_systems(
            Update,
            show_lan_status
                .run_if(in_state(Pause::Paused))
                .run_if(lan_line_stale)
                .in_set(crate::schedule::ClientSet::Ui)
                // Never both: the console opens only in the running game, this line only
                // shows while it is paused.
                .ambiguous_with(crate::console::keep_field_focused)
                // Each screen writes its own line.
                .ambiguous_with(super::loading::follow_loading)
                .ambiguous_with(super::saving::follow_leaving),
        );
}

/// Escape opens the pause in game, closes it (Resume) while it is open, and goes back to it
/// from the options; none of these while the
/// F4 free camera is on (its Escape leaves it), while a text field has focus, nor while the
/// command console is open (its Escape closes it).
pub(super) fn toggle_pause(
    keys: Res<'_, ButtonInput<KeyCode>>,
    controls: PlayerControls<'_, '_>,
    pause: Res<'_, State<Pause>>,
    mut next: ResMut<'_, NextState<Pause>>,
) {
    if !keys.just_pressed(KeyCode::Escape)
        || !controls.camera_attached()
        || controls.typing()
        || controls.console_open()
    {
        return;
    }
    next.set_if_different(match pause.get() {
        Pause::Running => Pause::Paused,
        Pause::Paused => Pause::Running,
        // One level back, never into the game.
        Pause::Options => Pause::Paused,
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
    texts: Res<'_, Texts>,
) {
    *state = PauseScreen::default();
    let quit = if local.is_some() {
        "mossholm.pause.save_and_quit"
    } else {
        "mossholm.pause.disconnect"
    };
    let theme = theme.clone();
    commands
        .spawn((
            // The title's `screen_root` layout, scoped to the pause instead of a title screen;
            // the theme's backdrop is translucent, so the world shows behind it.
            Node {
                width: percent(100),
                height: vh(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::CenterSafe,
                row_gap: px(theme.gap),
                ..default()
            },
            BackgroundColor(theme.backdrop),
            TabGroup::default(),
            DespawnOnExit(Pause::Paused),
        ))
        .with_children(|screen| {
            screen.spawn((
                text(
                    texts.get("mossholm.pause.title"),
                    theme.title_font_size * 0.6,
                    theme.text,
                ),
                Node {
                    margin: UiRect::bottom(px(theme.gap)),
                    ..default()
                },
            ));
            screen.spawn((
                wide_button("resume", texts.get("mossholm.pause.resume"), &theme),
                PauseAction::Resume,
                AutoFocus,
            ));
            // "Open to LAN" (step LAN-1): only for a world this binary runs.
            if local.is_some() {
                screen.spawn((
                    wide_button("open-lan", texts.get("mossholm.pause.open_lan"), &theme),
                    PauseAction::OpenLan,
                ));
                screen.spawn((
                    text(String::new(), theme.notice_font_size, theme.text),
                    LanLine,
                ));
            }
            screen.spawn((
                wide_button("options", texts.get("mossholm.menu.options"), &theme),
                PauseAction::Options,
            ));
            screen.spawn((
                wide_button("quit-to-title", texts.get(quit), &theme),
                PauseAction::Quit,
            ));
        });
}

/// The LAN line is new (the screen just opened) or the status changed.
fn lan_line_stale(
    status: Option<Res<'_, LanStatus>>,
    new: Query<'_, '_, (), Added<LanLine>>,
) -> bool {
    status.is_some_and(|status| status.is_changed()) || !new.is_empty()
}

/// The LAN line follows `LanStatus`; the button waits while opening and goes once open.
pub(crate) fn show_lan_status(
    status: Res<'_, LanStatus>,
    mut lines: Query<'_, '_, &mut Text, With<LanLine>>,
    buttons: Query<'_, '_, (Entity, &PauseAction)>,
    focus: Option<ResMut<'_, InputFocus>>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    let resume = buttons
        .iter()
        .find(|(_, action)| **action == PauseAction::Resume)
        .map(|(button, _)| button);
    let mut focus = focus;
    let line = status.line(&texts).unwrap_or_default();
    for mut text in &mut lines {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
    for (button, action) in &buttons {
        if *action != PauseAction::OpenLan {
            continue;
        }
        match *status {
            LanStatus::Closed | LanStatus::Failed(_) => {
                commands.entity(button).remove::<InteractionDisabled>();
            }
            LanStatus::Opening => {
                commands.entity(button).insert(InteractionDisabled);
            }
            LanStatus::Open { .. } => {
                // A focused button that goes would leave the keyboard nowhere: Resume takes it.
                if let Some(focus) = focus.as_mut()
                    && focus.get() == Some(button)
                    && let Some(resume) = resume
                {
                    focus.set(resume, FocusCause::Navigated);
                }
                commands.entity(button).despawn();
            }
        }
    }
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
        PauseAction::OpenLan => commands.trigger(OpenLan),
        // Not once leaving: Quit and Options in one frame leave.
        PauseAction::Options if state.quitting => {}
        PauseAction::Options => next.set_if_different(Pause::Options),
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
