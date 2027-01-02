//! What the sky is at this moment ([`SkyNow`], ADR 0080) and what hangs in it ([`SkyObjects`]): the
//! look of the world's sky at the hour shown. Without a look, without an hour, or on the title, it
//! is the constant sky of [`SkyNow`]'s default, empty. The world's look comes first, then what the
//! biomes around change in it, then the weather (`layers`). A look changes what is seen alone, never what the game does.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::time::Real;
use game_content::skies::SkyRules;
use game_content::skies::looks::changes::Falling;
use game_content::skies::looks::{CloudLook, Disc, OpenLight, SkyLook, Stars};
use game_sim::{Skies, TICK_HZ};

use super::biomes::{BiomeMaps, BiomeShares, BlendNow, follow_biomes};
use super::clouds::{CloudLayer, CloudsNow};
use super::falling::{Fall, FallingNow, Kind};
use super::hour::{Moment, SkyTime, follow};
use super::layers::{Shown, Under, between, srgb};
use super::looks::{SkyLooks, take_again};
use super::weather::{SkyWeather, WeatherShares};
use crate::content::DrawnLook;
use crate::schedule::ClientSet;
use crate::session::land::reset_with_land;
use crate::shading::ShadingSettings;
use crate::shading::fog::{FitsFog, OpenFog};
use crate::shading::sky::falling::{FallingMaterial, FallsMaterial};
use crate::shading::sky::limit::A_SECOND;
use crate::shading::sky::objects::{
    AllFalling, CloudShade, FALLING, Fallen, HungDisc, HungStars, Place, SkyImages, SkyObjects,
    Square, array_of,
};
use crate::shading::sky::options::SkySettings;
use crate::shading::sky::{SkyFog, SkyHeld, SkyNow};

#[cfg(test)]
mod tests;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<SkyNow>()
        .init_resource::<SkyHeld>()
        .init_resource::<SkyObjects>()
        .init_resource::<SkySettings>()
        .init_resource::<OpenFog>()
        .init_resource::<BiomeMaps>()
        .init_resource::<BiomeShares>()
        .init_resource::<BlendNow>()
        .init_resource::<SkyWeather>()
        .init_resource::<WeatherShares>()
        .init_resource::<CloudsNow>()
        .init_resource::<FallingNow>()
        .add_systems(PostUpdate, follow_biomes.after(FitsFog))
        .add_systems(
            Update,
            (
                (darken, hang_images)
                    .in_set(ClientSet::Controls)
                    .after(take_again),
                show.in_set(ClientSet::Scene).after(follow),
            ),
        );
    reset_with_land::<BiomeShares>(app);
}

/// Towards which side the horizon is lit: the one of the disc that leads; without one, where the
/// light rises in the morning, where it sets after.
fn lit_yaw(look: &SkyLook, hour: f32) -> f32 {
    let leads = look.discs.iter().find(|(_, disc)| disc.leads);
    if let Some((_, disc)) = leads {
        let center = Place::at(hour, disc.noon, disc.tilt_degrees).center;
        return (-center.x).atan2(-center.z).to_degrees().rem_euclid(360.0);
    }
    if hour < 12.0 { 270.0 } else { 90.0 }
}

/// Which image of `disc` is shown at `moment`, and how much of itself it then shows: 1 full, 0 new.
/// It goes to the next when the disc is lowest, and from the last to the first after `cycle_days`.
fn phase(disc: &Disc, cycle_days: u8, moment: &Moment) -> (u16, f32) {
    let lowest = f64::from((disc.noon + 12.0) % 24.0);
    let days = i64::from(cycle_days.max(1));
    let turns = ((moment.since_midnight() - lowest) / 24.0).floor() as i64;
    let turn = turns.rem_euclid(days);
    let image = turn * i64::from(disc.phases) / days;
    let full = (2.0 * turn as f32 / days as f32 - 1.0).abs();
    (u16::try_from(image).unwrap_or_default(), full)
}

