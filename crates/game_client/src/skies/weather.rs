//! What weather it is here ([`SkyWeather`], ADR 0081): the server says the spells around the moment when
//! one begins; from there it is a function of the world's clock, the same for every client.
//!
//! [`WeatherShares`] is how much of each is seen while one takes the place of another. A weather that
//! comes while the last one was still coming takes the place of what was seen, not of a weather that
//! never wholly came: nothing jumps.

use bevy::prelude::*;
use game_content::skies::looks::changes::{Comes, WeatherLook};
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

/// How much of a weather is there: of its sky with its light and its fog, of its clouds, and of what
/// falls.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Parts {
    pub sky: f32,
    pub clouds: f32,
    pub falling: f32,
}

impl Parts {
    const WHOLE: Self = Self {
        sky: 1.0,
        clouds: 1.0,
        falling: 1.0,
    };

    /// What is left of it once `coming` of another is there.
    fn less(self, coming: Self) -> Self {
        Self {
            sky: self.sky * (1.0 - coming.sky),
            clouds: self.clouds * (1.0 - coming.clouds),
            falling: self.falling * (1.0 - coming.falling),
        }
    }
}

/// How much of each weather is seen (module doc): 1 in all, for each part.
#[derive(Resource, Default, Debug)]
pub(crate) struct WeatherShares {
    /// The spell that comes: its weather, and when it began.
    spell: Option<(u8, u64)>,
    /// What was seen when it began.
    before: Vec<(u8, Parts)>,
    now: Vec<(u8, Parts)>,
}

impl WeatherShares {
    pub fn iter(&self) -> impl Iterator<Item = (u8, Parts)> {
        self.now.iter().copied()
    }

    /// As it is at `passing`, whose weather looks like `look` and comes in `comes_s` seconds.
    pub fn follow(&mut self, passing: Option<Passing>, look: Option<&WeatherLook>, comes_s: f32) {
        let Some(passing) = passing else {
            *self = Self::default();
            return;
        };
        let spell = Some((passing.present, passing.from));
        if self.spell != spell {
            self.before = if self.spell.is_some() {
                std::mem::take(&mut self.now)
            } else {
                // Entering a world, perhaps while a weather comes.
                let before = passing.before.unwrap_or(passing.present);
                vec![(before, Parts::WHOLE)]
            };
            self.spell = spell;
        }
        let share = passing.since_s / comes_s.max(0.1);
        let comes = |part: fn(&WeatherLook) -> Comes| look.map(part).unwrap_or_default().at(share);
        let coming = Parts {
            sky: comes(|look| look.sky_comes),
            clouds: comes(|look| look.clouds_come),
            falling: comes(|look| look.falling_comes),
        };
        self.now.clear();
        if coming != Parts::WHOLE {
            let left = (self.before.iter()).map(|(weather, held)| (*weather, held.less(coming)));
            self.now.extend(left);
        }
        // There already: a spell of the same weather, or one that comes back before it was gone.
        match self
            .now
            .iter_mut()
            .find(|(other, _)| *other == passing.present)
        {
            Some((_, held)) => {
                held.sky += coming.sky;
                held.clouds += coming.clouds;
                held.falling += coming.falling;
            }
            None => self.now.push((passing.present, coming)),
        }
    }
}

/// `WorldToClient::Weather` applied, in the order of the world's messages.
pub(crate) fn tell(weather: &mut SkyWeather, now: WeatherNow) {
    weather.0 = Some(now);
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<SkyWeather>()
        .init_resource::<WeatherShares>();
    crate::session::land::reset_with_land::<SkyWeather>(app);
    crate::session::land::reset_with_land::<WeatherShares>(app);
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

    /// A weather of which `falling` of what falls is seen, and nothing else.
    pub fn part_falling(falling: f32) -> Parts {
        Parts {
            sky: 0.0,
            clouds: 0.0,
            falling,
        }
    }

    /// Shares as they are said.
    pub fn shares(list: &[(u8, Parts)]) -> WeatherShares {
        WeatherShares {
            now: list.to_vec(),
            ..WeatherShares::default()
        }
    }

    fn passing(before: Option<u8>, present: u8, from: u64, since_s: f32) -> Option<Passing> {
        Some(Passing {
            before,
            present,
            from,
            since_s,
        })
    }

    /// How much is seen of the sky and of the clouds of `weather`.
    fn seen(shares: &WeatherShares, weather: u8) -> (f32, f32) {
        let found = shares.now.iter().find(|(other, _)| *other == weather);
        found.map_or((0.0, 0.0), |(_, parts)| (parts.sky, parts.clouds))
    }

    /// The clouds first, the sky after, and the two weathers always make a whole.
    #[test]
    fn a_weather_comes_part_after_part() {
        let look = WeatherLook {
            clouds_come: Comes(0.0, 0.5),
            sky_comes: Comes(0.5, 1.0),
            ..WeatherLook::default()
        };
        let mut shares = WeatherShares::default();
        let mut at = |since_s| {
            shares.follow(passing(Some(1), 2, 100, since_s), Some(&look), 60.0);
            let (one, two) = (seen(&shares, 1), seen(&shares, 2));
            assert!((one.0 + two.0 - 1.0).abs() < 1e-5);
            assert!((one.1 + two.1 - 1.0).abs() < 1e-5);
            two
        };
        assert_eq!(at(0.0), (0.0, 0.0));
        assert_eq!(at(15.0), (0.0, 0.5));
        assert_eq!(at(30.0), (0.0, 1.0));
        assert_eq!(at(60.0), (1.0, 1.0));
        assert_eq!(shares.now.len(), 1, "the first is gone");
    }

    /// Three weathers asked for ten seconds apart, each coming in fifteen: what is seen never jumps.
    #[test]
    fn a_change_within_a_change_does_not_jump() {
        let mut shares = WeatherShares::default();
        shares.follow(passing(Some(1), 2, 0, 0.0), None, 15.0);
        let mut last = [1.0, 0.0, 0.0];
        for frame in 1..2_400_u16 {
            let (before, weather, from, begun) = match frame {
                ..600 => (1, 2, 0, 0),
                600..1_200 => (2, 3, 300, 600),
                1_200.. => (3, 1, 600, 1_200),
            };
            let since_s = f32::from(frame - begun) / 60.0;
            shares.follow(passing(Some(before), weather, from, since_s), None, 15.0);
            let now = [1, 2, 3].map(|weather| seen(&shares, weather).0);
            for (was, is) in last.iter().zip(now) {
                assert!((was - is).abs() < 0.01, "{last:?} then {now:?} at {frame}");
            }
            assert!((now.iter().sum::<f32>() - 1.0).abs() < 1e-4);
            last = now;
        }
        assert_eq!(last, [1.0, 0.0, 0.0]);
        // Out of the world.
        shares.follow(None, None, 15.0);
        assert_eq!(shares.iter().count(), 0);
    }

    /// One who enters long after it came sees it whole, at once.
    #[test]
    fn entering_shows_the_weather_as_it_is() {
        let mut shares = WeatherShares::default();
        shares.follow(passing(Some(1), 2, 0, 500.0), None, 60.0);
        assert_eq!(shares.now, [(2, Parts::WHOLE)]);
        let mut shares = WeatherShares::default();
        shares.follow(passing(None, 2, 0, 0.0), None, 60.0);
        assert_eq!(seen(&shares, 2), (1.0, 1.0));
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
