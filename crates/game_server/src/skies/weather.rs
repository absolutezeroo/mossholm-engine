//! What weather it is ([`WorldWeather`], ADR 0081), at any date of the world's clock: the one a person
//! asked for then, else the one the world's own secret draws ([`walk`]). Nothing is stepped, and the
//! past stays as it was lived. Both are kept in the world's database, written in the transaction of the
//! tick that changes them; the secret never leaves the server.

mod walk;

use bevy::prelude::*;
use game_content::skies::{SkyRules, secret_draw};
use game_persistence::{MetaKey, RealmId};
use game_protocol::{WeatherNow, WeatherSpell};
use serde::{Deserialize, Serialize};

use crate::world::ChunkSaves;

#[cfg(test)]
mod tests;

/// The format of the record this build writes and reads.
const FORMAT: u32 = 1;

/// The most times a weather was asked for that a world remembers.
pub const MAX_FORCED: usize = 256;

/// The whole world has one weather: the first zone.
const ZONE: u32 = 0;

/// What a realm's own secret is drawn for, where a spell is drawn for its zone: no zone is as high.
const OF_A_REALM: u64 = u64::MAX;

/// What the weather is drawn with, from the operating system. Never sent, never logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Secret([u8; 32]);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// A weather a person asked for, by the name its pack gives it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Forced {
    weather: String,
    /// In ticks of the world's clock.
    from: u64,
    /// The first tick after it; `None`: until someone says otherwise.
    until: Option<u64>,
}

impl Forced {
    fn holds(&self, clock: u64) -> bool {
        self.from <= clock && self.until.is_none_or(|until| clock < until)
    }
}

/// `world_meta`'s `weather` (JSON).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    format: u32,
    secret: Secret,
    /// One after the other, none over the next.
    forced: Vec<Forced>,
}

/// A weather and the ticks it holds for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stretch {
    /// Its place in the rules of the world's sky.
    pub weather: u8,
    pub from: u64,
    /// The first tick after it; `None`: no end is known.
    pub until: Option<u64>,
}

/// Why a weather cannot be asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Refused {
    /// [`MAX_FORCED`] are remembered already.
    Full,
    /// The world can no longer be saved.
    Halted,
}

/// The world's weather (module doc). Without a world opened, or under a sky without one: none.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default)]
pub struct WorldWeather {
    kept: Option<Record>,
    /// The ticks after which what was asked for is forgotten: nothing asks for a date before.
    remembered: u64,
}

impl WorldWeather {
    /// The weather of a world under the sky `rules`, from what it `stored`, drawn with `secret` if it
    /// has none of its own; and why what it stored could not be read. Such a world has another weather,
    /// which damages nothing. What was asked for is remembered for `remembered` ticks.
    pub(crate) fn opened(
        stored: Option<&str>,
        rules: Option<&SkyRules>,
        secret: [u8; 32],
        remembered: u64,
    ) -> (Self, Option<String>) {
        let (kept, unread) = match stored.map(read) {
            Some(Ok(record)) => (Some(record), None),
            Some(Err(why)) => (None, Some(why)),
            None => (None, None),
        };
        // A sky that loses its weathers and has them again later finds the same.
        let has_weather = rules.is_some_and(|rules| rules.first_weather.is_some());
        let kept = kept.or_else(|| {
            (has_weather || unread.is_some()).then(|| Record {
                format: FORMAT,
                secret: Secret(secret),
                forced: Vec::new(),
            })
        });
        (Self { kept, remembered }, unread)
    }

    /// The weather of a new world, drawn with `secret`.
    #[must_use]
    pub fn first(rules: Option<&SkyRules>, secret: [u8; 32]) -> Self {
        Self::opened(None, rules, secret, u64::MAX).0
    }

    /// The weather of a realm of seed `seed` whose sky has `rules` of its own, beside this one of its world: the same each
    /// time the realm opens. It is drawn with what the world's secret makes of the seed, which alone foretells nothing.
    pub(crate) fn beside(&self, rules: &SkyRules, seed: u64) -> Self {
        // A world whose sky never had a weather has no secret.
        let of_the_world = (self.kept.as_ref()).map_or([0; 32], |kept| kept.secret.0);
        let drawn = secret_draw(&of_the_world, [OF_A_REALM, seed, 0]).map(u64::to_le_bytes);
        let mut secret = [0; 32];
        secret.copy_from_slice(drawn.as_flattened());
        Self::first(Some(rules), secret)
    }

    /// This one of a realm, with what was asked for in it, which it `stored`; or why that cannot be read.
    pub(crate) fn with_kept(&self, stored: &str) -> Result<Self, String> {
        Ok(Self {
            kept: Some(read(stored)?),
            remembered: self.remembered,
        })
    }

    /// The text the world's database keeps; `None` when there is nothing to keep.
    pub(crate) fn record(&self) -> Result<Option<String>, serde_json::Error> {
        self.kept.as_ref().map(serde_json::to_string).transpose()
    }

    /// The names that were asked for and that `rules` have no more: the weather was the drawn one then.
    pub(crate) fn gone<'a>(&'a self, rules: &'a SkyRules) -> impl Iterator<Item = &'a str> {
        (self.kept.iter())
            .flat_map(|kept| &kept.forced)
            .map(|forced| forced.weather.as_str())
            .filter(move |name| number_of(rules, name).is_none())
    }