/// What hangs in the sky of `drawn` at `moment`.
fn objects_at(drawn: &DrawnLook, cycle_days: u8, moment: &Moment) -> SkyObjects {
    let look = &drawn.look;
    let mut first = 0;
    let discs = (look.discs.iter())
        .map(|(_, disc)| {
            let (image, _) = phase(disc, cycle_days, moment);
            let layer = first + u32::from(image);
            first += u32::from(disc.phases);
            HungDisc {
                place: Place::at(moment.hour, disc.noon, disc.tilt_degrees),
                size_degrees: disc.size_degrees,
                layer,
                pixels: drawn
                    .images
                    .get(&disc.texture)
                    .map_or(1, |image| image.height),
            }
        })
        .collect();
    let leads = look.discs.iter().find(|(_, disc)| disc.leads);
    let tilt = leads.map_or(0.0, |(_, disc)| disc.tilt_degrees);
    SkyObjects {
        discs,
        stars: (look.stars.as_ref()).and_then(|stars| stars_at(stars, tilt, moment.hour)),
        clouds: None,
        falling: AllFalling::default(),
        bolt: None,
    }
}

/// How much falls of each weather of `shares` where something does, 0 to 1.
pub(crate) fn amounts(shares: &WeatherShares, rules: &SkyRules) -> Vec<(u8, f32)> {
    (shares.iter())
        .filter_map(|(weather, parts)| {
            let (_, rules) = rules.weathers.get(usize::from(weather))?;
            let amount = parts.falling * f32::from(rules.precipitation) / 1000.0;
            (amount > 0.0).then_some((weather, amount))
        })
        .collect()
}

/// `seen`, how much of what falls of each weather is seen, brought nearer to what is `asked` by `most`
/// at most: a server that changes its mind makes nothing come and go at once. One that is asked no more
/// is still seen until it is gone; one past what can be drawn waits for a place.
fn ease(seen: &mut Vec<(u8, f32)>, asked: &[(u8, f32)], most: f32) {
    for (weather, _) in asked {
        if seen.len() < FALLING / 2 && seen.iter().all(|(other, _)| other != weather) {
            seen.push((*weather, 0.0));
        }
    }
    for (weather, amount) in seen.iter_mut() {
        let goal = asked.iter().find(|(other, _)| other == weather);
        let goal = goal.map_or(0.0, |(_, amount)| *amount);
        // Not `amount + change`: what is asked is reached exactly.
        *amount = goal.clamp(*amount - most, *amount + most);
    }
    seen.retain(|(_, amount)| *amount > 0.0);
}

/// What falls of the weathers at `moment`, as much of each as `amounts` say, `reach` blocks around,
/// and how it is drawn.
fn falling_at(
    drawn: &DrawnLook,
    amounts: &[(u8, f32)],
    under: &Under<'_>,
    moment: &Moment,
    reach: i32,
) -> (FallingNow, AllFalling) {
    let pictures = drawn.look.falling_images();
    // The way the clouds go; without any, east.
    let toward = (drawn.look.clouds.as_ref()).map_or(270.0, |clouds| clouds.toward_degrees);
    let toward = toward.to_radians();
    let way = Vec2::new(-toward.sin(), -toward.cos());
    let seconds = (moment.clock as f64 + f64::from(moment.between)) / f64::from(TICK_HZ);
    let blocks = f64::from(Falling::BLOCKS);
    let mut kinds: Vec<Fallen> = Vec::new();
    let mut falls = Vec::new();
    for &(weather, amount) in amounts {
        let Some(look) = under.weather(weather) else {
            continue;
        };
        if look.falling().count() == 0 || kinds.len() + 2 > FALLING {
            continue;
        }
        let mut kind = |falling: &Falling| {
            let layer = pictures.iter().position(|name| *name == falling.texture)?;
            let number = u8::try_from(kinds.len()).ok()?;
            kinds.push(Fallen {
                layer: layer as u32,
                pixels: drawn.images.get(&falling.texture)?.height,
                down: (f64::from(falling.speed) * seconds / blocks).fract() as f32,
                amount,
                sway: falling.sway / f32::from(Falling::BLOCKS),
            });
            Some(Kind {
                number,
                slant: way * falling.slant,
                splash: falling.splash,
            })
        };
        falls.push(Fall {
            warm: look.warm.as_ref().and_then(&mut kind),
            cold: look.cold.as_ref().and_then(&mut kind),
        });
    }
    if falls.is_empty() {
        return Default::default();
    }
    let all = AllFalling {
        reach: reach as f32,
        seconds: (seconds % 1024.0) as f32,
        kinds,
    };
    (FallingNow(falls), all)
}

