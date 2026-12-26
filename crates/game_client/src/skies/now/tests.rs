//! The sky shown: the look at the hour, the constant sky without one, and what `game/sky` holds.

use std::collections::BTreeMap;

use game_content::skies::looks::{ByHour, OpenLight};
use game_content::test_support::{shipped, shipped_sky_looks};

use super::*;
use crate::skies::hour::tests::told;

fn at(hour: f32) -> Moment {
    Moment {
        hour,
        lived: 0.0,
        clock: 0,
    }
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
    let sky = sky_at(&SkyLook::default(), &at(9.0));
    assert_eq!(sky, SkyNow::default());
}

/// The day the game ships: full at noon, dark and blue at midnight, and warm on the side the light
/// comes from.
#[test]
fn the_shipped_day_is_bright_at_noon_and_dark_at_midnight() {
    let look = shipped_look();
    let noon = sky_at(&look, &at(12.0));
    assert_eq!(noon.level, 1.0);
    assert!(seen(noon.tint).abs_diff_eq(seen(Color::WHITE), 1e-3));
    let midnight = sky_at(&look, &at(0.0));
    assert!((midnight.level - 0.2).abs() < 1e-6);
    assert!(seen(midnight.zenith).x < seen(noon.zenith).x / 2.0);
    let (dawn, dusk) = (sky_at(&look, &at(6.0)), sky_at(&look, &at(18.0)));
    assert_eq!((dawn.lit_yaw, dusk.lit_yaw), (270.0, 90.0));
    for sky in [dawn, dusk] {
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
        let now = sky_at(&look, &at(hour));
        let next = sky_at(&look, &at((hour + step) % 24.0));
        assert!((now.level - next.level).abs() < 0.01, "{hour}");
        for (name, a, b) in [
            ("zenith", now.zenith, next.zenith),
            ("horizon", now.horizon, next.horizon),
            ("tint", now.tint, next.tint),
            ("lit", now.lit, next.lit),
        ] {
            assert!(seen(a).distance(seen(b)) < 0.01, "{name} at {hour}");
        }
        // The lit side changes when nothing is lit.
        if now.lit_yaw != next.lit_yaw {
            assert!(seen(now.lit).distance(seen(now.horizon)) < 1e-3, "{hour}");
        }
    }
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((crate::schedule::plugin, super::super::looks::plugin, plugin))
        .init_resource::<ShadingSettings>()
        .insert_resource(told(12.0))
        .insert_resource(Skies(shipped().skies))
        .insert_resource(SkyLooks(shipped_sky_looks()));
    app
}

#[test]
fn the_sky_follows_the_hour_unless_it_is_held() {
    let mut app = app();
    app.insert_resource(told(0.0));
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
    app.insert_resource(SkyLooks(BTreeMap::from([("other:day".to_owned(), dark)])));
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
