//! The notices over the game, one above the other at the top of the screen, each there for as
//! long as what it says is true: the world no longer saves ([`SavesStopped`]: the server refuses
//! every edit from then on and keeps nothing of what the player does), or the server has stopped
//! answering ([`ServerSilence`]). A view distance lowered for the graphics card's memory
//! ([`ViewLimit`]) is told for a while, and what mods tell the player ([`ModNotices`]) for as long
//! as they asked. Under the menus, and never picked: the player can go on
//! looking around.
//!
//! Where they are and how they look is `assets/ui/menus/notices.ron` (ADR 0079).

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::app_state::AppState;
use crate::looks::{self, Facts, Item, Menus, Parts};
use crate::net::silence::ServerSilence;
use crate::net::view_distance::ViewLimit;
use crate::session::{LocalWorld, ModNotices, SavesStopped};
use crate::texts::Texts;
use crate::ui::theme::UiTheme;
use crate::video_options::VideoSettings;
use crate::video_options::view_distance::ViewDistance;

/// The notices' root, with the texts shown.
#[derive(Component, Debug)]
struct Notices(Vec<String>);

pub fn plugin(app: &mut App) {
    app.init_resource::<Menus>().init_resource::<ModNotices>();
    crate::session::reset_on_leave::<ModNotices>(app);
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

/// What is told for a while: the view distance lowered for the graphics card's memory, and the
/// mods' lines.
#[derive(SystemParam)]
struct LoweredView<'w> {
    mods: Option<Res<'w, ModNotices>>,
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
    (menus, server): (Res<'_, Menus>, Option<Res<'_, AssetServer>>),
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
    if let Some(mods) = &lowered_view.mods {
        said.extend(mods.shown(lowered_view.time.elapsed()).map(str::to_owned));
    }
    let same =
        shown.iter().all(|(_, shown)| shown.0 == said) && shown.is_empty() == said.is_empty();
    if same && !(menus.is_changed() || theme.is_changed()) {
        return;
    }
    for (root, _) in &shown {
        commands.entity(root).despawn();
    }
    if said.is_empty() {
        return;
    }
    let items = |name: &str| -> Vec<Item> {
        if name != "notices" {
            return Vec::new();
        }
        said.iter()
            .map(|notice| Item {
                values: vec![("notice", notice.clone())],
                ..Item::default()
            })
            .collect()
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let facts = Facts {
        items: &items,
        long: None,
        ..Facts::quiet(Color::NONE)
    };
    // Behind every other screen (the pause menu, the console, the debug overlay).
    let despawn = DespawnOnExit(AppState::Session);
    if let Some(root) = looks::spawn_over_game(&mut commands, "notices", despawn, parts, facts) {
        commands.entity(root).insert(Notices(said));
    }
}

#[cfg(test)]
mod tests;
