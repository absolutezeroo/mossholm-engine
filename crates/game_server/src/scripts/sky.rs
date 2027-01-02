//! The hour and the weather as scripts read them, change them and are told of them.

use crate::realm::{EachOwn, Realms};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::skies::SkyRules;
use game_persistence::RealmId;
use game_script::{Event, TimePartEvent, WeatherChangedEvent};
use game_sim::{DAY_HOURS, DayAnchor, HOUR, MAX_RATE, NORMAL_RATE, Skies, TICK_HZ};

use crate::skies::{MAX_FORCED, RealmSky, Refused, Stretch, WorldDay, WorldWeather};
use crate::world::ChunkSaves;

/// The longest a script may ask a weather for, as `/weather`: a week.
const MOST_SECONDS: f64 = 7.0 * 24.0 * 60.0 * 60.0;

/// The sky as scripts read it.
#[derive(Clone)]
pub(super) struct SkyView {
    /// From 0 to under 24.
    pub hour: f64,
    /// From 1.
    pub day: u32,
    pub weather: Option<String>,
    /// Seconds, `None` for a weather that holds until asked otherwise.
    pub weather_left: Option<f64>,
}

impl Default for SkyView {
    fn default() -> Self {
        Self::NONE
    }
}

impl SkyView {
    /// What is read where there is no sky: that of one without a day nor a weather.
    pub const NONE: Self = Self {
        hour: 12.0,
        day: 1,
        weather: None,
        weather_left: None,
    };

    fn of(day: &WorldDay, spell: Option<Stretch>, rules: Option<&SkyRules>, now: u64) -> Self {
        let anchor = day.anchor();
        let name = |spell: Stretch| {
            let (name, _) = rules?.weathers.get(usize::from(spell.weather))?;
            Some(name.clone())
        };
        // A stretch is far shorter than what a `u32` of ticks holds.
        let seconds = |until: u64| {
            let ticks = u32::try_from(until.saturating_sub(now)).unwrap_or(u32::MAX);
            f64::from(ticks) / f64::from(TICK_HZ)
        };
        Self {
            hour: f64::from(anchor.hour(now)) / f64::from(HOUR),
            day: anchor.moment(now).day.saturating_add(1),
            weather: spell.and_then(name),
            weather_left: spell.and_then(|spell| spell.until).map(seconds),
        }
    }

    /// The sky at `now` by its `rules`, for who only reads it.
    pub fn at(day: &WorldDay, weather: &WorldWeather, rules: Option<&SkyRules>, now: u64) -> Self {
        let spell = rules.and_then(|rules| weather.at(rules, now));
        Self::of(day, spell, rules, now)
    }
}

/// What the scripts were last told of.
#[derive(Default)]
pub(super) struct Told {
    /// `None` before the first look: nothing is told as the server starts.
    part: Option<Option<usize>>,
    weather: Option<Option<u8>>,
    /// The weather's spell, worked out again when it ends or is changed.
    spell: Option<Stretch>,
    /// What it was worked out from.
    of: WorldWeather,
}

/// The skies of the realms. Those that no command and no script changed are as the main one's, a tick later.
#[derive(SystemParam)]
pub(super) struct Sky<'w, 's> {
    days: EachOwn<'w, 's, WorldDay>,
    weathers: EachOwn<'w, 's, WorldWeather>,
    skies: Option<Res<'w, Skies>>,
    /// The sky of each realm.
    of: Realms<'w, 's, Option<&'static RealmSky>>,
    /// Of the main realm, the only one whose sky is told of.
    told: Local<'s, Told>,
}

impl Sky<'_, '_> {
    /// The events of what became of the main realm's sky since the last look, but for what [`Self::settle`]
    /// took note of.
    pub fn news(&mut self, now: u64) -> [Option<Event>; 2] {
        let part = self.part(now);
        let weather = self.spell(now).map(|spell| spell.weather);
        let new_part = self.told.part.replace(part).is_some_and(|old| old != part);
        let old = self.told.weather.replace(weather);
        let new_weather = old.is_some_and(|old| old != weather);
        let rules = rules(self.skies.as_deref(), self.under(RealmId::MAIN));
        let part = part.filter(|_| new_part).and_then(|part| {
            let name = rules?.parts.get(part)?.name.clone();
            Some(Event::TimePart(TimePartEvent { part: name }))
        });
        let weather = weather.filter(|_| new_weather).and_then(|weather| {
            let weather = rules?.weathers.get(usize::from(weather))?.0.clone();
            Some(Event::WeatherChanged(WeatherChangedEvent { weather }))
        });
        [part, weather]
    }

    /// Takes the sky of `realm` as it is for told, a script having changed it: that raises no event.
    fn settle(&mut self, realm: RealmId, now: u64) {
        if !realm.is_main() {
            return;
        }
        self.told.part = Some(self.part(now));
        self.told.weather = Some(self.spell(now).map(|spell| spell.weather));
    }

    pub fn view(&mut self, realm: RealmId, now: u64) -> SkyView {
        let rules = rules(self.skies.as_deref(), self.under(realm));
        let kept = realm
            .is_main()
            .then(|| spell_of(&self.weathers, rules, &mut self.told, now));
        let (Some(day), Some(weather)) = (self.days.get(realm), self.weathers.get(realm)) else {
            return SkyView::NONE;
        };
        match kept {
            Some(spell) => SkyView::of(day, spell, rules, now),
            None => SkyView::at(day, weather, rules, now),
        }
    }

