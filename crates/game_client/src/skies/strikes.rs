//! The strikes of a weather ([`strike`], ADR 0081). Nothing says them: every client works them out from
//! the present spell, the second of the world's clock and the cell of land, so those who are near see the
//! same one at the same time. They light and hit nothing of the world.
//!
//! What is seen of them is for [`limit`](crate::shading::sky::limit) to say.

use bevy::prelude::*;
use game_content::skies::looks::changes::Strikes;
use game_sim::{Skies, TICK_HZ};

use super::clouds::scrambled;
use super::hour::{Moment, SkyTime};
use super::layers::srgb;
use super::looks::SkyLooks;
use super::now::of_world;
use super::weather::{Passing, SkyWeather, WeatherShares};
use crate::shading::sky::limit::{self, LATE_S, SkyStrikes, Strike};
use crate::shading::sky::objects::HungBolt;

/// The side of a cell of land, in blocks: a strike a second at most falls in each.
const CELL: f32 = 512.0;
/// How far a strike is seen, in blocks: as much land as a cell has, so that as many are seen from one
/// place as fall in one cell.
const SEEN: f32 = 289.0;
/// None is nearer: it would be over the whole view.
const NEAREST: f32 = 48.0;
/// How far under the eye they go: the land hides the rest.
const UNDER: f32 = 64.0;
/// How high over the eye they begin under a sky without clouds.
const OVER: f32 = 160.0;

pub(super) fn plugin(app: &mut App) {
    app.add_plugins(limit::plugin)
        .add_systems(PostUpdate, strike.before(limit::limit));
}

/// The strikes of the weather that is `passing`, seen from `eye`, that began less than [`LATE_S`]
/// ago: the nearest first. Their light and their height are for the caller to say.
fn strikes_at(
    moment: &Moment,
    passing: &Passing,
    per_minute: f32,
    eye: Vec3,
) -> Vec<(Vec2, f32, u32)> {
    let ticks = f64::from(TICK_HZ);
    let now = (moment.clock as f64 + f64::from(moment.between)) / ticks;
    let from = passing.from as f64 / ticks;
    let mut seed = u32::from(passing.present);
    for part in [passing.from as u32, (passing.from >> 32) as u32] {
        seed = scrambled(seed ^ part);
    }
    let share = |value: u32| (value >> 8) as f32 / 16_777_216.0;
    let mut found = Vec::new();
    let second = now.floor() as u64;
    // Far past the world whatever the eye's place, and no sum goes over.
    let middle = (eye.xz() / CELL)
        .floor()
        .clamp(Vec2::splat(-1e5), Vec2::splat(1e5))
        .as_ivec2();
    for second in [second.checked_sub(1), Some(second)].into_iter().flatten() {
        for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
            let cell = middle + IVec2::new(x, z);
            let mut drawn = scrambled(seed ^ second as u32);
            drawn = scrambled(drawn ^ cell.x as u32);
            drawn = scrambled(drawn ^ cell.y as u32);
            if share(drawn) >= per_minute / 60.0 {
                continue;
            }
            let when = scrambled(drawn);
            let (across, along) = (scrambled(when), scrambled(scrambled(when)));
            let begins = second as f64 + f64::from(share(when));
            let age_s = (now - begins) as f32;
            let place = (cell.as_vec2() + Vec2::new(share(across), share(along))) * CELL;
            let away = place - eye.xz();
            if begins >= from && (0.0..LATE_S).contains(&age_s) && away.length() < SEEN {
                found.push((away, age_s, drawn));
            }
        }
    }
    found.sort_by(|(a, ..), (b, ..)| a.length_squared().total_cmp(&b.length_squared()));
    found
}

/// `found`, as `look` says and falling from `top`, a height over the eye.
fn drawn(found: Vec<(Vec2, f32, u32)>, look: &Strikes, top: f32) -> Vec<Strike> {
    let strikes = found.into_iter().map(|(away, age_s, seed)| Strike {
        bolt: HungBolt {
            seed,
            toward: away.try_normalize().unwrap_or(Vec2::X),
            distance: away.length().max(NEAREST),
            foot: -UNDER,
            top,
            color: srgb(look.color).into(),
            seen: 1.0,
        },
        flash: look.flash,
        age_s,
    });
    strikes.collect()
}

