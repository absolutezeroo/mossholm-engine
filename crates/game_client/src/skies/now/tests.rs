//! The sky shown: the look at the hour, the constant sky without one, and what `game/sky` holds.

use std::collections::BTreeMap;
use std::time::Duration;

use game_content::skies::looks::{ByHour, OpenLight, image_problem};
use game_content::test_support::{shipped, shipped_sky_looks};

use super::*;
use crate::content::{default_content_dir, load_sky_looks};
use crate::skies::hour::tests::told;
use crate::skies::weather::tests as weather;

/// `hour` hours after the first midnight.
fn at(hour: f32) -> Moment {
    Moment {
        hour: hour % 24.0,
        lived: hour.into(),
        first: 0.0,
        clock: 0,
        between: 0.0,
    }
}

/// The shipped day's cycle.
const CYCLE: u8 = 8;

/// The looks alone, each image one clear pixel.
fn drawn(looks: BTreeMap<String, SkyLook>) -> SkyLooks {
    let drawn = |look| DrawnLook {
        look,
        ..DrawnLook::default()
    };
    SkyLooks(
        (looks.into_iter())
            .map(|(name, look)| (name, drawn(look)))
            .collect(),
    )
}

fn shipped_look() -> SkyLook {
    let skies = shipped().skies;
    let (name, _) = skies.world().unwrap();
    shipped_sky_looks().remove(name).unwrap()
}

/// Lightness, then the two axes of colour.
fn seen(color: Color) -> Vec3 {
    let color = Oklaba::from(color);
    Vec3::new(color.lightness, color.a, color.b)
}

#[test]
fn a_look_that_says_nothing_is_the_constant_sky() {
    let sky = sky_at(&SkyLook::default(), CYCLE, &at(9.0));
    assert_eq!(sky, SkyNow::default());
}

/// The day the game ships: full at noon, dark and blue at midnight, and warm on the side the light
/// comes from.
#[test]
fn the_shipped_day_is_bright_at_noon_and_dark_at_midnight() {
    let look = shipped_look();
    let noon = sky_at(&look, CYCLE, &at(12.0));
    assert_eq!(noon.level, 1.0);
    assert!(seen(noon.tint).abs_diff_eq(seen(Color::WHITE), 1e-3));
    let midnight = sky_at(&look, CYCLE, &at(24.0));
    assert!((midnight.level - 0.2).abs() < 1e-6);
    assert!(seen(midnight.zenith).x < seen(noon.zenith).x / 2.0);
    let (dawn, dusk) = (
        sky_at(&look, CYCLE, &at(6.0)),
        sky_at(&look, CYCLE, &at(18.0)),
    );
    for (sky, yaw) in [(dawn, 270.0), (dusk, 90.0)] {
        assert!((sky.lit_yaw - yaw).abs() < 0.01, "{}", sky.lit_yaw);
        // `b` goes from blue to yellow.
        assert!(seen(sky.lit).z > seen(sky.horizon).z);
    }
}

/// No hour of the shipped day makes a jump one could see: an hour of its dawn lasts more than a real
/// minute, so 1/200 of an hour is under half a second.
#[test]
fn the_shipped_day_goes_without_a_jump() {
    let look = shipped_look();
    let step = 1.0 / 200.0;
    for index in 0..4_800_u16 {
        let hour = f32::from(index) * step;
        let now = sky_at(&look, CYCLE, &at(hour));
        let next = sky_at(&look, CYCLE, &at(hour + step));
        assert!((now.level - next.level).abs() < 0.01, "{hour}");
        for (name, a, b) in [
            ("zenith", now.zenith, next.zenith),
            ("horizon", now.horizon, next.horizon),
            ("tint", now.tint, next.tint),
            ("lit", now.lit, next.lit),
        ] {
            assert!(seen(a).distance(seen(b)) < 0.01, "{name} at {hour}");
        }
        let turned = (now.lit_yaw - next.lit_yaw).abs();
        assert!(turned.min(360.0 - turned) < 1.0, "the lit side at {hour}");
    }
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((crate::schedule::plugin, super::super::looks::plugin, plugin))
        .init_resource::<ShadingSettings>()
        .init_resource::<Time<Real>>()
        .insert_resource(told(12.0))
        .insert_resource(Skies(shipped().skies))
        .insert_resource(drawn(shipped_sky_looks()));
    app
}

