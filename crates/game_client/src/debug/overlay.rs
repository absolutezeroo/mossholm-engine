//! F3 debug overlay, like Minecraft's: a text panel in the top-left corner with performance,
//! player, target and world state. Hidden by default; while hidden, only the check for its
//! [`DebugAction`]s runs. Tapping F3 toggles it, F3+H adds the list of chords, F3+C logs the
//! player position as a `/tp` command.
//!
//! Facing convention (same as Minecraft): north is -Z, east is +X, south is +Z, west is -X.
//! The camera yaw (`MoveInput` convention, 0 looks towards -Z) grows counterclockwise seen
//! from above: N, W, S, E.

pub(super) mod lines;

use bevy::prelude::*;
use bevy::time::Real;
use game_sim::SimPos;

use super::refresh::Refresh;
pub use super::status::ConnectionState;
use super::status::StatusSource;
use crate::debug_options::{DebugAction, DebugSettings};
use crate::player::control::LocalPlayer;

use lines::{help_lines, status_lines, tp_command};

/// Whether the overlay is shown (F3 tap), and with the chord help (F3+H).
#[derive(Resource, Default, PartialEq, Debug)]
pub struct OverlayState {
    pub shown: bool,
    pub help: bool,
}

/// The overlay's text node.
#[derive(Component)]
pub(super) struct OverlayPanel;

/// Needs `FrameTimeDiagnosticsPlugin` (added by `debug::plugin`).
pub fn plugin(app: &mut App) {
    app.init_resource::<OverlayState>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            // Chained: the text is filled in the very frame the panel appears.
            (
                (toggle, copy_position),
                update_text.run_if(|state: Res<'_, OverlayState>| state.shown),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                // It shows this frame's measures; the graphs write their own texts.
                .after(crate::debug::diagnostics::measure)
                .after(crate::debug::graph::update_graphs),
        );
}

fn spawn_panel(mut commands: Commands<'_, '_>, settings: Res<'_, DebugSettings>) {
    commands.spawn((
        OverlayPanel,
        // The default font (`ui::font`) is monospace.
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(settings.overlay_font_size),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(settings.overlay_background),
        Node {
            position_type: PositionType::Absolute,
            top: px(4),
            left: px(4),
            padding: UiRect::all(px(6)),
            ..default()
        },
        Visibility::Hidden,
    ));
}

fn toggle(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut state: ResMut<'_, OverlayState>,
    mut panels: Query<'_, '_, &mut Visibility, With<OverlayPanel>>,
) {
    let was_shown = state.shown;
    for action in actions.read() {
        match action {
            DebugAction::Overlay => state.shown = !state.shown,
            // Asking for help also opens the overlay that shows it.
            DebugAction::Help => {
                state.help = !state.help;
                state.shown |= state.help;
            }
            _ => {}
        }
    }
    if state.shown == was_shown {
        return;
    }
    for mut visibility in &mut panels {
        *visibility = if state.shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}

/// Writes the panel a few times a second, at once when it has just been shown.
pub(super) fn update_text(
    source: StatusSource<'_, '_>,
    time: Res<'_, Time<Real>>,
    (state, settings): (Res<'_, OverlayState>, Res<'_, DebugSettings>),
    mut panels: Query<'_, '_, &mut Text, With<OverlayPanel>>,
    mut refresh: Local<'_, Refresh>,
) {
    if !refresh.is_due(time.elapsed(), state.is_changed()) {
        return;
    }
    let mut lines = status_lines(&source.gather());
    if state.help {
        lines.push(String::new());
        lines.extend(help_lines(&settings));
    }

    let text = lines.join("\n");
    for mut panel in &mut panels {
        panel.0.clone_from(&text);
    }
}

/// F3+C: the local player's position as a `/tp` command, for bug reports.
// ponytail: logged, not copied. Bevy's `Clipboard` reaches the OS clipboard only with the
// `bevy/system_clipboard` feature, which builds a new crate (arboard, already in Cargo.lock).
fn copy_position(
    mut actions: MessageReader<'_, '_, DebugAction>,
    players: Query<'_, '_, &SimPos, With<LocalPlayer>>,
) {
    if !actions.read().any(|&a| a == DebugAction::CopyPosition) {
        return;
    }
    match players.single() {
        Ok(pos) => info!("Position: {}", tp_command(pos.0)),
        Err(_) => info!("Position: no local player"),
    }
}

#[cfg(test)]
mod tests;
