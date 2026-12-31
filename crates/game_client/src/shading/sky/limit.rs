//! How fast the sky may change ([`LimitedSky`], ADR 0081). A pack, an operator or a server may ask for
//! anything; what is drawn passes here last, so none of them can make the view flash.
//!
//! - A strike lights the sky by `PULSE` of full day at most, up in `RISE_S` and down in
//!   `FALL_S`, one a second, all strikes together; the others are not seen. Only if the player asks
//!   for it (`sky.flashes`).
//! - Anything else changes by [`A_SECOND`] of full light a second at most. The first sky of a world is
//!   shown at once, that one alone: the sky of the menus gives way to it.
//! - The clouds end where the fog that is shown does.
//! - Discs that would jump fade out where they are, then in where they go.
//!
//! Outside of it: what falls and how much of the sky clouds cover, which `skies::now` eases as fast;
//! how far one sees, `scene_light::fog`; and what the world itself holds, blocks and fluids, the one
//! around the eye too, which are a server's to change.
//!
//! These are not settings: they bound what files and servers ask. Published thresholds (WCAG 2.2, three
//! flashes) are what they aim at; no analysis of captured images has confirmed it.

use bevy::prelude::*;
use bevy::time::Real;

use super::objects::{CloudShade, HungBolt, SkyObjects};
use super::options::{Flashes, SkySettings};
use super::{SkyHeld, SkyNow};
use crate::app_state::AppState;
use crate::shading::fog::{FitsFog, OpenFog};

/// The most a strike adds to the light and to the sky's colours, linear.
const PULSE: f32 = 0.06;
/// How long it takes to come, then to go, in seconds.
const RISE_S: f32 = 0.08;
const FALL_S: f32 = 0.5;
/// From one strike seen to the next, at least.
const EVERY_S: f32 = 1.0;
/// Past this age a strike that was not seen never is.
pub const LATE_S: f32 = 0.25;
/// The most each linear channel changes in a second.
pub const A_SECOND: f32 = 0.25;
/// The most what has a direction turns in a second, in degrees, where turning is seen.
const DEGREES_A_SECOND: f32 = 30.0;
/// A disc farther than this from where it was, in degrees, jumped.
const JUMP_DEGREES: f32 = 10.0;

/// A strike somewhere around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    pub bolt: HungBolt,
    /// The light it asks for.
    pub flash: f32,
    pub age_s: f32,
}

/// The strikes that begin, the nearest first. Written by `skies::strikes`.
#[derive(Resource, Clone, Default, Debug, PartialEq)]
pub struct SkyStrikes(pub Vec<Strike>);

/// The sky and what hangs in it, as they may be drawn this frame.
#[derive(Resource, Clone, Default, Debug, PartialEq)]
pub struct LimitedSky {
    pub sky: SkyNow,
    pub objects: SkyObjects,
}

/// The strike being seen.
#[derive(Clone, Copy, Debug)]
struct Seen {
    strike: Strike,
    /// Since it is seen, by the frames' own clock: a server that stops or turns back its own does not
    /// hold it.
    age_s: f32,
}

#[derive(Default, Debug)]
pub(crate) struct Limiter {
    /// What was drawn last, less the strike; `None` before the first sky of a world.
    shown: Option<LimitedSky>,
    seen: Option<Seen>,
}

fn linear(color: Color) -> Vec3 {
    color.to_linear().to_vec3()
}

/// `to`, or as far towards it from `from` as no channel changes by more than `most`.
fn toward(from: Vec3, to: Vec3, most: f32) -> Vec3 {
    let change = (to - from).abs().max_element();
    if change > most {
        from + (to - from) * (most / change)
    } else {
        to
    }
}

fn number_toward(from: f32, to: f32, most: f32) -> f32 {
    let change = to - from;
    if change.abs() > most {
        from + most.copysign(change)
    } else {
        to
    }
}

/// As [`toward`], `to` itself once there.
fn color_toward(from: Color, to: Color, most: f32) -> Color {
    let (from, goal) = (linear(from), linear(to));
    let there = toward(from, goal, most);
    if there == goal {
        to
    } else {
        LinearRgba::from_vec3(there).into()
    }
}

/// The light of `sky`, linear.
fn light(sky: &SkyNow) -> Vec3 {
    linear(sky.tint) * sky.level
}

