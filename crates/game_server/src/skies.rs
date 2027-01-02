//! The skies, the server's side: what hour it is ([`day`], ADR 0080) and what weather ([`weather`],
//! ADR 0081), which the players' clients compute from what they are told when either changes.

use bevy::prelude::*;
use game_content::skies::{PackSkies, SkyRules};

use crate::realm::{MainState as _, begins_as_main, follow};
use crate::schedule::{ServerSet, Step};

mod day;
pub(crate) mod told;
mod weather;

pub use day::WorldDay;
pub use weather::WorldWeather;
pub(crate) use weather::{MAX_FORCED, Refused, Stretch};

/// The sky over a realm: one of the packs', by its place among them (`PackSkies::place_of`), or the world's.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct RealmSky(pub Option<u16>);

impl RealmSky {
    /// What it says, with its name, `skies` being those of the packs; `None`: it says nothing, and is a fixed one.
    pub(crate) fn rules(self, skies: &PackSkies) -> Option<(&str, &SkyRules)> {
        match self.0 {
            Some(place) => skies.at(place),
            None => skies.world(),
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_main::<RealmSky>();
    begins_as_main::<WorldDay>(app.world_mut());
    begins_as_main::<WorldWeather>(app.world_mut());
    app.add_observer(told::leave_land);
    app.add_systems(
        Update,
        // Before the chunks: a client that enters knows the hour and the weather before it draws
        // any. The senders of this stage on the world channel come one after the other.
        (
            (follow::<WorldDay>, follow::<WorldWeather>),
            told::tell_day,
            told::tell_weather.in_set(Step::TellWeather),
        )
            .chain()
            .in_set(ServerSet::Send)
            .after(crate::world::send_sky_changes)
            .before(Step::SendChunks)
            .run_if(crate::schedule::running),
    );
}
