//! The client's UI kit (step M0-4 of `reports/First game menu M0.md`): thin wrappers over
//! Bevy 0.20's headless `bevy_ui_widgets`, styled from one [`theme::UiTheme`]. Never the
//! deprecated `bevy_ui::Interaction` / `bevy_ui::Button`.
//!
//! - `theme`: [`theme::UiTheme`], sizes and colours of every widget.
//! - `button`: [`button::button`], a themed button that emits `Activate` on click, Enter or
//!   Space, and [`button::UiButton`], its name.

pub mod button;
pub mod theme;

use bevy::input_focus::tab_navigation::TabNavigationPlugin;
use bevy::prelude::*;

pub fn plugin(app: &mut App) {
    // `DefaultPlugins` registers the widgets and input focus, not Tab navigation.
    if !app.is_plugin_added::<TabNavigationPlugin>() {
        app.add_plugins(TabNavigationPlugin);
    }
    app.add_plugins((theme::plugin, button::plugin));
}
