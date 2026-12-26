//! The skies, the server's side (ADR 0080): what hour it is, which the players' clients compute from
//! what they are told when it changes.

use bevy::prelude::*;

mod day;

pub use day::WorldDay;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<WorldDay>();
}
