//! What a biome makes of a sky, alone and beside others.

use game_content::skies::BiomeSky;
use game_content::skies::looks::changes::{CloudChange, LightChange};

use super::*;
use crate::skies::biomes::tests::shares;
use crate::skies::weather::Parts;
use crate::skies::weather::tests::shares as weathers;

const OPEN: OpenFog = OpenFog {
    start: 0.6,
    end: 200.0,
};

fn seen(color: Color) -> Vec3 {
    let color = Oklaba::from(color);
    Vec3::new(color.lightness, color.a, color.b)
}

fn base() -> Shown {
    let sky = SkyNow {
        level: 0.8,
        zenith: Color::srgb_u8(0x40, 0x60, 0xc0),
        horizon: Color::srgb_u8(0x80, 0xa0, 0xe0),
        lit: Color::srgb_u8(0xff, 0xb0, 0x80),
        ..SkyNow::default()
    };
    Shown {
        sky,
        cover: 0.3,
        cloud: Color::WHITE,
    }
}

/// `base()` as `change` makes it at `hour`, under a look that says nothing.
fn changed_at(change: &LookChange, hour: f32) -> Shown {
    let under = Under {
        look: &SkyLook::default(),
        rules: &SkyRules::default(),
        hour,
        open: &OPEN,
    };
    base().changed(change, &under)
}

fn sky(mix: Mixed) -> LookChange {
    LookChange {
        sky: Some(ColorChange::Mixed(mix)),
        ..LookChange::default()
    }
}

#[test]
fn a_change_that_says_nothing_changes_nothing() {
    assert_eq!(changed_at(&LookChange::default(), 12.0), base());
    let shown = changed_at(&sky(Mixed::Tint([255; 3])), 12.0);
    assert_eq!(shown, base());
}

#[test]
fn a_colour_is_multiplied_moved_or_greyed() {
    let of = |mix| changed_at(&sky(mix), 12.0).sky;
    let red = of(Mixed::Tint([255, 0, 0])).horizon.to_linear();
    // Not exactly none: the colour went through Oklab.
    assert!(red.green.abs() < 1e-6 && red.blue.abs() < 1e-6, "{red:?}");
    assert!((red.red - base().sky.horizon.to_linear().red).abs() < 1e-5);
    let white = of(Mixed::Toward([255; 3], 1.0));
    assert!(seen(white.lit).abs_diff_eq(seen(Color::WHITE), 1e-4));
    let gray = |level, share| seen(of(Mixed::Gray { level, share }).lit);
    let own = seen(base().sky.lit);
    assert!(gray(1.0, 1.0).abs_diff_eq(Vec3::new(own.x, 0.0, 0.0), 1e-4));
    assert!(gray(0.5, 1.0).abs_diff_eq(Vec3::new(own.x / 2.0, 0.0, 0.0), 1e-4));
    assert!(gray(0.5, 0.0).abs_diff_eq(own, 1e-4));
}

#[test]
fn light_is_multiplied_and_never_passes_full_day() {
    let of = |times| {
        let light = LightChange {
            times,
            tint: [255; 3],
        };
        let change = LookChange {
            light: Some(light),
            ..LookChange::default()
        };
        changed_at(&change, 12.0).sky.level
    };
    assert!((of(0.5) - 0.4).abs() < 1e-6);
    assert_eq!(of(2.0), 1.0);
}

/// Fog comes nearer and never goes, whatever is asked; and a short view keeps the blocks promised.
#[test]
fn fog_only_comes_nearer() {
    let change = |start, end, end_least| FogChange {
        start,
        end,
        end_least,
    };
    let fog = |start, end| SkyFog { start, end };
    let clear = fog(None, 1.0);
    let near = |fog, change| nearer(fog, &change, &OPEN);
    assert_eq!(
        near(clear, change(Some(0.2), None, 0.0)),
        fog(Some(0.2), 1.0)
    );
    assert_eq!(
        near(clear, change(None, Some(0.5), 0.0)),
        fog(Some(0.6), 0.5)
    );
    assert_eq!(
        near(clear, change(Some(0.9), None, 0.0)),
        fog(Some(0.6), 1.0)
    );
    let mist = fog(Some(0.1), 0.4);
    assert_eq!(near(mist, change(Some(0.3), Some(0.8), 0.0)), mist);
    // 150 blocks of the 200 drawn.
    assert_eq!(near(clear, change(None, Some(0.5), 150.0)).end, 0.75);
    assert_eq!(near(clear, change(None, Some(0.5), 900.0)).end, 1.0);
    assert_eq!(near(mist, change(None, Some(0.2), 900.0)).end, 0.4);
}

fn rules(names: &[&str]) -> SkyRules {
    SkyRules {
        biomes: (names.iter())
            .map(|&name| (name.to_owned(), BiomeSky::default()))
            .collect(),
        ..SkyRules::default()
    }
}

