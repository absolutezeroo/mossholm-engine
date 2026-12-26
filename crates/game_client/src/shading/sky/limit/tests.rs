//! What a pack and a server that want the view to flash get.

use super::*;
use crate::shading::sky::objects::{HungDisc, Place};

const DT: f32 = 1.0 / 60.0;

/// Relative luminance, of WCAG.
fn luminance(color: Vec3) -> f32 {
    color.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

fn dark() -> SkyNow {
    SkyNow {
        level: 0.0,
        zenith: Color::BLACK,
        horizon: Color::BLACK,
        lit: Color::BLACK,
        clear: 0.0,
        ..SkyNow::default()
    }
}

fn white() -> SkyNow {
    SkyNow {
        zenith: Color::WHITE,
        horizon: Color::WHITE,
        lit: Color::WHITE,
        ..SkyNow::default()
    }
}

fn strike(seed: u32, age_s: f32) -> Strike {
    Strike {
        bolt: HungBolt {
            seed,
            toward: Vec2::X,
            distance: 100.0,
            foot: -64.0,
            top: 100.0,
            color: Color::WHITE,
            seen: 0.0,
        },
        flash: 1.0,
        age_s,
    }
}

/// The luminances of a sky: its light, then its colours.
fn all(sky: &SkyNow) -> [f32; 4] {
    [
        light(sky),
        linear(sky.zenith),
        linear(sky.horizon),
        linear(sky.lit),
    ]
    .map(luminance)
}

fn step(limiter: &mut Limiter, sky: &SkyNow, strikes: &[Strike], flashes: Flashes) -> LimitedSky {
    limiter.step((sky, &SkyObjects::default()), strikes, flashes, 0.6, DT)
}

/// Another sky, another weather or another hour each tick: whatever is asked, no second changes the
/// light by more than a quarter of full day.
#[test]
fn a_server_that_changes_its_mind_each_tick_makes_nothing_flash() {
    for every in [1, 3, 20, 600] {
        let mut limiter = Limiter::default();
        let mut seen = Vec::new();
        for frame in 0..1200 {
            let asked = if frame / every % 2 == 0 {
                dark()
            } else {
                white()
            };
            let drawn = step(&mut limiter, &asked, &[], Flashes::Full);
            seen.push(all(&drawn.sky));
        }
        for second in seen.windows(61) {
            for (from, to) in second[0].iter().zip(second[60]) {
                assert!((from - to).abs() <= A_SECOND + 1e-3, "each {every} frames");
            }
        }
    }
}

/// A fog that comes and goes each frame takes the far clouds with it no faster than the land.
#[test]
fn the_clouds_end_where_the_fog_shown_does() {
    let asked = |end: f32| {
        let mut sky = white();
        sky.fog.end = end;
        let clouds = CloudShade {
            color: Vec3::ONE,
            opacity: 0.8,
            underside: 0.7,
            fade: (400.0 * end, 800.0 * end),
        };
        let objects = SkyObjects {
            clouds: Some(clouds),
            ..SkyObjects::default()
        };
        (sky, objects)
    };
    let mut limiter = Limiter::default();
    let mut draw = |end: f32| {
        let (sky, objects) = asked(end);
        let drawn = limiter.step((&sky, &objects), &[], Flashes::Full, 0.6, DT);
        let (_, clouds_end) = drawn.objects.clouds.unwrap().fade;
        assert!((clouds_end - 800.0 * drawn.sky.fog.end).abs() < 0.1);
        clouds_end
    };
    let mut last = draw(1.0);
    for frame in 0..1200 {
        let end = draw(if frame / 60 % 2 == 0 { 0.1 } else { 1.0 });
        assert!((end - last).abs() <= 800.0 * A_SECOND * DT + 0.1);
        last = end;
    }
    for _ in 0..60 * 5 {
        last = draw(0.1);
    }
    assert_eq!(last, 800.0 * 0.1, "reached, exactly");
}

/// A sky that stays is reached, exactly: nothing is written any more.
#[test]
fn what_is_asked_is_reached() {
    let mut limiter = Limiter::default();
    step(&mut limiter, &dark(), &[], Flashes::Full);
    let asked = SkyNow {
        lit: Color::srgb(0.9, 0.5, 0.2),
        lit_yaw: 90.0,
        tint: Color::srgb(0.9, 0.8, 0.7),
        fog: super::super::SkyFog {
            start: Some(0.2),
            end: 0.5,
        },
        ..white()
    };
    let mut drawn = LimitedSky::default();
    for _ in 0..60 * 10 {
        drawn = step(&mut limiter, &asked, &[], Flashes::Full);
    }
    assert_eq!(drawn.sky, asked);
}

/// The lit side never turns while it is seen: it goes out first.
#[test]
fn the_lit_side_does_not_jump_across_the_sky() {
    let west = SkyNow {
        horizon: Color::BLACK,
        lit: Color::WHITE,
        lit_yaw: 90.0,
        ..dark()
    };
    let mut limiter = Limiter::default();
    let mut last = step(&mut limiter, &west, &[], Flashes::Full).sky;
    let east = SkyNow {
        lit_yaw: 270.0,
        ..west
    };
    for _ in 0..60 * 12 {
        let sky = step(&mut limiter, &east, &[], Flashes::Full).sky;
        if sky.lit_yaw != last.lit_yaw {
            assert!(luminance(linear(last.lit)) < 0.005);
        }
        last = sky;
    }
    assert_eq!(last, east);
}

/// The first sky of a world comes at once over the one the menus are written on, and no second one.
#[test]
fn entering_shows_the_sky_at_once_and_once() {
    let mut limiter = Limiter::default();
    for _ in 0..30 {
        let drawn = step(&mut limiter, &SkyNow::default(), &[], Flashes::Full);
        assert_eq!(drawn.sky, SkyNow::default());
    }
    assert_eq!(step(&mut limiter, &dark(), &[], Flashes::Full).sky, dark());
    let after = step(&mut limiter, &white(), &[], Flashes::Full).sky;
    assert!(after.level <= A_SECOND * DT + 1e-6);
    // Nor by going back to the sky of the menus.
    let after = step(&mut limiter, &SkyNow::default(), &[], Flashes::Full).sky;
    assert!(after.level <= 2.0 * A_SECOND * DT + 1e-6);
}

/// A new strike each frame, asking for the light of full day: one is seen a second, and the light it
/// adds stays under a tenth, that nobody counts as a flash.
#[test]
fn strikes_are_one_a_second_and_faint() {
    let mut limiter = Limiter::default();
    step(&mut limiter, &dark(), &[], Flashes::Full);
    let (mut pulses, mut before, mut most) = (0, 0.0, 0.0_f32);
    let mut seeds = Vec::new();
    for frame in 0..600 {
        // Several at once.
        let strikes = [strike(3 * frame, 0.0), strike(3 * frame + 1, 0.1)];
        let drawn = step(&mut limiter, &dark(), &strikes, Flashes::Full);
        let now = all(&drawn.sky);
        assert!(now.iter().all(|one| (one - now[0]).abs() < 1e-4));
        if before == 0.0 && now[0] > 0.0 {
            pulses += 1;
        }
        (before, most) = (now[0], most.max(now[0]));
        seeds.extend(drawn.objects.bolt.map(|bolt| bolt.seed));
    }
    seeds.dedup();
    assert!((9..=10).contains(&pulses), "{pulses}");
    assert_eq!(seeds.len(), pulses);
    assert!((0.05..=PULSE + 1e-4).contains(&most), "{most}");
}

/// A server whose clock stops in the middle of a strike, or that says the same one again and again.
#[test]
fn a_strike_is_seen_once() {
    let mut limiter = Limiter::default();
    step(&mut limiter, &dark(), &[], Flashes::Full);
    let seen = (0..600).filter(|_| {
        let drawn = step(&mut limiter, &dark(), &[strike(7, 0.1)], Flashes::Full);
        drawn.objects.bolt.is_some()
    });
    let seconds = seen.count() as f32 * DT;
    assert!(
        (0.4..=RISE_S + FALL_S + 0.05).contains(&seconds),
        "{seconds}"
    );
    // One that is over was missed.
    let mut limiter = Limiter::default();
    let drawn = step(&mut limiter, &dark(), &[strike(8, LATE_S)], Flashes::Full);
    assert_eq!(drawn.objects.bolt, None);
    assert!(limiter.seen.is_none());
}

#[test]
fn the_player_chooses_what_is_seen_of_a_strike() {
    let of = |flashes| {
        let mut limiter = Limiter::default();
        step(&mut limiter, &dark(), &[], flashes);
        let (mut bolt, mut most) = (false, 0.0_f32);
        for _ in 0..30 {
            let drawn = step(&mut limiter, &dark(), &[strike(1, 0.0)], flashes);
            bolt |= drawn.objects.bolt.is_some();
            most = most.max(all(&drawn.sky)[0]);
        }
        (bolt, most > 0.0)
    };
    assert_eq!(of(Flashes::Full), (true, true));
    assert_eq!(of(Flashes::Reduced), (true, false));
    assert_eq!(of(Flashes::Off), (false, false));
    assert_eq!(Flashes::default(), Flashes::Reduced);
}

/// An hour that jumps: the disc fades where it is, then comes where it goes, and is never seen
/// between.
#[test]
fn a_disc_never_jumps_while_it_is_seen() {
    let at = |hour| SkyObjects {
        discs: vec![HungDisc {
            place: Place::at(hour, 12.0, 0.0),
            size_degrees: 90.0,
            layer: 0,
            pixels: 32,
        }],
        ..SkyObjects::default()
    };
    let sky = SkyNow {
        clear: 1.0,
        ..dark()
    };
    let mut limiter = Limiter::default();
    let mut draw = |hour: f32| {
        let objects = at(hour);
        limiter.step((&sky, &objects), &[], Flashes::Full, 0.6, DT)
    };
    let mut last = draw(8.0);
    // Time that goes is followed.
    last = {
        let next = draw(8.01);
        assert_eq!(next.objects.discs, at(8.01).discs);
        assert!(next.sky.clear >= last.sky.clear);
        next
    };
    for frame in 0..60 * 20 {
        // Back and forth, then for good.
        let hour = if frame < 600 && frame % 2 == 0 {
            8.01
        } else {
            16.0
        };
        let next = draw(hour);
        if next.objects.discs != last.objects.discs {
            assert!(last.sky.clear <= 0.0, "{}", last.sky.clear);
        }
        assert!((next.sky.clear - last.sky.clear).abs() <= A_SECOND * DT + 1e-6);
        last = next;
    }
    assert_eq!((last.objects, last.sky.clear), (at(16.0), 1.0));
}

/// The system: what is drawn is limited while one plays, and the debug channel's sky is not.
#[test]
fn a_held_sky_is_shown_as_it_is_said() {
    let mut app = App::new();
    app.add_plugins(plugin).insert_resource(dark());
    let level = |app: &mut App| {
        app.update();
        app.world().resource::<LimitedSky>().sky.level
    };
    assert_eq!(level(&mut app), 0.0);
    app.insert_resource(white());
    assert_eq!(level(&mut app), 0.0, "no time went");
    app.insert_resource(SkyHeld(true));
    assert_eq!(level(&mut app), 1.0);
}
