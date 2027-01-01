//! F3 debug overlay, like Minecraft's: a text panel in the top-left corner with performance,
//! player, target and world state. Tapping F3 toggles it, F3+H adds the list of chords. Which lines it has is the
//! player's choice ([`Seen`]): one they always want is there with F3 closed. With nothing to write, only the
//! check for its [`DebugAction`]s runs.
//!
//! Facing convention (same as Minecraft): north is -Z, east is +X, south is +Z, west is -X.
//! The camera yaw (`MoveInput` convention, 0 looks towards -Z) grows counterclockwise seen
//! from above: N, W, S, E.

pub(super) mod lines;

use bevy::prelude::*;
use bevy::time::Real;

use super::refresh::Refresh;
use super::seen::{Seen, visibility};
pub use super::status::ConnectionState;
use super::status::StatusSource;
use crate::debug_options::{DebugAction, DebugSettings};
use crate::schedule::ClientSet;

use lines::{help_lines, status_lines};

/// Whether F3 is open (a tap of it), and with the chord help (F3+H).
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
        // Before all that asks whether F3 is open.
        .add_systems(Update, toggle.in_set(ClientSet::Controls))
        .add_systems(
            Update,
            // Chained: the text is filled in the very frame the panel appears.
            (
                hide_panel.run_if(|seen: Seen<'_>| !seen.has_text()),
                update_text.run_if(|seen: Seen<'_>| seen.has_text()),
            )
                .chain()
                .in_set(ClientSet::Debug)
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

fn toggle(mut actions: MessageReader<'_, '_, DebugAction>, mut state: ResMut<'_, OverlayState>) {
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
}

fn hide_panel(mut panels: Query<'_, '_, &mut Visibility, With<OverlayPanel>>) {
    for mut panel in &mut panels {
        panel.set_if_neq(Visibility::Hidden);
    }
}

/// Writes the panel a few times a second, at once when what it shows has just been chosen.
pub(super) fn update_text(
    source: StatusSource<'_, '_>,
    time: Res<'_, Time<Real>>,
    (seen, settings): (Seen<'_>, Res<'_, DebugSettings>),
    mut panels: Query<'_, '_, (&mut Text, &mut Visibility), With<OverlayPanel>>,
    mut refresh: Local<'_, Refresh>,
) {
    if !refresh.is_due(time.elapsed(), seen.has_changed()) {
        return;
    }
    let mut lines = status_lines(&source.gather(), &|entry| seen.has(entry));
    if seen.has_help() {
        lines.push(String::new());
        lines.extend(help_lines(&settings));
    }

    let text = lines.join("\n");
    for (mut panel, mut shown) in &mut panels {
        // The one line asked for may have nothing to say here: a cave's name above the ground.
        shown.set_if_neq(visibility(!text.is_empty()));
        panel.0.clone_from(&text);
    }
}

#[cfg(test)]
mod tests;
