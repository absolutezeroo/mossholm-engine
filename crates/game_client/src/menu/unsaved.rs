//! The notice that the world no longer saves, over the game until the session ends: the server
//! said so ([`SavesStopped`]), it refuses every edit from then on and keeps nothing of what the
//! player does. Under the menus, and never picked: the player can go on looking around.

use bevy::picking::Pickable;
use bevy::prelude::*;

use super::title::text;
use crate::app_state::AppState;
use crate::session::{LocalWorld, SavesStopped};
use crate::ui::theme::UiTheme;

/// The notice's root.
#[derive(Component)]
struct UnsavedNotice;

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        show_unsaved
            .run_if(in_state(AppState::Session))
            .run_if(resource_exists::<SavesStopped>)
            .run_if(not(any_with_component::<UnsavedNotice>))
            .in_set(crate::schedule::ClientSet::Ui),
    );
}

/// What the player reads: what happened, what it costs, what to do. `local`: the world is played
/// on this computer.
pub fn unsaved_text(local: bool) -> &'static str {
    if local {
        "This world can no longer be saved: blocks cannot be changed, and what you do from now \
         on will be lost. Check the free space on your disk, then leave and open the world again."
    } else {
        "The server can no longer save this world: blocks cannot be changed, and what you do from \
         now on will be lost. The server has to be restarted."
    }
}

fn show_unsaved(
    local: Option<Res<'_, LocalWorld>>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    commands
        .spawn((
            UnsavedNotice,
            DespawnOnExit(AppState::Session),
            Node {
                position_type: PositionType::Absolute,
                top: px(theme.gap),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            // Behind every other screen (the pause menu, the console, the debug overlay).
            GlobalZIndex(-1),
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            root.spawn((
                text(
                    unsaved_text(local.is_some()),
                    theme.row_font_size,
                    theme.notice_text,
                ),
                TextLayout::justify(Justify::Center),
                Node {
                    max_width: percent(80),
                    padding: UiRect::all(px(theme.gap)),
                    ..default()
                },
                BackgroundColor(theme.backdrop),
                Pickable::IGNORE,
            ));
        });
}

#[cfg(test)]
mod tests;
