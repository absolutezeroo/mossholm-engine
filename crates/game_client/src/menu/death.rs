//! The death screen (ADR 0086): while the server says that the local player does nothing by itself
//! (`MoveAbilities::inert`), what it died of and what led to it ([`Died`], [`lines`]), a button to come back and one to leave. The
//! world goes on behind it. Where each is and how it looks is the menu look `death` (`crate::looks`).
//!
//! It gives way to the pause and to the console, over which it would be drawn, and comes back after
//! them: Escape opens the pause as ever. While it is up the player's controls are off
//! (`player::input_gate`). Nothing here decides: the buttons ask the server, and the screen goes once
//! the player is alive.

use std::time::Duration;

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use game_sim::MoveAbilities;

use super::LoadingScreen;
use crate::ClientPhase;
use crate::app_state::AppState;
use crate::local_player::LocalPlayer;
use crate::looks::{self, Facts, Item, Menus, Parts};
use crate::net::death::AskComeBack;
use crate::player::input_gate::{Console, KeysTaken, Pause};
use crate::session::{Died, LeaveSession, LocalWorld};
use crate::statuses::looks::Looks as StatusLooks;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

mod lines;

/// How long its buttons do nothing at first: a click meant for the world the player was in comes too
/// late to be one for them.
const HELD: Duration = Duration::from_millis(500);

/// The death screen's root.
#[derive(Component)]
#[require(KeysTaken)]
pub struct DeathScreen;

/// What a button of the death screen does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum DeathAction {
    ComeBack,
    Quit,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Died>()
        .add_message::<AskComeBack>()
        .add_systems(
            Update,
            follow_death
                .run_if(in_state(ClientPhase::InGame))
                .in_set(crate::schedule::ClientSet::Ui),
        )
        .add_observer(on_activate);
    crate::session::reset_on_leave::<Died>(app);
}

/// What the screen follows of one frame to the next.
#[derive(Default)]
struct Shown {
    /// The player was dead.
    dead: bool,
    /// When it died, on the client's clock.
    since: Duration,
}

/// When its player died, for its buttons.
#[derive(Component)]
struct Since(Duration);

/// Shows the screen while the local player is dead and nothing else is over the world.
fn follow_death(
    mut commands: Commands<'_, '_>,
    mut before: Local<'_, Shown>,
    players: Query<'_, '_, &MoveAbilities, With<LocalPlayer>>,
    (pause, console): (
        Option<Res<'_, State<Pause>>>,
        Option<Res<'_, State<Console>>>,
    ),
    loading: Query<'_, '_, (), With<LoadingScreen>>,
    mut died: ResMut<'_, Died>,
    screens: Query<'_, '_, Entity, With<DeathScreen>>,
    (menus, theme, texts): (Res<'_, Menus>, Res<'_, UiTheme>, Res<'_, Texts>),
    status_looks: Option<Res<'_, StatusLooks>>,
    local: Option<Res<'_, LocalWorld>>,
    server: Option<Res<'_, AssetServer>>,
    time: Res<'_, Time<Real>>,
) {
    let dead = players.iter().any(|abilities| abilities.inert);
    if dead && !before.dead {
        before.since = time.elapsed();
    } else if before.dead && !dead {
        // Said of that death alone. Not while alive: the words may come before the death.
        *died = Died::default();
    }
    before.dead = dead;
    let shown = dead
        && loading.is_empty()
        && pause.is_none_or(|pause| *pause.get() == Pause::Running)
        && console.is_none_or(|console| *console.get() == Console::Closed);
    let redrawn = menus.is_changed() || theme.is_changed();
    if shown && !screens.is_empty() && !died.is_changed() && !redrawn {
        return;
    }
    for screen in &screens {
        commands.entity(screen).despawn();
    }
    if !shown {
        return;
    }
    let local = local.is_some();
    let since = before.since;
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        let action = match action {
            "come-back" => DeathAction::ComeBack,
            "quit-to-title" => DeathAction::Quit,
            _ => return false,
        };
        button.insert((action, Since(since)));
        true
    };
    let words = died
        .words
        .as_deref()
        .and_then(|key| texts.find(key))
        .unwrap_or_else(|| texts.get("mossholm.death.no_words"));
    let looks = status_looks.as_ref().map(|looks| &looks.0);
    let items = |list: &str| {
        if list == "harms" {
            lines::items(&died.lines, looks, &texts)
        } else {
            Vec::new()
        }
    };
    let facts = Facts {
        holds: &|condition| match condition {
            "local" => local,
            "remote" => !local,
            _ => false,
        },
        act: &act,
        value: &|value| (value == "words").then(|| words.clone()),
        items: &items,
        long: None,
        widget: &|_, _, _| None,
        notice: None,
        status: None,
        // A key held as the player died would press it.
        focus: false,
        backdrop: theme.backdrop,
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let despawn = DespawnOnExit(AppState::Session);
    if let Some(screen) = looks::spawn(&mut commands, "death", despawn, parts, facts) {
        commands.entity(screen).insert(DeathScreen);
        commands.run_system_cached(crate::player::camera::release_cursor);
    }
}

/// A button of the screen was activated (click, or Enter or Space while focused).
fn on_activate(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, (&DeathAction, &Since, Has<InteractionDisabled>)>,
    time: Res<'_, Time<Real>>,
    mut asks: MessageWriter<'_, AskComeBack>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, since, disabled)) = buttons.get(activate.entity) else {
        return;
    };
    if disabled || time.elapsed().saturating_sub(since.0) < HELD {
        return;
    }
    match action {
        DeathAction::ComeBack => {
            // Asked once; the screen goes when the server answers.
            commands.entity(activate.entity).insert(InteractionDisabled);
            asks.write(AskComeBack);
        }
        // It acts only in a session, once.
        DeathAction::Quit => commands.trigger(LeaveSession),
    }
}

#[cfg(test)]
mod tests;
