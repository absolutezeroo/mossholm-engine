//! The skies, the client's side (ADR 0080): the hour it is here, computed from what the server says
//! when it changes ([`hour`]). What it looks like is drawn by `shading`.

pub mod hour;

pub use hour::SkyTime;

pub(crate) fn plugin(app: &mut bevy::prelude::App) {
    app.add_plugins(hour::plugin);
}