/// Says the strikes that begin around.
fn strike(
    (skies, looks): (Option<Res<'_, Skies>>, Res<'_, SkyLooks>),
    (time, weather, shares): (
        Res<'_, SkyTime>,
        Res<'_, SkyWeather>,
        Res<'_, WeatherShares>,
    ),
    eyes: Query<'_, '_, &Transform, With<DistanceFog>>,
    mut told: ResMut<'_, SkyStrikes>,
) {
    let found = || {
        let (drawn_look, rules) = of_world(skies.as_deref(), &looks)?;
        let moment = time.moment()?;
        let passing = weather.at(&moment)?;
        let (name, _) = rules.weathers.get(usize::from(passing.present))?;
        let mut looks = drawn_look.look.weathers.iter();
        let look = looks.find(|(other, _)| other == name)?.1.strikes.as_ref()?;
        // Not from a sky that has not come yet.
        let come = shares
            .iter()
            .find(|(weather, _)| *weather == passing.present);
        come.filter(|(_, parts)| parts.sky >= 0.5)?;
        let eye = eyes.iter().next()?.translation;
        let clouds = drawn_look.look.clouds.as_ref();
        let top = clouds.map_or(OVER, |clouds| f32::from(clouds.height) - eye.y);
        let found = strikes_at(&moment, &passing, look.per_minute, eye);
        Some(drawn(found, look, top))
    };
    told.set_if_neq(SkyStrikes(found().unwrap_or_default()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> Moment {
        let ticks = seconds * f64::from(TICK_HZ);
        Moment {
            hour: 0.0,
            lived: 0.0,
            first: 0.0,
            clock: ticks as u64,
            between: ticks.fract() as f32,
        }
    }

    const STORM: Passing = Passing {
        before: None,
        present: 3,
        from: 0,
        since_s: 0.0,
    };

    /// The seeds of those seen from `eye` in `minutes`, by the frame each was first seen in.
    fn seen(passing: &Passing, per_minute: f32, eye: Vec3, minutes: u32) -> Vec<(u32, u32)> {
        let mut found: Vec<(u32, u32)> = Vec::new();
        for frame in 0..minutes * 60 * 20 {
            for (_, _, seed) in strikes_at(&at(f64::from(frame) / 20.0), passing, per_minute, eye) {
                if !found.iter().any(|(_, known)| *known == seed) {
                    found.push((frame, seed));
                }
            }
        }
        found
    }

    #[test]
    fn as_many_are_seen_as_the_look_says() {
        let count = |per_minute, eye| seen(&STORM, per_minute, eye, 200).len();
        for eye in [Vec3::ZERO, Vec3::new(-3000.5, 90.0, 777.0)] {
            assert!((320..480).contains(&count(2.0, eye)), "{}", count(2.0, eye));
        }
        assert_eq!(count(0.0, Vec3::ZERO), 0);
    }

    /// Two who stand near see the same ones, at the same time; another spell has others, and none
    /// before it begins.
    #[test]
    fn those_who_are_near_see_the_same() {
        let one = seen(&STORM, 20.0, Vec3::ZERO, 10);
        let other = seen(&STORM, 20.0, Vec3::new(20.0, 5.0, -10.0), 10);
        let same = one.iter().filter(|strike| other.contains(strike)).count();
        assert!(same * 10 > one.len() * 8, "{same} of {}", one.len());

        let later = Passing {
            from: 60 * u64::from(TICK_HZ),
            ..STORM
        };
        let others = seen(&later, 20.0, Vec3::ZERO, 10);
        assert!(others.iter().all(|(frame, _)| *frame >= 60 * 20));
        assert!(
            !others
                .iter()
                .any(|(_, seed)| one.iter().any(|(_, known)| known == seed))
        );
    }

    #[test]
    fn places_out_of_any_world_and_a_strike_overhead_draw_something_whole() {
        for eye in [Vec3::splat(f32::MAX), Vec3::splat(-1e30)] {
            strikes_at(&at(1e9), &STORM, 20.0, eye);
        }
        let look = Strikes {
            per_minute: 1.0,
            color: [255; 3],
            flash: 0.0,
            sound: None,
        };
        let overhead = drawn(vec![(Vec2::ZERO, 0.0, 1)], &look, 100.0)[0].bolt;
        assert_eq!((overhead.toward, overhead.distance), (Vec2::X, NEAREST));
    }
}