/// How `clouds` are coloured in what is `shown`, drawn as far as `distance`.
fn cloud_shade(clouds: &CloudLook, shown: &Shown, distance: f32) -> CloudShade {
    let sky = &shown.sky;
    let mut color = shown.cloud.to_linear().to_vec3();
    if clouds.color.is_empty() {
        color *= sky.tint.to_linear().to_vec3() * sky.level;
    }
    let end = distance * sky.fog.end;
    CloudShade {
        color,
        opacity: clouds.opacity,
        underside: clouds.underside,
        fade: (end * 0.5, end),
    }
}

fn stars_at(stars: &Stars, tilt_degrees: f32, hour: f32) -> Option<HungStars> {
    let (from, to, share) = stars.shown.around(hour)?;
    let cells = Stars::cells(stars.size_degrees);
    Some(HungStars {
        place: Place::at(hour, 12.0, tilt_degrees),
        color: srgb(stars.color).into(),
        shown: from + (to - from) * share,
        size_degrees: stars.size_degrees,
        seed: stars.seed,
        cells,
        share: f32::from(stars.count) / (6.0 * f32::from(cells) * f32::from(cells)),
    })
}

/// The images of the discs of `drawn`, cut into squares, in the order [`objects_at`] counts them.
fn squares(drawn: &DrawnLook) -> Vec<Square> {
    let discs = drawn.look.discs.iter();
    cut(
        drawn,
        discs.map(|(_, disc)| (disc.texture.as_str(), disc.phases)),
    )
}

/// `images` of `drawn`, each cut into as many squares as said.
fn cut<'a>(drawn: &DrawnLook, images: impl Iterator<Item = (&'a str, u16)>) -> Vec<Square> {
    let mut found = Vec::new();
    for (name, count) in images {
        // Read with the look: `content::load_sky_looks` gives both or none.
        let Some(image) = drawn.images.get(name) else {
            continue;
        };
        let (side, row) = (image.height, image.width as usize * 4);
        let part = side as usize * 4;
        found.extend((0..usize::from(count)).map(|index| {
            let rows = image.rgba.chunks_exact(row.max(1));
            Square {
                side,
                rgba: rows
                    .filter_map(|pixels| pixels.get(index * part..(index + 1) * part))
                    .flatten()
                    .copied()
                    .collect(),
            }
        }));
    }
    found
}

/// What `look` shows at `moment`, its days going by cycles of `cycle_days`.
pub(super) fn sky_at(look: &SkyLook, cycle_days: u8, moment: &Moment) -> SkyNow {
    let hour = moment.hour;
    let mut now = SkyNow {
        lit_yaw: lit_yaw(look, hour),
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
        let changing = look.discs.iter().find(|(_, disc)| disc.phases > 1);
        let full = changing.map_or(1.0, |(_, disc)| phase(disc, cycle_days, moment).1);
        let level = |light: &OpenLight| light.at_new + (light.level - light.at_new) * full;
        now.level = level(from) + (level(to) - level(from)) * share;
        now.tint = between(from.tint, to.tint, share);
    }
    now
}

/// The look of the world's sky, if its packs give it one, and its rules.
pub(crate) fn of_world<'a>(
    skies: Option<&'a Skies>,
    looks: &'a SkyLooks,
) -> Option<(&'a DrawnLook, &'a SkyRules)> {
    let (name, rules) = skies?.world()?;
    Some((looks.0.get(name)?, rules))
}

/// What the layers over the world's own look are made with.
#[derive(SystemParam)]
pub(crate) struct Layers<'w> {
    biomes: Res<'w, BiomeShares>,
    weather: Res<'w, SkyWeather>,
    weathers: ResMut<'w, WeatherShares>,
    /// As of the last frame, as the shares: nobody sees a view distance change a frame late.
    fog: Res<'w, OpenFog>,
    blend: ResMut<'w, BlendNow>,
}

