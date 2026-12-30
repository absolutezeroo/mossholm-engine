//! The menus (ADR 0028 of `reports/First game menu M0.md`), built from
//! the UI kit (`crate::ui`). The title's screens are a sub-state of `AppState::Title`
//! ([`MenuScreen`]); each screen is spawned on entering its state with `DespawnOnExit`.
//!
//! - `title`: the main screen: Solo (offered when the binary can start a world:
//!   [`SoloAvailable`]), Quit, and the last session's notice.
//! - `solo`: the world list ([`WorldList`], filled by the binary): Play, Delete with a
//!   confirmation, New world, Back; every action is a [`SoloRequest`] the binary answers.
//! - `create`: the new world form: a name, an optional seed, cheats, and the game and packs when
//!   there is something to choose ([`SoloRequest::Create`], [`InstalledGames`]).
//! - `multiplayer`: a server's address and Join (a UDP session; the `dev` feature only, until
//!   connect tokens exist).
//! - `loading`: from a session's start until the local player is in the world and the land around
//!   it is drawn, what the client waits for, over an opaque screen (no empty sky).
//! - `saving`: while leaving, "Saving world..." until the session's work is done.
//! - `look`: the menus laid out by packs (ADR 0079): the title, the pause, loading, saving, the
//!   display's question and what is drawn over the game.
//! - `block_bar`: in game, the block bar at its look's place, with what each place holds.
//! - `pause`: in game, Escape's pause menu ([`Pause`], a sub-state of `ClientPhase::InGame`):
//!   Resume, Options, and "Save and quit to title" or "Disconnect" ([`crate::session::LeaveSession`]).
//! - `death`: what the player died of, Come back, and quitting (ADR 0086).
//! - `keep_display`: "Keep this display mode?", after a switch to exclusive fullscreen.
//! - `escape`: Escape presses the Back or Cancel of the screen shown.
//! - `notices`: in game, what lasts and the player must know: the world no longer saves, the
//!   server does not answer.
//! - `options`: the settings, opened from the title and from the pause.

mod again;
mod block_bar;
mod create;
mod crosshair;
mod death;
mod escape;
mod keep_display;
mod loading;
mod multiplayer;
mod notices;
mod options;
mod pause;
mod saving;
pub(crate) mod search;
mod solo;
mod title;

pub use create::{AddOnChoice, GameChoice, InstalledGames, ModeChoice, UiField, read_form};
/// While either is up the player's controls are off (`crate::player::input_gate`).
pub(crate) use death::DeathScreen;
/// Escape closes a mod screen as it goes back on a menu screen (`crate::screens`).
pub(crate) use escape::EscapePresses;
pub(crate) use loading::LoadingScreen;
pub use multiplayer::{CAN_JOIN, JoinDefaults, parse_address};
#[cfg(feature = "debug_remote")]
pub(crate) use options::SettingRow;
pub use pause::Pause;
pub(crate) use pause::show_lan_status;
pub use solo::{
    DamagedSummary, MissingSummary, NewLandSummary, SoloRequest, WorldEntry, WorldList,
    WorldStatus, last_played_text, missing_panel_text,
};
pub use title::{SoloAvailable, TitleAction};

use bevy::prelude::*;

use crate::app_state::AppState;
use crate::ui::recall::Recall;

/// The screen shown while on the title.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(AppState = AppState::Title)]
pub enum MenuScreen {
    #[default]
    Main,
    Solo,
    CreateWorld,
    Multiplayer,
    Options,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<crate::texts::Texts>()
        .init_resource::<crate::looks::Menus>()
        .add_sub_state::<MenuScreen>()
        .add_plugins((title::plugin, solo::plugin, create::plugin))
        .add_plugins((loading::plugin, saving::plugin, multiplayer::plugin))
        .add_plugins((pause::plugin, notices::plugin, escape::plugin))
        // After the two states it is computed from.
        .add_plugins((options::plugin, keep_display::plugin, block_bar::plugin))
        .add_plugins((crosshair::plugin, death::plugin, search::plugin))
        .add_plugins((crate::previews::plugin, crate::ui::long::plugin))
        .add_plugins((crate::ui::popup::plugin, crate::ui::choice::plugin))
        .add_plugins((crate::looks::choices::plugin, crate::looks::tips::plugin, crate::looks::actions::plugin))
        .add_plugins((crate::messages::plugin, again::plugin))
        .add_systems(OnExit(AppState::Title), forget_the_way)
        // As the game starts, and each time the pause is left for it.
        .add_systems(OnEnter(Pause::Running), forget_the_way);
}

/// The title and the pause opened from here on start anew.
fn forget_the_way(recall: Option<ResMut<'_, Recall>>) {
    if let Some(mut recall) = recall {
        recall.forget();
    }
}

#[cfg(test)]
mod tests;
