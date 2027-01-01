//! The client's UI kit (step M0-4 of `reports/First game menu M0.md`, options menu stage O-3):
//! thin wrappers over Bevy 0.20's headless `bevy_ui_widgets`, styled from one
//! [`theme::UiTheme`]. Never the deprecated `bevy_ui::Interaction` / `bevy_ui::Button`.
//!
//! - `theme`: [`theme::UiTheme`], sizes and colours of every widget.
//! - `font`: the default font, with accents (Bevy's is ASCII only).
//! - `button`: [`button::button`], a themed button that emits `Activate` on click, Enter or
//!   Space, and [`button::UiButton`], its name.
//! - `switch`, `slider`, `cycler`, `text_field`: what edits a value. Each tells its change with
//!   Bevy's `ValueChange<T>`, of its own `T` (`bool`, `f64`, `usize`, `String`).
//! - `choice`: a choice drawn by a look, in a list that opens or all in sight; it tells its change as the cycler.
//! - `popup`: what opens over a menu beside a button: where it goes, and what closes it.
//! - `look`: what a pack's look file says, as `bevy_ui` values.
//! - `appear`: how a menu opens.
//! - `fade`: what is over the game, as opaque as the player asks.
//! - `fit`: a picture that covers a node of another shape without being stretched.
//! - `responsive`: an element whose layout answers to the room its parent leaves it.
//! - `rich`: texts with words in a role's colour and pictures of items.
//! - `places`: where what is drawn over the game stands, each clear of the others.
//! - `tabs`: a strip of tabs; the screen spawns the panel of the chosen one, and only it (Tab
//!   stops on the widgets of a panel hidden with `Display::None`, Bevy 0.20.1).
//! - `scroll`: a scrolled column with its bar, which follows the keyboard's focus; as a list, no
//!   taller than its rows.
//! - `long`: a list of which only the rows near what is in sight are built; `window` says which.
//! - `focus`: Up and Down between rows, and the outline of the focused widget.
//! - `search`: the field that searches a list, and what empties it.
//! - `escape`: Escape presses the Back or Cancel of the screen shown.
//! - `recall`: the focus of a menu come back to, of a question, of a list filled again.

pub(crate) mod appear;
pub(crate) mod breathing;
pub mod button;
pub(crate) mod choice;
pub mod cycler;
pub(crate) mod escape;
pub(crate) mod fade;
pub mod fit;
pub mod focus;
pub mod font;
pub(crate) mod long;
pub mod look;
pub(crate) mod origin;
pub(crate) mod places;
pub(crate) mod popup;
pub(crate) mod recall;
pub mod responsive;
pub(crate) mod rich;
pub mod scale;
pub mod scroll;
pub(crate) mod search;
pub mod slider;
pub mod switch;
pub mod tabs;
pub mod text_field;
pub mod theme;
pub(crate) mod window;

use bevy::input_focus::tab_navigation::TabNavigationPlugin;
use bevy::prelude::*;

/// Something the player asked for is refused: what says why triggers it.
#[derive(Event, Clone, Copy, Debug)]
pub struct Refused;

pub fn plugin(app: &mut App) {
    // `DefaultPlugins` registers the widgets and input focus, not Tab navigation.
    if !app.is_plugin_added::<TabNavigationPlugin>() {
        app.add_plugins(TabNavigationPlugin);
    }
    app.add_plugins((theme::plugin, font::plugin, button::plugin))
        .add_plugins((switch::plugin, slider::plugin, cycler::plugin))
        .add_plugins((text_field::plugin, tabs::plugin))
        .add_plugins((
            scroll::plugin,
            focus::plugin,
            recall::plugin,
            appear::plugin,
            breathing::plugin,
            scale::plugin,
            fit::plugin,
            responsive::plugin,
            rich::plugin,
            fade::plugin,
            places::plugin,
        ));
}

#[cfg(test)]
pub(crate) mod test_support;
