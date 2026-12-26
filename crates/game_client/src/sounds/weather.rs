//! The thunder of the strikes that are seen (`skies::strikes`), as late as they are far: whether the
//! player lets them light the sky changes nothing to it. What rains is heard as the ambiences of the packs
//! ([`places`](super::places)).

use std::collections::VecDeque;

use bevy::prelude::*;
use game_sim::Skies;

use super::looks::Looks;
use super::voices::{Play, Plays};
use crate::shading::sky::limit::SkyStrikes;
use crate::skies::hour::SkyTime;
use crate::skies::looks::SkyLooks;
use crate::skies::now::of_world;
use crate::skies::weather::SkyWeather;

/// Thunder far away is lower, and never as near as its light: how much lower at the farthest.
const LOWER: f32 = 0.3;
/// As far as a strike is seen, in blocks.
const FARTHEST: f32 = 289.0;
/// How far it seems to be at most, in blocks: past it a sound is not heard at all.
const HEARD_AT: f32 = 60.0;
/// How many strikes are remembered: each is told several frames in a row.
const KNOWN: usize = 32;

/// The strikes heard already.
#[derive(Resource, Default, Debug)]
pub(super) struct Struck(VecDeque<u32>);

impl Struck {
    /// Whether the strike `seed` is new.
    fn is_new(&mut self, seed: u32) -> bool {
        if self.0.contains(&seed) {
            return false;
        }
        if self.0.len() >= KNOWN {
            self.0.pop_front();
        }
        self.0.push_back(seed);
        true
    }
}

pub(super) fn thunder(
    strikes: Option<Res<'_, SkyStrikes>>,
    (skies, skies_look, weather, time): (
        Option<Res<'_, Skies>>,
        Option<Res<'_, SkyLooks>>,
        Option<Res<'_, SkyWeather>>,
        Option<Res<'_, SkyTime>>,
    ),
    looks: Res<'_, Looks>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    (mut struck, mut plays): (ResMut<'_, Struck>, ResMut<'_, Plays>),
) {
    let Some(strikes) = strikes.filter(|strikes| !strikes.0.is_empty()) else {
        return;
    };
    let name = || {
        let (drawn, rules) = of_world(skies.as_deref(), skies_look.as_deref()?)?;
        let passing = weather?.at(&time?.moment()?)?;
        let (name, _) = rules.weathers.get(usize::from(passing.present))?;
        let mut weathers = drawn.look.weathers.iter();
        let (_, look) = weathers.find(|(other, _)| other == name)?;
        look.strikes.as_ref()?.sound.as_ref()
    };
    let eye = cameras.iter().next().map(GlobalTransform::translation);
    let (Some(sound), Some(eye)) = (name().and_then(|name| looks.0.sounds.get(name)), eye) else {
        return;
    };
    for strike in &strikes.0 {
        if !struck.is_new(strike.bolt.seed) {
            continue;
        }
        let far = strike.bolt.distance;
        let share = (far / FARTHEST).clamp(0.0, 1.0);
        let toward = Vec3::new(strike.bolt.toward.x, 0.25, strike.bolt.toward.y).normalize();
        // Past what a sound is late by itself.
        let near = (far / FARTHEST * HEARD_AT).min(sound.heard_from * 0.5);
        plays.push(Play {
            pitch: 1.0 - LOWER * share,
            delay_s: (far - near).max(0.0) / 340.0,
            ..Play::at(sound, eye + toward * near).loud(1.25 - 0.5 * share)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strike_told_again_is_heard_once() {
        let mut struck = Struck::default();
        assert!(struck.is_new(1) && struck.is_new(2));
        assert!(!struck.is_new(1));
        for seed in 10..60 {
            assert!(struck.is_new(seed));
        }
        assert!(struck.0.len() <= KNOWN);
    }
}