pub(crate) fn show(
    skies: Option<Res<'_, Skies>>,
    looks: Res<'_, SkyLooks>,
    time: Res<'_, SkyTime>,
    (held, settings): (Res<'_, SkyHeld>, Res<'_, SkySettings>),
    mut layers: Layers<'_>,
    mut now: ResMut<'_, SkyNow>,
    mut objects: ResMut<'_, SkyObjects>,
    (mut clouds, mut falling): (ResMut<'_, CloudsNow>, ResMut<'_, FallingNow>),
    (real, mut cover, mut fallen): (
        Option<Res<'_, Time<Real>>>,
        Local<'_, Option<f32>>,
        Local<'_, Vec<(u8, f32)>>,
    ),
) {
    let shown = of_world(skies.as_deref(), &looks).zip(time.moment());
    if held.0 && shown.is_some() {
        return;
    }
    if shown.is_none() {
        *cover = None;
        fallen.clear();
    }
    // As the rest of the sky: neither a whole sky of clouds nor what falls comes at once.
    let most = real.map_or(1.0, |real| A_SECOND * real.delta_secs());
    let (sky, hung, layer, fall) =
        shown.map_or_else(Default::default, |((drawn, rules), moment)| {
            let (look, cycle, hour) = (&drawn.look, rules.cycle_days, moment.hour);
            if layers.blend.0 != look.blend {
                layers.blend.0 = look.blend;
            }
            let under = Under {
                look,
                rules,
                hour,
                open: &layers.fog,
            };
            let passing = layers.weather.at(&moment);
            let coming = passing.map_or(0, |passing| passing.present);
            let comes_s = (rules.weathers.get(usize::from(coming)))
                .map_or(0.0, |(_, weather)| f32::from(weather.comes_s));
            (layers.weathers).follow(passing, under.weather(coming), comes_s);
            let shown = Shown::of(look, sky_at(look, cycle, &moment), hour)
                .over_biomes(&layers.biomes, &under)
                .over_weathers(&layers.weathers, &under);
            let mut hung = objects_at(drawn, cycle, &moment);
            let layer = look.clouds.as_ref().and_then(|clouds| {
                hung.clouds = Some(cloud_shade(clouds, &shown, settings.cloud_distance));
                let from = cover.unwrap_or(shown.cover);
                let covered = from + (shown.cover - from).clamp(-most, most);
                *cover = Some(covered);
                CloudLayer::at(clouds, covered, &moment, settings.clouds)
            });
            ease(&mut fallen, &amounts(&layers.weathers, rules), most);
            let mut fall = FallingNow::default();
            if let Some(reach) = settings.precipitation.reach() {
                (fall, hung.falling) = falling_at(drawn, &fallen, &under, &moment, reach);
            }
            (shown.sky, hung, CloudsNow(layer), fall)
        });
    objects.set_if_neq(hung);
    clouds.set_if_neq(layer);
    falling.set_if_neq(fall);
    if !held.0 {
        now.set_if_neq(sky);
    }
}

/// Puts the images of the world's sky where the sky's triangle finds them, when they change.
fn hang_images(
    skies: Option<Res<'_, Skies>>,
    looks: Res<'_, SkyLooks>,
    (handle, falls): (Option<Res<'_, SkyImages>>, Option<Res<'_, FallsMaterial>>),
    images: Option<ResMut<'_, Assets<Image>>>,
    materials: Option<ResMut<'_, Assets<FallingMaterial>>>,
) {
    let news = looks.is_changed() || skies.as_ref().is_some_and(DetectChanges::is_changed);
    let (true, Some(handle), Some(mut images)) = (news, handle, images) else {
        return;
    };
    let Some((drawn, rules)) = of_world(skies.as_deref(), &looks) else {
        return;
    };
    for name in drawn.look.unlisted(rules) {
        warn!(
            "the sky's look changes `{name}`, which the rules of that sky do not list: never seen"
        );
    }
    if let Some(mut array) = images.get_mut(&handle.0) {
        *array = array_of(&squares(drawn));
    }
    if let (Some(falls), Some(mut materials)) = (falls, materials) {
        let pictures = drawn.look.falling_images().into_iter();
        let pictures = cut(drawn, pictures.map(|name| (name, 1)));
        falls.show(&pictures, &mut materials, &mut images);
    }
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
    let wanted = of_world(skies.as_deref(), &looks).and_then(|(drawn, _)| drawn.look.darkness);
    if *taken != wanted {
        *taken = wanted;
        shading.darkness = wanted.unwrap_or(own);
    }
}