    pub fn set_hour(
        &mut self,
        realm: RealmId,
        hour: f64,
        now: u64,
        saves: &mut ChunkSaves,
    ) -> Result<(), String> {
        // What is no number is in no range.
        if !(0.0..24.0).contains(&hour) {
            return Err("an hour is from 0 to under 24".to_owned());
        }
        // Under a day's hours once clamped, so the cast keeps it.
        let hour = ((hour * f64::from(HOUR)).round() as u32).min(DAY_HOURS - 1);
        self.change_day(realm, now, saves, |anchor| anchor.forward_to(now, hour))
    }

    pub fn set_rate(
        &mut self,
        realm: RealmId,
        times: f64,
        now: u64,
        saves: &mut ChunkSaves,
    ) -> Result<(), String> {
        let most = MAX_RATE / NORMAL_RATE;
        if !(0.0..=f64::from(most)).contains(&times) {
            return Err(format!("the hours pass 0 to {most} times as fast"));
        }
        // At most `MAX_RATE`, so the cast keeps it.
        let rate = (times * f64::from(NORMAL_RATE)).round() as u32;
        self.change_day(realm, now, saves, |anchor| anchor.at_rate(now, rate))
    }

    pub fn set_weather(
        &mut self,
        realm: RealmId,
        (name, seconds): (&str, Option<f64>),
        now: u64,
        saves: &mut ChunkSaves,
    ) -> Result<(), String> {
        let rules =
            rules(self.skies.as_deref(), self.under(realm)).ok_or("the sky has no weather")?;
        let mut weather = self.weathers.get_mut(realm).ok_or(NOT_OPEN)?;
        let spell = weather.at(rules, now).ok_or("the sky has no weather")?;
        let number = (rules.weathers.iter())
            .position(|(held, _)| held == name)
            .ok_or_else(|| format!("no weather {name:?}"))?;
        let lasts = match seconds {
            None => None,
            // Under a week of ticks, so the cast keeps it.
            Some(seconds) if (1.0..=MOST_SECONDS).contains(&seconds) => {
                Some((seconds * f64::from(TICK_HZ)).round() as u64)
            }
            Some(_) => return Err("a weather is asked for 1 second to a week".to_owned()),
        };
        // Held already as asked: nothing more to remember.
        if lasts.is_none()
            && spell.until.is_none()
            && usize::from(spell.weather) == number
            && weather.is_forced(rules, now)
        {
            return Ok(());
        }
        let forced = weather.force(Some((name, lasts)), now, (realm, saves));
        forced.map_err(refused)?;
        self.weathers.is_its_own(realm);
        self.settle(realm, now);
        Ok(())
    }

    pub fn free_weather(
        &mut self,
        realm: RealmId,
        now: u64,
        saves: &mut ChunkSaves,
    ) -> Result<(), String> {
        let rules =
            rules(self.skies.as_deref(), self.under(realm)).ok_or("the sky has no weather")?;
        let mut weather = self.weathers.get_mut(realm).ok_or(NOT_OPEN)?;
        if !weather.is_forced(rules, now) {
            return Ok(());
        }
        (weather.force(None, now, (realm, saves))).map_err(refused)?;
        self.weathers.is_its_own(realm);
        self.settle(realm, now);
        Ok(())
    }

    fn change_day(
        &mut self,
        realm: RealmId,
        now: u64,
        saves: &mut ChunkSaves,
        ask: impl FnOnce(&DayAnchor) -> DayAnchor,
    ) -> Result<(), String> {
        let mut day = self.days.get_mut(realm).ok_or(NOT_OPEN)?;
        if day.anchor().parts.parts().is_empty() {
            return Err("the sky has no day".to_owned());
        }
        let next = ask(day.anchor());
        if !day.change(next, realm, saves) {
            return Err("the world can no longer be saved".to_owned());
        }
        self.days.is_its_own(realm);
        self.settle(realm, now);
        Ok(())
    }

    /// The sky that is over `realm`.
    fn under(&self, realm: RealmId) -> RealmSky {
        (self.of.get(realm).flatten().copied()).unwrap_or_default()
    }

    /// The part of the main realm's day at `now`, by its place in the sky's.
    fn part(&self, now: u64) -> Option<usize> {
        let anchor = self.days.get(RealmId::MAIN)?.anchor();
        anchor.parts.part_at(anchor.moment(now).ticks)
    }

    fn spell(&mut self, now: u64) -> Option<Stretch> {
        let rules = rules(self.skies.as_deref(), self.under(RealmId::MAIN));
        spell_of(&self.weathers, rules, &mut self.told, now)
    }
}

/// The weather of the main realm at `now`: as `told` has it while that holds.
fn spell_of(
    weathers: &EachOwn<'_, '_, WorldWeather>,
    rules: Option<&SkyRules>,
    told: &mut Told,
    now: u64,
) -> Option<Stretch> {
    let rules = rules?;
    let weather = weathers.get(RealmId::MAIN)?;
    let holds = (told.spell)
        .is_some_and(|spell| spell.from <= now && spell.until.is_none_or(|until| now < until));
    if !holds || told.of != *weather {
        told.of.clone_from(weather);
        told.spell = weather.at(rules, now);
    }
    told.spell
}

/// What is said of a realm that is not open.
pub(super) const NOT_OPEN: &str = "that realm is not open";

/// The rules of the sky `of`, apart from [`Sky`] so that its other fields stay free.
pub(super) fn rules(skies: Option<&Skies>, of: RealmSky) -> Option<&SkyRules> {
    of.rules(skies?).map(|(_, rules)| rules)
}

fn refused(why: Refused) -> String {
    match why {
        Refused::Full => format!("{MAX_FORCED} weathers are remembered already"),
        Refused::Halted => "the world can no longer be saved".to_owned(),
    }
}

#[cfg(test)]
mod tests;