/// Two biomes share the sky by how much each is there, a biome without a look has the world's, and the
/// order they are met in does not matter.
#[test]
fn biomes_share_the_sky() {
    let change = |cover| LookChange {
        clouds: Some(CloudChange {
            cover: Some(cover),
            color: None,
        }),
        ..sky(Mixed::Toward([0; 3], 1.0))
    };
    let look = SkyLook {
        biomes: vec![
            ("b:dark".to_owned(), change(1.0)),
            ("b:unlisted".to_owned(), change(0.0)),
        ],
        ..SkyLook::default()
    };
    let rules = rules(&["b:plain", "b:dark"]);
    let under = Under {
        look: &look,
        rules: &rules,
        hour: 12.0,
        open: &OPEN,
    };
    let over = |list: &[(u8, f32)]| base().over_biomes(&shares(list), &under);
    let plain: [&[(u8, f32)]; 4] = [&[], &[(1, 1.0)], &[(0, 0.5), (1, 0.5)], &[(9, 1.0)]];
    for alone in plain {
        assert_eq!(over(alone), base(), "{alone:?}");
    }
    let dark = over(&[(2, 1.0)]);
    assert_eq!(dark.cover, 1.0);
    assert!(seen(dark.sky.zenith).x < 1e-4);
    for list in [[(1, 0.75), (2, 0.25)], [(2, 0.25), (1, 0.75)]] {
        let shared = over(&list);
        let expected = seen(base().sky.zenith) * 0.75;
        assert!(seen(shared.sky.zenith).abs_diff_eq(expected, 1e-4));
        assert!((shared.cover - (0.3 * 0.75 + 0.25)).abs() < 1e-5);
    }
    // Shares that make less than a whole, a biome just forgotten: still a mean.
    let less = over(&[(1, 0.6), (2, 0.2)]);
    assert!((less.cover - (0.3 * 0.75 + 0.25)).abs() < 1e-5);
}

/// Each weather has its share of the sky and of the clouds apart; a biome's mist stays under one that
/// asks for less, and no weather takes the light under the least.
#[test]
fn a_weather_goes_over_the_biomes() {
    let fog = |end| {
        Some(FogChange {
            start: Some(0.1),
            end: Some(end),
            end_least: 0.0,
        })
    };
    let mist = LookChange {
        fog: fog(0.4),
        ..LookChange::default()
    };
    let wet = WeatherLook {
        change: LookChange {
            light: Some(LightChange {
                times: 0.01,
                tint: [255; 3],
            }),
            fog: fog(0.8),
            clouds: Some(CloudChange {
                cover: Some(1.0),
                color: None,
            }),
            clear: Some(0.0),
            ..LookChange::default()
        },
        ..WeatherLook::default()
    };
    let look = SkyLook {
        biomes: vec![("b:mist".to_owned(), mist)],
        weathers: vec![("a:wet".to_owned(), wet)],
        ..SkyLook::default()
    };
    let shipped = game_content::test_support::shipped().skies;
    let (_, kind) = &shipped.world().unwrap().1.weathers[0];
    let rules = SkyRules {
        weathers: ["a:dry", "a:wet"]
            .map(|name| (name.to_owned(), kind.clone()))
            .to_vec(),
        ..rules(&["b:mist"])
    };
    let under = Under {
        look: &look,
        rules: &rules,
        hour: 12.0,
        open: &OPEN,
    };
    let there = base().over_biomes(&shares(&[(1, 1.0)]), &under);
    let of = |list: &[(u8, Parts)]| there.over_weathers(&weathers(list), &under);
    let part = |sky, clouds| Parts {
        sky,
        clouds,
        falling: 0.0,
    };
    assert_eq!(of(&[]), there);
    assert_eq!(of(&[(0, part(1.0, 1.0))]), there, "without a look");
    assert_eq!(of(&[(9, part(1.0, 1.0))]), there, "past the list");
    let wet = of(&[(1, part(1.0, 1.0))]);
    assert_eq!(wet.sky.level, look.light_least);
    assert_eq!(wet.sky.fog, there.sky.fog, "nearer already");
    assert_eq!((wet.cover, wet.sky.clear), (1.0, 0.0));
    // Its clouds are there, its sky is not.
    let coming = of(&[(0, part(1.0, 0.0)), (1, part(0.0, 1.0))]);
    assert_eq!((coming.cover, coming.sky), (1.0, there.sky));
    let half = of(&[(0, part(0.5, 1.0)), (1, part(0.5, 0.0))]);
    assert!((half.sky.clear - 0.5).abs() < 1e-6);
    assert_eq!(half.cover, there.cover);
}

/// A night darker than the least stays as dark as it is.
#[test]
fn only_the_hour_goes_under_the_least_light() {
    let mut night = base();
    night.sky.level = 0.05;
    let change = LookChange {
        light: Some(LightChange {
            times: 0.5,
            tint: [255; 3],
        }),
        ..LookChange::default()
    };
    let under = Under {
        look: &SkyLook::default(),
        rules: &SkyRules::default(),
        hour: 0.0,
        open: &OPEN,
    };
    assert_eq!(night.changed(&change, &under).sky.level, 0.05);
}

/// Every shipped weather but the first changes something, and every shipped biome, at every hour.
#[test]
fn the_shipped_layers_are_listed_and_seen() {
    let skies = game_content::test_support::shipped().skies;
    let (name, rules) = skies.world().unwrap();
    let look = game_content::test_support::shipped_sky_looks()
        .remove(name)
        .unwrap();
    assert_eq!(look.unlisted(rules).count(), 0);
    for (place, (weather, _)) in rules.weathers.iter().enumerate() {
        let known = look.weathers.iter().find(|(name, _)| name == weather);
        let changes = known.is_some_and(|(_, look)| look.change != LookChange::default());
        let first = rules.first_weather.map(usize::from) == Some(place);
        assert_eq!(changes, !first, "{weather}");
    }
    assert!(!look.biomes.is_empty());
    for (biome, change) in &look.biomes {
        for hour in [0.0, 6.0, 12.0, 18.0] {
            let shown = changed_at(change, hour);
            assert_ne!(shown, base(), "{biome} at {hour}");
        }
    }
}
