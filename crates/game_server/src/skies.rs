//! The skies, the server's side (ADR 0080): what hour it is, which the players' clients compute from
//! what they are told when it changes.

use bevy::prelude::*;

use crate::schedule::ServerSet;

mod day;
mod told;

pub use day::WorldDay;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<WorldDay>().add_systems(
        Update,
        // Before the chunks: a client that enters knows the hour before it draws any. The senders
        // of this stage on the world channel come one after the other.
        told::tell_day
            .in_set(ServerSet::Send)
            .after(crate::world::send_sky_changes)
            .before(crate::streaming::stream_chunks)
            .run_if(crate::shutdown::running),
    );
}
