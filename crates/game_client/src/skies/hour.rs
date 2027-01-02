//! What hour it is here ([`SkyTime`], ADR 0080). The server says once what the hour was at one of
//! its ticks (`WorldToClient::DayTime`); from there it is a function of the tick this client
//! follows, the same for every client but for the few ticks each is ahead by.
//!
//! What is shown never jumps: when the server moves the hour, or the tick is corrected by much, the
//! gap is closed over real time ([`HourSettings`]), so a skipped night is seen to pass. The first
//! hour told is shown at once.

use bevy::prelude::*;
use game_protocol::DayTime;
use game_sim::{DayAnchor, DayParts, HOUR, MAX_RATE, Skies, TICK_HZ, Tick};

use crate::schedule::ClientSet;
use crate::session::land::{ShownRealm, reset_with_land};

#[cfg(test)]
pub(super) mod tests;

/// A turn of the clock.
const TURN: f64 = 24.0;

/// How the hour shown catches up (INV-22: the code's values, no player setting).
#[derive(Resource, Clone, Copy, PartialEq, Debug)]
pub struct HourSettings {
    /// The most real seconds it takes, whatever the gap.
    pub catch_up_s: f32,
    /// The hours from which it takes that long: a smaller gap takes its share of it.
    pub catch_up_hours: f32,
}

impl Default for HourSettings {
    fn default() -> Self {
        Self {
            catch_up_s: 4.0,
            catch_up_hours: 6.0,
        }
    }
}

/// The hour here (module doc).
#[derive(Resource, Clone, Default, Debug)]
pub struct SkyTime {
    told: Option<Told>,
    /// Something was told since the last frame.
    news: bool,
    shown: Option<Moment>,
    catch_up: CatchUp,
}

/// What the server said.
#[derive(Clone, Debug)]
struct Told {
    /// Its tick when the clock was the anchor's.
    tick: u32,
    running: bool,
    anchor: DayAnchor,
}

/// A moment of the sky, as it is shown.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Moment {
    /// The hour of the clock, from 0 to under 24.
    pub hour: f32,
    /// The hours passed since the first day began, to follow what turns slower than a day.
    pub lived: f64,
    /// The hour at which a day begins.
    pub first: f32,
    /// The world's clock, in ticks: where what drifts with time is. It never eases.
    pub clock: u64,
    /// How far the frame is from that tick to the next, 0 to 1; 0 while the clock stands still.
    pub between: f32,
}

impl Moment {
    /// The hours passed since the midnight before the first day began.
    #[must_use]
    pub fn since_midnight(&self) -> f64 {
        self.lived + f64::from(self.first)
    }
}

/// A gap being closed.
#[derive(Clone, Copy, Default, Debug)]
struct CatchUp {
    /// The hours what is shown was ahead by, when it opened.
    from: f64,
    spent_s: f32,
    lasts_s: f32,
}

impl CatchUp {
    fn new(gap: f64, settings: &HourSettings) -> Self {
        // Whole days are not shown passing.
        let from = gap % TURN;
        let share = (from.abs() as f32 / settings.catch_up_hours.max(0.01)).min(1.0);
        Self {
            from,
            spent_s: 0.0,
            lasts_s: settings.catch_up_s.max(0.0) * share,
        }
    }

    /// The hours what is shown is still ahead by.
    fn left(&self) -> f64 {
        if self.spent_s >= self.lasts_s {
            return 0.0;
        }
        let done = f64::from(self.spent_s / self.lasts_s);
        self.from * (1.0 - done * done * (3.0 - 2.0 * done))
    }
}

impl SkyTime {
    /// The moment shown; `None` until the server says it.
    #[must_use]
    pub fn moment(&self) -> Option<Moment> {
        self.shown
    }