#[test]
fn the_sky_follows_the_hour_unless_it_is_held() {
    let mut app = app();
    app.insert_resource(told(24.0));
    app.update();
    let night = *app.world().resource::<SkyNow>();
    assert!((night.level - 0.2).abs() < 1e-6);

    app.insert_resource(SkyHeld(true))
        .insert_resource(told(12.0));
    app.update();
    assert_eq!(*app.world().resource::<SkyNow>(), night);

    app.insert_resource(SkyHeld(false));
    app.update();
    assert_eq!(app.world().resource::<SkyNow>().level, 1.0);

    // Out of a session, whatever was last shown.
    app.insert_resource(SkyTime::default());
    app.update();
    assert_eq!(*app.world().resource::<SkyNow>(), SkyNow::default());
    assert_eq!(*app.world().resource::<SkyObjects>(), SkyObjects::default());
}

/// The biome around the player shows, once a chunk of it is held; leaving it, the world's own comes
/// back.
#[test]
fn the_sky_is_the_biomes() {
    let mut app = app();
    app.world_mut()
        .spawn((DistanceFog::default(), Transform::default()));
    app.update();
    let own = *app.world().resource::<SkyNow>();
    let skies = shipped().skies;
    let (_, rules) = skies.world().unwrap();
    let number = rules.biome_number("core:jungle");
    let pos = game_voxel::ChunkPos::new(0, 0, 0);
    let mut enter = |biome| {
        let biomes = game_protocol::ChunkBiomes::Uniform(biome);
        let mut maps = app.world_mut().resource_mut::<BiomeMaps>();
        maps.hold(pos, &biomes);
        app.insert_resource(BiomeShares::default());
        app.update();
        app.update();
        *app.world().resource::<SkyNow>()
    };
    let there = enter(number);
    assert_ne!(there.horizon, own.horizon);
    assert!(there.fog.start.unwrap() < 0.6);
    assert_eq!(enter(0), own);
}

/// A weather that has wholly come shows its clouds and its light, under a biome as anywhere.
#[test]
fn the_sky_is_the_weathers() {
    let mut app = app();
    app.update();
    let own = *app.world().resource::<SkyNow>();
    let clouds = *app.world().resource::<CloudsNow>();
    let skies = shipped().skies;
    let (_, rules) = skies.world().unwrap();
    let place = (rules.weathers.iter()).position(|(name, _)| name == "mossholm_survival:storm");
    let storm = u8::try_from(place.unwrap()).unwrap();
    app.insert_resource(weather::told(None, storm, 0));
    app.update();
    let there = *app.world().resource::<SkyNow>();
    assert!((there.level - own.level * 0.45).abs() < 1e-5);
    assert_eq!((own.clear, there.clear), (1.0, 0.0));
    // The clouds come with the seconds that go, not at once.
    assert_eq!(*app.world().resource::<CloudsNow>(), clouds);
    let mut time = app.world_mut().resource_mut::<Time<Real>>();
    // The first update of a clock only starts it.
    time.update_with_duration(Duration::ZERO);
    time.update_with_duration(Duration::from_secs(10));
    app.update();
    assert_ne!(*app.world().resource::<CloudsNow>(), clouds);
    // Out of the world.
    app.insert_resource(SkyWeather::default());
    app.update();
    assert_eq!(*app.world().resource::<SkyNow>(), own);
}

