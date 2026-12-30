//! The pause menu (step M0-8 of `reports/First game menu M0.md`, ADR 0028): Escape in game
//! opens a translucent screen over the world (which keeps rendering and simulating behind it:
//! the pause does not freeze the simulation, that is step P-1), with Resume and a quit button
//! that leaves the session ([`LeaveSession`]). The quit button says "Save and quit to title"
//! when this process plays the world ([`LocalWorld`], the `game` binary's integrated server)
//! and "Disconnect" against a remote server. Where each is and how it looks is the menu look
//! `pause` (`crate::looks`).
//!
//! While paused, no gameplay system reads the keys or the mouse
//! (`crate::player::input_gate::player_controls_active`), the cursor is released and the aimed
//! block forgotten. Resuming gives the cursor back to the game if it had it
//! (`player::camera::grab_cursor`).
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
//! With `LocalWorld` it also offers "Open to LAN" and a line
//! following `LanStatus` (the address and the access code once open).

use bevy::input::InputSystems;
use bevy::input_focus::{FocusCause, InputFocus, InputFocusSystems};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use crate::ClientPhase;
use crate::lan::{LanStatus, OpenLan};
use crate::looks::{self, DrawAgain, DrawnAgain, Facts, Item, Menus, Parts, Status};
use crate::player::aim::TargetedBlock;
use crate::player::input_gate::PlayerControls;
use crate::session::{LeaveSession, LocalWorld};
use crate::texts::Texts;
use crate::ui::recall::Step;
use crate::ui::theme::UiTheme;
use crate::world_picture::TakePicture;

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
                .after(crate::debug_options::chord::read_chords)
                // The console's Escape closes the console and nothing else.
                .after(crate::console::swallow_keys)
                // Nor does the Escape that answers a question or gives up the loading.
                .after(crate::ui::escape::press_back)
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
        // Not when the options are left for it: nothing of the world was seen since.
        .add_systems(
            OnTransition {
                exited: Pause::Running,
                entered: Pause::Paused,
            },
            picture_the_world,
        )
        .add_systems(DrawAgain, open_pause.run_if(in_state(Pause::Paused)))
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

/// "Save and quit" is behind the pause: what is seen now is the last of the world, and its picture in
/// the world list.
fn picture_the_world(mut commands: Commands<'_, '_>) {
    commands.trigger(TakePicture);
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
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    local: Option<Res<'_, LocalWorld>>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    *state = PauseScreen::default();
    let local = local.is_some();
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        let action = match action {
            "resume" => PauseAction::Resume,
            // Only for a world this binary runs.
            "open-lan" if local => PauseAction::OpenLan,
            "options" => PauseAction::Options,
            "quit-to-title" => PauseAction::Quit,
            _ => return false,
        };
        button.insert(action);
        true
    };
    let mark = |line: &mut EntityCommands<'_>| {
        line.insert(LanLine);
    };
    let facts = Facts {
        holds: &|condition| match condition {
            "local" => local,
            "remote" => !local,
            _ => false,
        },
        act: &act,
        value: &|_| None,
        items: &|_| Vec::new(),
        long: None,
        widget: &|_, _, _| None,
        notice: None,
        // Only a world this binary runs may be opened to the LAN.
        status: local.then(|| Status {
            words: String::new(),
            mark: &mark,
        }),
        focus: true,
        backdrop: theme.backdrop,
    };
    looks::spawn(
        &mut commands,
        "pause",
        (DespawnOnExit(Pause::Paused), Step("pause"), DrawnAgain),
        parts,
        facts,
    );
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