    /// The server said it is `time`, in a sky whose day has `parts`. Nothing it may say fails: the
    /// rate and the ticks are held to what a day allows.
    fn tell(&mut self, time: DayTime, parts: DayParts) {
        self.told = Some(Told {
            tick: time.tick,
            running: time.running,
            anchor: DayAnchor {
                clock: time.clock,
                day: time.day,
                ticks: time.ticks.min(parts.ticks().saturating_sub(1)),
                rate: time.rate.min(MAX_RATE),
                parts,
            },
        });
        self.news = true;
    }

    /// The frame at `tick`, `between` it and the next (0 to 1), `spent_s` after the last one.
    fn advance(&mut self, tick: Tick, between: f32, spent_s: f32, settings: &HourSettings) {
        let Some(told) = &self.told else {
            return;
        };
        let clock = told.clock(tick);
        let hours = |clock| told.anchor.hours_lived(clock) as f64 / f64::from(HOUR);
        let mut lived = hours(clock);
        if told.running {
            lived += (hours(clock.saturating_add(1)) - lived) * f64::from(between);
        }
        let first = f64::from(told.anchor.first_hour()) / f64::from(HOUR);
        let last = self.shown;
        // A frame passes few ticks; more, or some back, is a tick corrected.
        let follows = |last: &Moment| {
            let most = last.clock.saturating_add(TICK_HZ.into());
            (last.clock..=most).contains(&clock)
        };
        self.catch_up.spent_s += spent_s;
        if let Some(last) = last
            && (std::mem::take(&mut self.news) || !follows(&last))
        {
            self.catch_up = CatchUp::new(last.lived - lived, settings);
        }
        self.news = false;
        let lived = lived + self.catch_up.left();
        // Rounded to the turn itself, midnight is its beginning.
        let hour = (first + lived).rem_euclid(TURN) as f32;
        self.shown = Some(Moment {
            hour: if hour < TURN as f32 { hour } else { 0.0 },
            lived,
            first: first as f32,
            clock,
            between: if told.running { between } else { 0.0 },
        });
    }
}

impl Told {
    /// The world's clock at `tick` of this client, which may be a little before the one told.
    fn clock(&self, tick: Tick) -> u64 {
        if !self.running {
            return self.anchor.clock;
        }
        let passed = tick.0.wrapping_sub(self.tick).cast_signed();
        self.anchor.clock.saturating_add_signed(passed.into())
    }
}

/// The parts of the day the server counts in: those of the world's sky, whichever is over the land shown, or those of an
/// hour that stands still where the realm has its own (ADR 0109).
fn parts_told(skies: Option<&Skies>, shown: Option<&ShownRealm>) -> Option<DayParts> {
    if shown.is_some_and(ShownRealm::has_own_day) {
        return Some(DayAnchor::still(0).parts);
    }
    let skies = skies?;
    let home = shown.map_or(skies.world_index(), |shown| shown.home_sky(skies))?;
    let (_, rules) = skies.at(home)?;
    Some(DayParts::of(rules))
}

/// `WorldToClient::DayTime` applied, in the order of the world's messages.
pub(crate) fn tell(world: &mut World, time: DayTime) {
    let parts = parts_told(world.get_resource(), world.get_resource()).unwrap_or_default();
    if let Some(mut hour) = world.get_resource_mut::<SkyTime>() {
        hour.tell(time, parts);
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<HourSettings>()
        .init_resource::<SkyTime>()
        .add_systems(
            Update,
            // Once what the server said is applied.
            follow.in_set(ClientSet::Scene),
        );
    reset_with_land::<SkyTime>(app);
}

pub(crate) fn follow(
    mut hour: ResMut<'_, SkyTime>,
    settings: Res<'_, HourSettings>,
    tick: Res<'_, Tick>,
    fixed: Res<'_, Time<Fixed>>,
    real: Res<'_, Time<Real>>,
) {
    if hour.told.is_some() {
        hour.advance(
            *tick,
            fixed.overstep_fraction(),
            real.delta_secs(),
            &settings,
        );
    }
}
