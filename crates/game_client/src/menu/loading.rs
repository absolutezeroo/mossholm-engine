//! The loading screen: from the start of a session until the local player is in
//! the world and the land around it is drawn, an opaque screen says what the client waits for
//! (the world starting, the connection, the server's content, the player, the land), so the
//! empty sky before the first chunks and the player is never seen.
//!
//! The player comes before the first chunk, so the screen then waits for the player's chunk and
//! those around it (`ChunkSight::is_drawn_around`), and goes anyway after
//! `ConnectionSettings::land_timeout_ms`: a chunk may never come. It also goes with the session.
//!
//! It is there again each time the player is put in another realm (ADR 0109), which it names, until the
//! land is drawn where the player arrives.
//! While it is up the player's controls are off (`player::input_gate`).

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_sim::SimPos;

use crate::ClientPhase;
use crate::looks::{self, Facts, Item, MenuProgress, MenuProgressFill, Menus, Parts, Status};
use crate::net::Downloading;
use crate::player::input_gate::KeysTaken;
use crate::ui::escape::EscapePresses;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use crate::app_state::AppState;
use crate::local_player::LocalPlayer;
use crate::net::connection::ConnectionSettings;
use crate::net::view_distance::{GrantedViewDistance, effective_view_distance};
use crate::session::LeaveSession;
use crate::session::land::{EnterLand, ShownRealm};
use crate::terrain::sight::ChunkSight;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;
use crate::video_options::view_distance::ViewDistance;

/// The loading screen's root.
#[derive(Component, Default)]
#[require(KeysTaken)]
pub struct LoadingScreen {
    /// How long the land has been awaited, the player being there.
    waited: Duration,
}

/// The loading screen's Cancel.
#[derive(Component)]
struct CancelLoading;

/// Its line saying what is awaited.
#[derive(Component)]
pub(super) struct LoadingText;

pub fn plugin(app: &mut App) {
    app.add_systems(OnEnter(AppState::Session), open_loading)
        .add_systems(EnterLand, wait_for_land)
        .add_systems(
            Update,
            follow_loading
                .run_if(in_state(AppState::Session))
                .run_if(any_with_component::<LoadingScreen>)
                .in_set(crate::schedule::ClientSet::Ui)
                // Each screen writes its own line.
                .ambiguous_with(super::saving::follow_leaving)
                // The bar and the crosshair are not the same thing shown.
                .ambiguous_with(super::crosshair::show_crosshair)
                // And a mod screen its own texts.
                .ambiguous_with(crate::screens::ScreenView)
                // Nor do the elements of one, which follow the room there is, hold the bar.
                .ambiguous_with(crate::screens::ScreenRoom)
                // A tooltip is no part of the bar.
                .ambiguous_with(crate::screens::Tooltips),
        )
        .add_observer(cancel_loading);
}

/// What the client waits for once the player is there.
const LAND_TEXT: &str = "mossholm.loading.land";

/// The same, in a realm other than the main one.
const REALM_TEXT: &str = "mossholm.loading.realm";

/// The text of what the client waits for in `phase` (`None`: the session's phase is not known
/// yet).
fn loading_text(phase: Option<ClientPhase>) -> &'static str {
    match phase {
        None | Some(ClientPhase::Offline) => "mossholm.loading.preparing",
        Some(ClientPhase::Connecting) => "mossholm.loading.connecting",
        Some(ClientPhase::AwaitingAnnounce) => "mossholm.loading.waiting",
        Some(ClientPhase::LoadingContent) => "mossholm.loading.content",
        Some(ClientPhase::InGame) => "mossholm.loading.entering",
    }
}

fn open_loading(
    mut commands: Commands<'_, '_>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        if action != "cancel-loading" {
            return false;
        }
        button.insert((CancelLoading, EscapePresses::Screen));
        true
    };
    let mark = |line: &mut EntityCommands<'_>| {
        line.insert(LoadingText);
    };
    let facts = Facts {
        holds: &|_| false,
        act: &act,
        value: &|_| None,
        items: &|_| Vec::new(),
        long: None,
        widget: &|_, _, _| None,
        notice: None,
        status: Some(Status {
            words: texts.get(loading_text(None)),
            mark: &mark,
        }),
        focus: false,
        backdrop: theme.loading_backdrop,
    };
    let despawn = DespawnOnExit(AppState::Session);
    if let Some(screen) = looks::spawn(&mut commands, "loading", despawn, parts, facts) {
        commands.entity(screen).insert(LoadingScreen::default());
    }
}

