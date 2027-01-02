//! The skies, the server's side: what hour it is ([`day`], ADR 0080) and what weather ([`weather`],
//! ADR 0081), which the players' clients compute from what they are told when either changes.

use crate::realm::MainState as _;
use bevy::prelude::*;

use crate::schedule::{ServerSet, Step};

mod day;
pub(crate) mod told;
mod weather;

pub use day::WorldDay;
pub use weather::WorldWeather;
pub(crate) use weather::{MAX_FORCED, Refused, Stretch};

pub(crate) fn plugin(app: &mut App) {
    app.init_main::<WorldDay>()
        .init_main::<WorldWeather>()
        .add_systems(
            Update,
            // Before the chunks: a client that enters knows the hour and the weather before it draws
            // any. The senders of this stage on the world channel come one after the other.
            (told::tell_day, told::tell_weather.in_set(Step::TellWeather))
                .chain()
                .in_set(ServerSet::Send)
                .after(crate::world::send_sky_changes)
                .before(Step::SendChunks)
                .run_if(crate::schedule::running),
        );
}
