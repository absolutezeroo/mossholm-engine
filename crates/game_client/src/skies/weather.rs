//! What weather it is here ([`SkyWeather`], ADR 0081): the server says the spells around the moment when
//! one begins; from there it is a function of the world's clock, the same for every client.

use bevy::prelude::*;
use game_protocol::{WeatherNow, WeatherSpell};
use game_sim::TICK_HZ;

use super::hour::Moment;

/// The weather here (module doc).
#[derive(Resource, Clone, Copy, Default, Debug)]
pub struct SkyWeather(Option<WeatherNow>);

/// A weather, and the one it takes the place of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Passing {
    /// The place of each among those the rules of the world's sky list.
    pub before: Option<u8>,
    pub present: u8,
    /// The world's clock when it began, in ticks.
    pub from: u64,
    /// The seconds passed since.
    pub since_s: f32,
}

impl SkyWeather {
    /// The weather at `moment`; `None` until the server says it, or in a world without any.
    #[must_use]
    pub fn at(&self, moment: &Moment) -> Option<Passing> {
        let told = self.0?;
        let begun = |spell: &WeatherSpell| spell.from <= moment.clock;
        let (before, present) = match told.next.filter(begun) {
            Some(next) => (Some(told.present), next),
            None => (told.previous, told.present),
        };
        let ticks = moment.clock.saturating_sub(present.from) as f32 + moment.between;
        Some(Passing {
            before: before.map(|spell| spell.weather),
            present: present.weather,
            from: present.from,
            since_s: ticks / TICK_HZ as f32,
        })
    }
}

/// `WorldToClient::Weather` applied, in the order of the world's messages.
pub(crate) fn tell(weather: &mut SkyWeather, now: WeatherNow) {
    weather.0 = Some(now);
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<SkyWeather>();
    crate::session::reset_on_leave::<SkyWeather>(app);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The weather `present` since clock 0, or having taken the place of `before` at `from`.
    pub fn told(before: Option<u8>, present: u8, from: u64) -> SkyWeather {
        SkyWeather(Some(WeatherNow {
            previous: before.map(|weather| WeatherSpell { weather, from: 0 }),
            present: WeatherSpell {
                weather: present,
                from,
            },
            next: None,
        }))
    }

    fn at(clock: u64) -> Moment {
        Moment {
            hour: 12.0,
            lived: 12.0,
            first: 0.0,
            clock,
            between: 0.5,
        }
    }

    /// One spell gives way to the next on its own, whether or not the server spoke again; a client a
    /// little behind sees it begin.
    #[test]
    fn the_next_spell_begins_by_itself() {
        let second = u64::from(TICK_HZ);
        let spell = |weather, from| WeatherSpell { weather, from };
        let weather = SkyWeather(Some(WeatherNow {
            previous: Some(spell(4, 0)),
            present: spell(5, 10 * second),
            next: Some(spell(6, 20 * second)),
        }));
        let seen = |clock| {
            let passing = weather.at(&at(clock)).unwrap();
            (passing.before, passing.present, passing.since_s.round())
        };
        assert_eq!(seen(9 * second), (Some(4), 5, 0.0));
        assert_eq!(seen(13 * second), (Some(4), 5, 3.0));
        assert_eq!(seen(20 * second), (Some(5), 6, 0.0));
        assert_eq!(seen(80 * second), (Some(5), 6, 60.0));
        assert_eq!(SkyWeather::default().at(&at(0)), None);
        let never = told(None, 3, u64::MAX);
        assert_eq!(never.at(&at(0)).unwrap().since_s.round(), 0.0);
    }
}