/// As much falls as the rules say and as has come, of the weather that goes and of the one that comes;
/// two weathers that show one picture count it once, and nothing falls of a dry one.
#[test]
fn what_falls_is_what_the_weathers_seen_say() {
    let looks = load_sky_looks(&default_content_dir(), None).unwrap();
    let skies = shipped().skies;
    let (name, rules) = skies.world().unwrap();
    let drawn = &looks[name];
    let under = Under {
        look: &drawn.look,
        rules,
        hour: 12.0,
        open: &OpenFog::default(),
    };
    let place = |weather: &str| {
        let name = format!("mossholm_survival:{weather}");
        let place = rules.weathers.iter().position(|(other, _)| *other == name);
        u8::try_from(place.unwrap()).unwrap()
    };
    let of = |list: &[(u8, f32)]| {
        let list: Vec<_> = (list.iter())
            .map(|&(weather, falling)| (weather, weather::part_falling(falling)))
            .collect();
        let amounts = amounts(&weather::shares(&list), rules);
        falling_at(drawn, &amounts, &under, &at(12.0), 5)
    };
    let (clear, rain, storm) = (place("clear"), place("rain"), place("storm"));
    assert_eq!(of(&[(clear, 1.0)]), Default::default());
    assert_eq!(of(&[(clear, 1.0), (rain, 0.0)]), Default::default());
    let (falls, all) = of(&[(rain, 0.5), (storm, 0.5)]);
    assert_eq!((falls.0.len(), all.kinds.len(), all.reach), (2, 4, 5.0));
    let amounts: Vec<_> = all.kinds.iter().map(|kind| kind.amount).collect();
    for (amount, expected) in amounts.iter().zip([0.35, 0.35, 0.5, 0.5]) {
        assert!((amount - expected).abs() < 1e-5, "{amounts:?}");
    }
    let numbers = |fall: Fall| [fall.warm.unwrap().number, fall.cold.unwrap().number];
    assert_eq!(
        falls
            .0
            .iter()
            .map(|fall| numbers(*fall))
            .collect::<Vec<_>>(),
        [[0, 1], [2, 3]]
    );
    assert_eq!(all.kinds[0].layer, all.kinds[2].layer);
    assert_ne!(all.kinds[0].layer, all.kinds[1].layer);
}

/// Another weather each frame, then one for good: what falls of each comes and goes little by little.
#[test]
fn what_falls_neither_comes_nor_goes_at_once() {
    let most = A_SECOND / 60.0;
    let of = |seen: &[(u8, f32)], weather: u8| {
        let found = seen.iter().find(|(other, _)| *other == weather);
        found.map_or(0.0, |(_, amount)| *amount)
    };
    let mut seen = Vec::new();
    for frame in 0..1_200_u16 {
        let before = seen.clone();
        // More weathers than can be drawn, one after the other.
        let weather = (frame % 20) as u8;
        ease(&mut seen, &[(weather, 1.0)], most);
        assert!(seen.len() <= FALLING / 2);
        for weather in 0..20 {
            let change = of(&seen, weather) - of(&before, weather);
            assert!(change.abs() <= most + 1e-6);
        }
    }
    for _ in 0..60 * 5 {
        ease(&mut seen, &[(3, 0.7)], most);
    }
    assert_eq!(seen, [(3, 0.7)]);
    for _ in 0..60 * 5 {
        ease(&mut seen, &[], most);
    }
    assert!(seen.is_empty());
}

/// The looks of a pack the world does not use change nothing in it.
#[test]
fn the_look_of_another_sky_is_not_shown() {
    let mut app = app();
    let dark = SkyLook {
        light: ByHour::constant(OpenLight {
            level: 0.0,
            at_new: 0.0,
            tint: [255; 3],
        }),
        darkness: Some(0.5),
        ..SkyLook::default()
    };
    app.insert_resource(drawn(BTreeMap::from([("other:day".to_owned(), dark)])));
    let own = app.world().resource::<ShadingSettings>().clone();
    app.update();
    assert_eq!(*app.world().resource::<SkyNow>(), SkyNow::default());
    assert_eq!(*app.world().resource::<ShadingSettings>(), own);
}

#[test]
fn the_darkness_is_the_looks_and_comes_back_after_it() {
    let mut app = app();
    let darkness = |app: &App| app.world().resource::<ShadingSettings>().darkness;
    app.world_mut().resource_mut::<ShadingSettings>().darkness = 0.07;
    app.update();
    assert_eq!(darkness(&app), 0.03);
    // What `game/sky` sets stays until another look is shown.
    app.world_mut().resource_mut::<ShadingSettings>().darkness = 0.4;
    app.update();
    assert_eq!(darkness(&app), 0.4);
    app.world_mut().remove_resource::<Skies>();
    app.update();
    assert_eq!(darkness(&app), 0.07, "the app's own");
}