/// `sky` with that light.
fn lit_by(sky: SkyNow, light: Vec3) -> SkyNow {
    let level = light.max_element();
    let tint = if level > 0.0 {
        light / level
    } else {
        Vec3::ONE
    };
    SkyNow {
        level,
        tint: LinearRgba::from_vec3(tint).into(),
        ..sky
    }
}

/// `now` as it may follow `shown` after `dt_s` seconds; `open_start`: where a fog that says nothing
/// starts.
fn sky_toward(shown: &SkyNow, now: &SkyNow, open_start: f32, dt_s: f32) -> SkyNow {
    let most = A_SECOND * dt_s;
    let most_turn = DEGREES_A_SECOND * dt_s;
    // Turned far while it is seen, the lit side goes out where it is and comes back where it goes.
    let turn = (now.lit_yaw - shown.lit_yaw + 180.0).rem_euclid(360.0) - 180.0;
    let unseen = (linear(shown.lit) - linear(shown.horizon))
        .abs()
        .max_element()
        < 0.004;
    let (lit_yaw, lit) = if unseen || turn.abs() <= most_turn {
        (now.lit_yaw, now.lit)
    } else if turn.abs() < DEGREES_A_SECOND {
        (shown.lit_yaw + most_turn.copysign(turn), now.lit)
    } else {
        (shown.lit_yaw, now.horizon)
    };
    let start = |sky: &SkyNow| sky.fog.start.unwrap_or(open_start);
    let fog_start = number_toward(start(shown), start(now), most);
    let mut sky = SkyNow {
        zenith: color_toward(shown.zenith, now.zenith, most),
        horizon: color_toward(shown.horizon, now.horizon, most),
        lit: color_toward(shown.lit, lit, most),
        lit_yaw,
        horizon_degrees: number_toward(shown.horizon_degrees, now.horizon_degrees, most_turn),
        clear: number_toward(shown.clear, now.clear, most),
        ..*now
    };
    sky.fog.end = number_toward(shown.fog.end, now.fog.end, most);
    if fog_start != start(now) {
        sky.fog.start = Some(fog_start);
    }
    let (from, goal) = (light(shown), light(now));
    let there = toward(from, goal, most);
    if there == goal {
        sky
    } else {
        lit_by(sky, there)
    }
}

/// Whether what hangs in the sky is elsewhere than time takes it.
fn jumped(shown: &SkyObjects, now: &SkyObjects) -> bool {
    let near = JUMP_DEGREES.to_radians().cos();
    let mut discs = shown.discs.iter().zip(&now.discs);
    let mut stars = shown.stars.iter().zip(&now.stars);
    shown.discs.len() != now.discs.len()
        || discs.any(|(a, b)| a.place.center.dot(b.place.center) < near)
        || stars.any(|(a, b)| a.place.right.dot(b.place.right) < near)
}

fn clouds_toward(shown: Option<&CloudShade>, now: &CloudShade, most: f32) -> CloudShade {
    let Some(shown) = shown else {
        return CloudShade {
            opacity: now.opacity.min(most),
            ..*now
        };
    };
    CloudShade {
        color: toward(shown.color, now.color, most),
        opacity: number_toward(shown.opacity, now.opacity, most),
        underside: number_toward(shown.underside, now.underside, most),
        fade: now.fade,
    }
}

impl Limiter {
    /// What may be drawn of `now` and `objects`, `dt_s` seconds after the last time.
    fn step(
        &mut self,
        (now, objects): (&SkyNow, &SkyObjects),
        strikes: &[Strike],
        flashes: Flashes,
        open_start: f32,
        dt_s: f32,
    ) -> LimitedSky {
        let dt_s = dt_s.clamp(0.0, 1.0);
        let mut drawn = LimitedSky {
            sky: *now,
            objects: objects.clone(),
        };
        if let Some(shown) = &self.shown {
            let jumped = shown.sky.clear > 0.0 && jumped(&shown.objects, objects);
            let goal = SkyNow {
                clear: if jumped { 0.0 } else { now.clear },
                ..*now
            };
            drawn.sky = sky_toward(&shown.sky, &goal, open_start, dt_s);
            if jumped {
                drawn.objects.discs.clone_from(&shown.objects.discs);
                drawn.objects.stars = shown.objects.stars;
            }
            // Their distances are those of the fog asked for, a share of what is drawn.
            let nearer = drawn.sky.fog.end / now.fog.end.max(f32::MIN_POSITIVE);
            drawn.objects.clouds = (objects.clouds.as_ref()).map(|now| {
                let clouds = clouds_toward(shown.objects.clouds.as_ref(), now, A_SECOND * dt_s);
                CloudShade {
                    fade: (clouds.fade.0 * nearer, clouds.fade.1 * nearer),
                    ..clouds
                }
            });
        }
        // Until something else than the sky of the menus is said, there is no sky of the world.
        if self.shown.is_some() || *now != SkyNow::default() {
            self.shown = Some(drawn.clone());
        }
        self.strike(&mut drawn, strikes, flashes, dt_s);
        drawn
    }

