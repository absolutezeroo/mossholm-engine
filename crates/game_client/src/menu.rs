//! The menus (ADR 0028, step M0-4 of `reports/First game menu M0.md`), built from the UI kit
//! (`crate::ui`). Each screen lives while its state does (`DespawnOnExit`).
//!
//! - `title`: the title screen of `AppState::Title`: Solo ([`PlaySolo`], offered when the
//!   binary can start a world: [`SoloAvailable`]), Quit, and the last session's notice.

mod title;

pub use title::{PlaySolo, SoloAvailable, TitleAction};

use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    app.add_plugins(title::plugin);
}