/// Another land is shown: the one there is waits from now, or another opens.
fn wait_for_land(
    mut screens: Query<'_, '_, &mut LoadingScreen>,
    state: Res<'_, State<AppState>>,
    mut commands: Commands<'_, '_>,
) {
    if *state.get() != AppState::Session {
        return;
    }
    if screens.is_empty() {
        commands.run_system_cached(open_loading);
    }
    for mut screen in &mut screens {
        screen.waited = Duration::ZERO;
    }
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

/// The land around the local player, as far as the scene shows it.
#[derive(SystemParam)]
pub(super) struct LandAround<'w, 's> {
    players: Query<'w, 's, Option<&'static SimPos>, With<LocalPlayer>>,
    /// Absent where no terrain is drawn: nothing to wait for.
    sight: Option<Res<'w, ChunkSight>>,
    asked: Option<Res<'w, ViewDistance>>,
    granted: Option<Res<'w, GrantedViewDistance>>,
    realm: Option<Res<'w, ShownRealm>>,
}

impl LandAround<'_, '_> {
    /// Whether the land is drawn around the local player, and where it was put in its realm: what it is told of its own
    /// place comes beside the land, and may still be of the one left. `None` while there is no player.
    fn is_drawn(&self) -> Option<bool> {
        let feet = self.players.iter().next()?;
        let Some(sight) = &self.sight else {
            return Some(true);
        };
        let view = effective_view_distance(
            self.asked.as_deref().copied().unwrap_or_default(),
            self.granted.as_deref().copied().unwrap_or_default(),
        );
        let arrival = self.realm.as_ref().and_then(|realm| realm.arrival());
        let arrived = arrival.is_none_or(|arrival| sight.is_drawn_around(arrival, view));
        let around = |feet: &SimPos| sight.is_drawn_around(feet.0.block().chunk(), view);
        Some(arrived && feet.is_some_and(around))
    }

    /// What players read of the realm the player was put in; `None` in the main one.
    fn realm_name(&self, texts: &Texts) -> Option<String> {
        Some(texts.name("realm", self.realm.as_ref()?.name()?))
    }
}

/// The line and the bar while a server's files come, at `received` bytes of `total`.
fn show_download(
    (received, total): (u64, u64),
    texts: &Texts,
    bars: &mut Query<'_, '_, &mut Visibility, With<MenuProgress>>,
    fills: &mut Query<'_, '_, &mut Node, With<MenuProgressFill>>,
) -> String {
    let megabytes = |bytes: u64| format!("{:.1}", bytes as f64 / f64::from(1 << 20));
    let share = 100.0 * received as f32 / total.max(1) as f32;
    for mut bar in bars {
        bar.set_if_neq(Visibility::Inherited);
    }
    for mut fill in fills {
        let width = Val::Percent(share.min(100.0));
        if fill.width != width {
            fill.width = width;
        }
    }
    texts.say(
        "mossholm.loading.files",
        &[&megabytes(received), &megabytes(total)],
    )
}

/// Keeps the line in step with what is awaited; removes the screen once the local player exists
/// and the land around it is drawn, or has been awaited for `land_timeout_ms`.
pub(super) fn follow_loading(
    phase: Option<Res<'_, State<ClientPhase>>>,
    land: LandAround<'_, '_>,
    (time, texts): (Res<'_, Time<Real>>, Res<'_, Texts>),
    downloading: Option<Res<'_, Downloading>>,
    mut bars: Query<'_, '_, &mut Visibility, With<MenuProgress>>,
    mut fills: Query<'_, '_, &mut Node, With<MenuProgressFill>>,
    settings: Option<Res<'_, ConnectionSettings>>,
    mut screens: Query<'_, '_, (Entity, &mut LoadingScreen)>,
    mut lines: Query<'_, '_, &mut Text, With<LoadingText>>,
    mut commands: Commands<'_, '_>,
) {
    let drawn = land.is_drawn();
    if let Some(drawn) = drawn {
        let longest = Duration::from_millis(
            settings
                .as_ref()
                .map_or(ConnectionSettings::default().land_timeout_ms, |settings| {
                    settings.land_timeout_ms
                }),
        );
        for (entity, mut screen) in &mut screens {
            screen.waited += time.delta();
            if !drawn && screen.waited < longest {
                continue;
            }
            if !drawn {
                warn!(waited = ?screen.waited, "the land around the player is not drawn yet");
            }
            commands.entity(entity).despawn();
        }
    }
    let wanted = match downloading.and_then(|downloading| downloading.0) {
        Some(download) => show_download(download, &texts, &mut bars, &mut fills),
        None => {
            for mut bar in &mut bars {
                bar.set_if_neq(Visibility::Hidden);
            }
            let phase = phase.map(|phase| *phase.get());
            match land.realm_name(&texts) {
                Some(realm) => texts.say(REALM_TEXT, &[&realm]),
                None if drawn.is_some() => texts.get(LAND_TEXT),
                None => texts.get(loading_text(phase)),
            }
        }
    };
    for mut line in &mut lines {
        if line.0 != wanted {
            line.0.clone_from(&wanted);
        }
    }
}

#[cfg(test)]
mod tests;