    /// Adds the strike seen to `drawn`, if one is.
    fn strike(&mut self, drawn: &mut LimitedSky, strikes: &[Strike], flashes: Flashes, dt_s: f32) {
        if let Some(seen) = &mut self.seen {
            seen.age_s += dt_s;
        }
        let last = self.seen.map(|seen| seen.strike.bolt.seed);
        if self.seen.is_none_or(|seen| seen.age_s >= EVERY_S) {
            let new = (strikes.iter())
                .find(|strike| strike.age_s < LATE_S && Some(strike.bolt.seed) != last);
            if let Some(strike) = new {
                self.seen = Some(Seen {
                    strike: *strike,
                    age_s: 0.0,
                });
            }
        }
        let Some(Seen { strike, age_s }) = self.seen else {
            return;
        };
        let share = if age_s < RISE_S {
            age_s / RISE_S
        } else {
            (1.0 - (age_s - RISE_S) / FALL_S).max(0.0)
        };
        if share <= 0.0 || flashes == Flashes::Off {
            return;
        }
        drawn.objects.bolt = Some(HungBolt {
            seen: share,
            ..strike.bolt
        });
        let light_added = strike.flash.clamp(0.0, PULSE) * share;
        if flashes != Flashes::Full || light_added <= 0.0 {
            return;
        }
        let added = linear(strike.bolt.color) * light_added;
        let brighter = |color: Color| {
            let brighter = (linear(color) + added).min(Vec3::ONE);
            LinearRgba::from_vec3(brighter).into()
        };
        let sky = SkyNow {
            zenith: brighter(drawn.sky.zenith),
            horizon: brighter(drawn.sky.horizon),
            lit: brighter(drawn.sky.lit),
            ..drawn.sky
        };
        drawn.sky = lit_by(sky, (light(&sky) + added).min(Vec3::ONE));
        if let Some(clouds) = &mut drawn.objects.clouds {
            clouds.color = (clouds.color + added).min(Vec3::ONE);
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<LimitedSky>()
        .init_resource::<SkyStrikes>()
        .init_resource::<SkyNow>()
        .init_resource::<SkyHeld>()
        .init_resource::<SkyObjects>()
        .init_resource::<SkySettings>()
        .init_resource::<OpenFog>()
        .add_systems(PostUpdate, limit.before(FitsFog));
}

/// Says what may be drawn of the sky of this moment.
pub fn limit(
    (now, objects, strikes): (Res<'_, SkyNow>, Res<'_, SkyObjects>, Res<'_, SkyStrikes>),
    (held, settings, fog): (Res<'_, SkyHeld>, Res<'_, SkySettings>, Res<'_, OpenFog>),
    state: Option<Res<'_, State<AppState>>>,
    // Not the game's, that a pause may stop.
    time: Option<Res<'_, Time<Real>>>,
    mut limiter: Local<'_, Limiter>,
    mut limited: ResMut<'_, LimitedSky>,
) {
    let plays = state.is_none_or(|state| *state.get() == AppState::Session);
    if !plays || held.0 {
        // The debug channel's sky is what it says, at once.
        *limiter = Limiter::default();
    }
    let dt_s = time.map_or(0.0, |time| time.delta_secs());
    let drawn = limiter.step(
        (&now, &objects),
        &strikes.0,
        settings.flashes,
        fog.start,
        dt_s,
    );
    limited.set_if_neq(drawn);
}

#[cfg(test)]
mod tests;