    /// The weather at `clock` and until when it holds, under the sky `rules`.
    #[must_use]
    pub fn at(&self, rules: &SkyRules, clock: u64) -> Option<Stretch> {
        let kept = self.kept.as_ref()?;
        rules.first_weather?;
        let forced = || known(kept, rules);
        if let Some((held, weather)) = forced().find(|(forced, _)| forced.holds(clock)) {
            return Some(Stretch {
                weather,
                from: held.from,
                until: held.until,
            });
        }
        let epoch = clock / walk::EPOCH;
        let drawn = (walk::spells(rules, &kept.secret, ZONE, epoch).into_iter())
            .find(|spell| spell.until.is_none_or(|until| clock < until))?;
        // Between what was asked for before and after.
        let before = forced().filter_map(|(forced, _)| forced.until);
        let after = forced().map(|(forced, _)| forced.from);
        let from = before.filter(|until| *until <= clock).max();
        let until = after.filter(|from| clock < *from).min();
        Some(Stretch {
            weather: drawn.weather,
            from: drawn.from.max(from.unwrap_or(0)),
            until: drawn.until.into_iter().chain(until).min(),
        })
    }

    /// What clients are told at `clock`, and the tick from which it is something else.
    pub(super) fn told(&self, rules: &SkyRules, clock: u64) -> Option<(WeatherNow, Option<u64>)> {
        let spell = |found: Stretch| WeatherSpell {
            weather: found.weather,
            from: found.from,
        };
        let present = self.at(rules, clock)?;
        let previous = (present.from.checked_sub(1)).and_then(|before| self.at(rules, before));
        let next = present.until.and_then(|after| self.at(rules, after));
        let now = WeatherNow {
            previous: previous.map(spell),
            present: spell(present),
            next: next.map(spell),
        };
        Some((now, present.until))
    }

    /// In `realm`, whose this is, from `clock` on, the weather `name` for `lasts` ticks, or until someone says otherwise; `None`:
    /// the drawn one again. What it was before `clock` stays. Saved with this tick, else nothing
    /// changes.
    pub(crate) fn force(
        &mut self,
        asked: Option<(&str, Option<u64>)>,
        clock: u64,
        (realm, saves): (RealmId, &mut ChunkSaves),
    ) -> Result<(), Refused> {
        let Some(mut kept) = self.kept.clone() else {
            return Ok(());
        };
        for held in &mut kept.forced {
            if held.holds(clock) {
                held.until = Some(clock);
            }
        }
        // Asked for twice in a tick, the last one counts; and nothing ahead is left over.
        (kept.forced).retain(|held| {
            held.until.is_some_and(|until| {
                held.from < until.min(clock) && clock.saturating_sub(until) <= self.remembered
            })
        });
        if let Some((weather, lasts)) = asked {
            if kept.forced.len() >= MAX_FORCED {
                return Err(Refused::Full);
            }
            kept.forced.push(Forced {
                weather: weather.to_owned(),
                from: clock,
                until: lasts.map(|lasts| clock.saturating_add(lasts.max(1))),
            });
        }
        let next = Self {
            kept: Some(kept),
            remembered: self.remembered,
        };
        let text = match next.record() {
            Ok(text) => text.ok_or(Refused::Halted)?,
            Err(error) => {
                error!(%error, "the weather cannot be written");
                return Err(Refused::Halted);
            }
        };
        if !saves.record_meta(realm, MetaKey::Weather, text) {
            return Err(Refused::Halted);
        }
        *self = next;
        Ok(())
    }

    /// Whether a person asked for the weather of `clock`.
    pub(crate) fn is_forced(&self, rules: &SkyRules, clock: u64) -> bool {
        (self.kept.iter())
            .flat_map(|kept| known(kept, rules))
            .any(|(forced, _)| forced.holds(clock))
    }
}

/// What was asked for and that `rules` still have, each with its place there.
fn known<'a>(kept: &'a Record, rules: &'a SkyRules) -> impl Iterator<Item = (&'a Forced, u8)> + 'a {
    (kept.forced.iter())
        .filter_map(move |forced| Some((forced, number_of(rules, &forced.weather)?)))
}

/// The place of the weather `name` in `rules`.
fn number_of(rules: &SkyRules, name: &str) -> Option<u8> {
    (0..=u8::MAX)
        .zip(&rules.weathers)
        .find(|(_, (weather, _))| weather == name)
        .map(|(number, _)| number)
}

fn read(stored: &str) -> Result<Record, String> {
    let record: Record = serde_json::from_str(stored).map_err(|error| error.to_string())?;
    if record.format != FORMAT {
        let format = record.format;
        return Err(format!("format {format}, this build reads {FORMAT}"));
    }
    if record.forced.len() > MAX_FORCED {
        return Err(format!(
            "{} dates, at most {MAX_FORCED}",
            record.forced.len()
        ));
    }
    // Each ends after it begins, and before the next one does; the last may have no end.
    let mut before = 0;
    let mut open = false;
    for forced in &record.forced {
        if open || forced.from < before || forced.until.is_some_and(|until| until <= forced.from) {
            return Err(format!("dates out of order at {}", forced.from));
        }
        open = forced.until.is_none();
        before = forced.until.unwrap_or(forced.from);
    }
    Ok(record)
}
