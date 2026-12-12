//! The menus (ADR 0028, steps M0-4 and M0-6 of `reports/First game menu M0.md`), built from
//! the UI kit (`crate::ui`). The title's screens are a sub-state of `AppState::Title`
//! ([`MenuScreen`]); each screen is spawned on entering its state with `DespawnOnExit`.
//!
//! - `title`: the main screen: Solo (offered when the binary can start a world:
//!   [`SoloAvailable`]), Quit, and the last session's notice.
//! - `solo`: the world list ([`WorldList`], filled by the binary): Play, Delete with a
//!   confirmation, New world, Back; every action is a [`SoloRequest`] the binary answers.
//! - `create`: the new world form: a name and an optional seed ([`SoloRequest::Create`]).

mod create;
mod solo;
mod title;

pub use create::{UiField, read_form};
pub use solo::{SoloRequest, WorldEntry, WorldList, WorldStatus, last_played_text};
pub use title::{SoloAvailable, TitleAction};

use bevy::prelude::*;

use crate::app_state::AppState;

/// The screen shown while on the title.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(AppState = AppState::Title)]
pub enum MenuScreen {
    #[default]
    Main,
    Solo,
    CreateWorld,
}

pub fn plugin(app: &mut App) {
    app.add_sub_state::<MenuScreen>()
        .add_plugins((title::plugin, solo::plugin, create::plugin));
}