/// Full on the first night, new on the fifth, and each image one night, from one noon to the next:
/// the moon is lowest then.
#[test]
fn a_disc_goes_through_its_images_in_a_cycle() {
    let look = shipped_look();
    let (_, moon) = look.discs.iter().find(|(name, _)| name == "moon").unwrap();
    let on = |day: f32, hour: f32| phase(moon, CYCLE, &at(day * 24.0 + hour));
    assert_eq!(on(0.0, 20.0), (0, 1.0));
    assert_eq!(on(1.0, 4.0), (0, 1.0), "the same night");
    assert_eq!(on(1.0, 20.0), (1, 0.75));
    assert_eq!(on(4.0, 20.0), (4, 0.0));
    assert_eq!(on(8.0, 20.0), (0, 1.0));
    // More days than images: some last two.
    let slow = |day: f32| phase(moon, 16, &at(day * 24.0 + 20.0)).0;
    assert_eq!((slow(1.0), slow(2.0), slow(15.0)), (0, 1, 7));
    // Before its first lowest point.
    assert_eq!(on(0.0, 4.0).0, 7);

    // The night without it is darker, the day is the same.
    let level = |hour: f32| sky_at(&look, CYCLE, &at(hour)).level;
    assert!((level(4.0 * 24.0 + 22.0) - 0.12).abs() < 1e-6);
    assert!((level(22.0) - 0.2).abs() < 1e-6);
    assert_eq!(level(4.0 * 24.0 + 13.0), 1.0);
}

/// Each disc finds its own images in the array.
#[test]
fn the_shipped_images_are_cut_in_the_order_they_are_counted() {
    let looks = load_sky_looks(&default_content_dir(), None).unwrap();
    let skies = shipped().skies;
    let drawn = &looks[skies.world().unwrap().0];
    let squares = squares(drawn);
    let expected: u16 = (drawn.look.discs.iter()).map(|(_, disc)| disc.phases).sum();
    assert_eq!(squares.len(), usize::from(expected));
    let falling = drawn.look.falling_images();
    let pictures = cut(drawn, falling.iter().map(|name| (*name, 1)));
    assert!(!falling.is_empty() && pictures.len() == falling.len());
    for square in squares.iter().chain(&pictures) {
        assert_eq!(image_problem(square.side, square.side, 1), None);
        assert_eq!(square.rgba.len(), (square.side * square.side * 4) as usize);
    }
    // The fifth night.
    let objects = objects_at(drawn, CYCLE, &at(4.0 * 24.0 + 22.0));
    let mut first = 0;
    for ((name, disc), hung) in drawn.look.discs.iter().zip(&objects.discs) {
        let image = if disc.phases > 1 { 4 } else { 0 };
        assert_eq!(hung.layer, first + image, "{name}");
        assert_eq!(hung.pixels, squares[hung.layer as usize].side);
        first += u32::from(disc.phases);
    }
}

#[test]
fn the_stars_come_out_at_night() {
    let look = shipped_look();
    let shown = |hour: f32| {
        let looks = DrawnLook {
            look: look.clone(),
            ..DrawnLook::default()
        };
        objects_at(&looks, CYCLE, &at(hour)).stars.unwrap()
    };
    assert_eq!((shown(12.0).shown, shown(23.0).shown), (0.0, 1.0));
    let dusk = shown(19.0).shown;
    assert!(0.0 < dusk && dusk < 1.0);
    // They turn with the hour.
    assert!(shown(22.0).place.center.distance(shown(23.0).place.center) > 0.1);
}

#[test]
fn clouds_take_the_colour_of_the_hour_and_end_with_the_fog() {
    let look = shipped_look();
    let clouds = look.clouds.clone().unwrap();
    let shade = |hour: f32| {
        let sky = sky_at(&look, CYCLE, &at(hour));
        cloud_shade(&clouds, &Shown::of(&look, sky, hour), 800.0)
    };
    assert!(shade(12.0).color.abs_diff_eq(Vec3::ONE, 1e-3));
    assert!(shade(0.0).color.max_element() < 0.1);
    assert_eq!(shade(12.0).fade, (400.0, 800.0));
    // Without colours of their own, the light of the sky's.
    let plain = CloudLook {
        color: ByHour::default(),
        ..clouds
    };
    let sky = SkyNow {
        level: 0.5,
        tint: Color::linear_rgb(1.0, 0.5, 0.0),
        fog: SkyFog {
            start: None,
            end: 0.5,
        },
        ..SkyNow::default()
    };
    let plain_look = SkyLook {
        clouds: Some(plain.clone()),
        ..SkyLook::default()
    };
    let shade = cloud_shade(&plain, &Shown::of(&plain_look, sky, 12.0), 800.0);
    assert!(shade.color.abs_diff_eq(Vec3::new(0.5, 0.25, 0.0), 1e-6));
    assert_eq!(shade.fade, (200.0, 400.0));
}
