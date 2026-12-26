//! The skies, the client's side (ADR 0080): the hour it is here, computed from what the server says
//! when it changes ([`hour`]), what the packs' skies look like ([`looks`]), and the two put together
//! ([`now`], [`clouds`]), with the biomes it varies by ([`biomes`]). `shading` draws it.

pub mod biomes;
mod clouds;
pub mod hour;
pub mod looks;
mod now;

pub use hour::SkyTime;

pub(crate) fn plugin(app: &mut bevy::prelude::App) {
    app.add_plugins(hour::plugin);
}

/// What only an app that draws needs.
pub(crate) fn view_plugin(app: &mut bevy::prelude::App) {
    app.add_plugins((looks::plugin, now::plugin, clouds::plugin));
}
