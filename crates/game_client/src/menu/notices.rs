//! The notices over the game, one above the other at the top of the screen, each there for as
//! long as what it says is true: the world no longer saves ([`SavesStopped`]: the server refuses
//! every edit from then on and keeps nothing of what the player does), or the server has stopped
//! answering ([`ServerSilence`]). Under the menus, and never picked: the player can go on looking
//! around.

use bevy::picking::Pickable;
use bevy::prelude::*;

use super::title::text;
use crate::app_state::AppState;
use crate::net::silence::ServerSilence;
use crate::session::{LocalWorld, SavesStopped};
use crate::ui::theme::UiTheme;

/// The notices' root, with the texts shown.
#[derive(Component, Debug)]
struct Notices(Vec<&'static str>);

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        show_notices
            .run_if(in_state(AppState::Session))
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

/// The same for a server that does not answer; it goes by itself.
fn silent_text(local: bool) -> &'static str {
    if local {
        "This world is not answering: what you do now may be undone."
    } else {
        "The server is not answering: what you do now may be undone."
    }
}

/// Writes the notices again only when what they say changes.
fn show_notices(
    saves_stopped: Option<Res<'_, SavesStopped>>,
    silence: Option<Res<'_, ServerSilence>>,
    local: Option<Res<'_, LocalWorld>>,
    theme: Res<'_, UiTheme>,
    shown: Query<'_, '_, (Entity, &Notices)>,
    mut commands: Commands<'_, '_>,
) {
    let local = local.is_some();
    let mut texts = Vec::new();
    if saves_stopped.is_some() {
        texts.push(unsaved_text(local));
    }
    if silence.is_some_and(|silence| silence.is_long()) {
        texts.push(silent_text(local));
    }
    if shown.iter().all(|(_, shown)| shown.0 == texts) && shown.is_empty() == texts.is_empty() {
        return;
    }
    for (root, _) in &shown {
        commands.entity(root).despawn();
    }
    if texts.is_empty() {
        return;
    }
    commands
        .spawn((
            DespawnOnExit(AppState::Session),
            Node {
                position_type: PositionType::Absolute,
                top: px(theme.gap),
                width: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(theme.gap),
                ..default()
            },
            // Behind every other screen (the pause menu, the console, the debug overlay).
            GlobalZIndex(-1),
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            for &notice in &texts {
                root.spawn((
                    text(notice, theme.row_font_size, theme.notice_text),
                    TextLayout::justify(Justify::Center),
                    Node {
                        max_width: percent(80),
                        padding: UiRect::all(px(theme.gap)),
                        ..default()
                    },
                    BackgroundColor(theme.backdrop),
                    Pickable::IGNORE,
                ));
            }
        })
        .insert(Notices(texts));
}

#[cfg(test)]
mod tests;
