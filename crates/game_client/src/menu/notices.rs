//! The notices over the game, one above the other at the top of the screen, each there for as
//! long as what it says is true: the world no longer saves ([`SavesStopped`]: the server refuses
//! every edit from then on and keeps nothing of what the player does), or the server has stopped
//! answering ([`ServerSilence`]). A view distance lowered for the graphics card's memory
//! ([`ViewLimit`]) is told for a while. Under the menus, and never picked: the player can go on
//! looking around.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::picking::Pickable;
use bevy::prelude::*;

use super::title::text;
use crate::app_state::AppState;
use crate::net::silence::ServerSilence;
use crate::net::view_distance::ViewLimit;
use crate::session::{LocalWorld, SavesStopped};
use crate::settings::ViewDistance;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;
use crate::video::VideoSettings;

/// The notices' root, with the texts shown.
#[derive(Component, Debug)]
struct Notices(Vec<String>);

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
fn unsaved_text(local: bool, texts: &Texts) -> String {
    texts.get(if local {
        "mossholm.notice.unsaved_local"
    } else {
        "mossholm.notice.unsaved_server"
    })
}

/// The same for a server that does not answer; it goes by itself.
fn silent_text(local: bool, texts: &Texts) -> String {
    texts.get(if local {
        "mossholm.notice.silent_local"
    } else {
        "mossholm.notice.silent_server"
    })
}

fn lowered_text(asked: u32, lowered: u8, texts: &Texts) -> String {
    texts.say("mossholm.notice.lowered", &[&asked, &lowered])
}

/// The view distance lowered for the graphics card's memory, while it is told.
#[derive(SystemParam)]
struct LoweredView<'w> {
    time: Res<'w, Time>,
    limit: Option<Res<'w, ViewLimit>>,
    setting: Option<Res<'w, ViewDistance>>,
    video: Option<Res<'w, VideoSettings>>,
}

impl LoweredView<'_> {
    fn text(&self, texts: &Texts) -> Option<String> {
        let setting = **self.setting.as_ref()?;
        let notice = Duration::from_secs(self.video.as_ref()?.memory_notice_s.into());
        let limit = self.limit.as_ref()?;
        let lowered = limit.just_lowered(setting, self.time.elapsed(), notice)?;
        Some(lowered_text(setting.chunks(), lowered, texts))
    }
}

/// Writes the notices again only when what they say changes.
fn show_notices(
    saves_stopped: Option<Res<'_, SavesStopped>>,
    silence: Option<Res<'_, ServerSilence>>,
    lowered_view: LoweredView<'_>,
    local: Option<Res<'_, LocalWorld>>,
    (theme, texts): (Res<'_, UiTheme>, Res<'_, Texts>),
    shown: Query<'_, '_, (Entity, &Notices)>,
    mut commands: Commands<'_, '_>,
) {
    let local = local.is_some();
    let mut said = Vec::new();
    if saves_stopped.is_some() {
        said.push(unsaved_text(local, &texts));
    }
    if silence.is_some_and(|silence| silence.is_long()) {
        said.push(silent_text(local, &texts));
    }
    said.extend(lowered_view.text(&texts));
    if shown.iter().all(|(_, shown)| shown.0 == said) && shown.is_empty() == said.is_empty() {
        return;
    }
    for (root, _) in &shown {
        commands.entity(root).despawn();
    }
    if said.is_empty() {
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
            for notice in &said {
                root.spawn((
                    text(notice.clone(), theme.row_font_size, theme.notice_text),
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
        .insert(Notices(said));
}

#[cfg(test)]
mod tests;
