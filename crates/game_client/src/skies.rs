//! The skies, the client's side (ADR 0080): the hour and the weather here, computed from what the server
//! says when either changes ([`hour`], [`weather`]), what the packs' skies look like ([`looks`]), and the
//! two put together ([`now`], [`clouds`], [`falling`], [`strikes`]), layer over layer ([`layers`]), with the biomes
//! around the player ([`biomes`]) and the roofs over it ([`cover`]). `shading` draws it.

pub mod biomes;
pub(crate) mod clouds;
pub mod cover;
pub(crate) mod falling;
pub mod hour;
mod layers;
pub mod looks;
pub(crate) mod now;
mod strikes;
pub mod weather;

pub use hour::SkyTime;
pub use weather::SkyWeather;

pub(crate) fn plugin(app: &mut bevy::prelude::App) {
    app.add_plugins((hour::plugin, weather::plugin));
}

/// What only an app that draws needs.
pub(crate) fn view_plugin(app: &mut bevy::prelude::App) {
    app.add_plugins((
        looks::plugin,
        now::plugin,
        clouds::plugin,
        falling::plugin,
        strikes::plugin,
    ));
}
