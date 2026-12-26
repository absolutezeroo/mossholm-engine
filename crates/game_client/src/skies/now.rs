//! What the sky is at this moment ([`SkyNow`], ADR 0080): the look of the world's sky at the hour
//! shown. Without a look, without an hour, or on the title, it is the constant sky of [`SkyNow`]'s
//! default. A look changes what is seen alone, never what the game does.

use bevy::prelude::*;
use game_content::skies::looks::{Rgb, SkyLook};
use game_sim::Skies;

use super::hour::{Moment, SkyTime};
use super::looks::{SkyLooks, take_again};
use crate::schedule::ClientSet;
use crate::shading::ShadingSettings;
use crate::shading::sky::{SkyFog, SkyHeld, SkyNow};

#[cfg(test)]
mod tests;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<SkyNow>()
        .init_resource::<SkyHeld>()
        .add_systems(
            Update,
            (
                darken.in_set(ClientSet::Controls).after(take_again),
                show.in_set(ClientSet::Scene),
            ),
        );
}

fn srgb([red, green, blue]: Rgb) -> Oklaba {
    Srgba::rgb_u8(red, green, blue).into()
}

/// The colour `share` of the way between two, as the eye judges it.
fn between(from: Rgb, to: Rgb, share: f32) -> Color {
    srgb(from).mix(&srgb(to), share).into()
}

/// Towards which side the horizon is lit: where the light rises in the morning, where it sets after.
fn lit_yaw(hour: f32) -> f32 {
    if hour < 12.0 { 270.0 } else { 90.0 }
}

/// What `look` shows at `moment`.
pub(super) fn sky_at(look: &SkyLook, moment: &Moment) -> SkyNow {
    let hour = moment.hour;
    let mut now = SkyNow {
        lit_yaw: lit_yaw(hour),
        horizon_degrees: look.horizon_degrees,
        fog: SkyFog {
            start: look.fog.start,
            end: look.fog.end,
        },
        ..SkyNow::default()
    };
    if let Some((from, to, share)) = look.colors.around(hour) {
        now.zenith = between(from.zenith, to.zenith, share);
        now.horizon = between(from.horizon, to.horizon, share);
        now.lit = between(from.lit, to.lit, share);
    }
    if let Some((from, to, share)) = look.light.around(hour) {
        now.level = from.level + (to.level - from.level) * share;
        now.tint = between(from.tint, to.tint, share);
    }
    now
}

/// The look of the world's sky, if its packs give it one.
fn of_world<'a>(skies: Option<&Skies>, looks: &'a SkyLooks) -> Option<&'a SkyLook> {
    let (name, _) = skies?.world()?;
    looks.0.get(name)
}

fn show(
    skies: Option<Res<'_, Skies>>,
    looks: Res<'_, SkyLooks>,
    time: Res<'_, SkyTime>,
    held: Res<'_, SkyHeld>,
    mut now: ResMut<'_, SkyNow>,
) {
    if held.0 {
        return;
    }
    let look = of_world(skies.as_deref(), &looks);
    let sky = look
        .zip(time.moment())
        .map_or_else(SkyNow::default, |(look, moment)| sky_at(look, &moment));
    now.set_if_neq(sky);
}

/// Takes the darkness of the world's look when another look is shown, and the app's own back when
/// none is. Not each frame: every lit material is written, and `game/sky` may set another.
fn darken(
    skies: Option<Res<'_, Skies>>,
    looks: Res<'_, SkyLooks>,
    shading: Option<ResMut<'_, ShadingSettings>>,
    mut own: Local<'_, Option<f32>>,
    mut taken: Local<'_, Option<f32>>,
) {
    let Some(mut shading) = shading else {
        return;
    };
    let own = *own.get_or_insert(shading.darkness);
    let wanted = of_world(skies.as_deref(), &looks).and_then(|look| look.darkness);
    if *taken != wanted {
        *taken = wanted;
        shading.darkness = wanted.unwrap_or(own);
    }
}
