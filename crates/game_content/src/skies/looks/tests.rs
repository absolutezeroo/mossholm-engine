//! What skies look like: the shipped one, the hours around midnight, one refusal a rule, and what
//! another pack may add.

use std::collections::BTreeMap;

use proptest::prelude::*;

use super::changes::{ColorChange, Comes, Mix, WeatherLook};
use super::*;
use crate::skies::SkyPack;
use crate::{ContentError, LoadError, pack::PackManifest};

type Read = Result<BTreeMap<String, SkyLook>, Vec<String>>;

/// The looks of `(pack, what it needs, its files)`.
fn load(packs: &[(&str, &[&str], &[(&str, &str)])]) -> Read {
    let manifests: Vec<PackManifest> = packs
        .iter()
        .map(|(id, needs, _)| {
            let needs: Vec<String> = (needs.iter())
                .map(|id| format!("(id: \"{id}\", version: \"*\")"))
                .collect();
            let depends = needs.join(", ");
            let text =
                format!("(id: \"{id}\", version: \"0.1.0\", api_version: 1, depends: [{depends}])");
            ron::from_str(&text).unwrap()
        })
        .collect();
    let sources: Vec<SkyPack<'_, &str>> = packs
        .iter()
        .zip(&manifests)
        .map(|((id, _, files), manifest)| SkyPack {
            dir: id,
            manifest,
            files,
        })
        .collect();
    load_sky_looks(&sources).map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ContentError::to_string).collect(),
        other => vec![other.to_string()],
    })
}

fn one(file: &str) -> Result<SkyLook, Vec<String>> {
    load(&[("a", &[], &[("day.ron", file)])])
        .map(|mut looks| looks.remove("a:day").expect("the file is a sky"))
}

#[test]
fn the_shipped_look_is_the_sky_of_its_worlds() {
    let looks = crate::test_support::shipped_sky_looks();
    let skies = crate::test_support::shipped().skies;
    let (name, rules) = skies.world().unwrap();
    let look = &looks[name];
    let light = |hour| look.light.around(hour).map(|(before, ..)| *before).unwrap();
    // Full day over the whole part of that name, and a night at the hours that have one.
    let hour = |part: &str| {
        let part = rules.parts.iter().find(|found| found.name == part).unwrap();
        f32::from(part.from) / 1_000.0
    };
    assert_eq!((light(hour("day")).level, light(12.0).level), (1.0, 1.0));
    let night = light(hour("night"));
    assert_eq!((night.level, night.at_new), (0.2, 0.12));
    assert_eq!(light(0.0), night);
    assert_eq!(look.darkness, Some(0.03));
    assert!(look.light_least >= look.darkness.unwrap());
}

#[test]
fn a_list_by_hour_goes_around_midnight() {
    let look = one(r##"(light: [
            (hour: 6.0, level: 0.0),
            (hour: 18.0, level: 1.0, at_new: 0.5, tint: "#ff0000"),
        ])"##)
    .unwrap();
    let at = |hour| {
        let (before, after, share) = look.light.around(hour).unwrap();
        (before.level, after.level, share)
    };
    assert_eq!(at(6.0), (0.0, 1.0, 0.0));
    assert_eq!(at(9.0), (0.0, 1.0, 0.25));
    assert_eq!(at(18.0), (1.0, 0.0, 0.0));
    assert_eq!(at(0.0), (1.0, 0.0, 0.5));
    assert_eq!(at(3.0), (1.0, 0.0, 0.75));
    let lights: Vec<&OpenLight> = look.light.values().collect();
    assert_eq!((lights[0].at_new, lights[0].tint), (0.0, [255; 3]));
    assert_eq!((lights[1].at_new, lights[1].tint), (0.5, [255, 0, 0]));
}

proptest! {
    #[test]
    fn any_hour_is_between_two_keys(
        hours in proptest::collection::btree_set(0_u16..24_000, 1..=MAX_HOUR_KEYS),
        hour in 0_u16..24_000,
    ) {
        let keys: Vec<(f32, u16)> = (hours.iter())
            .map(|from| (f32::from(*from) / 1_000.0, *from))
            .collect();
        let (before, after, share) = ByHour { keys }
            .around(f32::from(hour) / 1_000.0)
            .map(|(before, after, share)| (*before, *after, share))
            .unwrap();
        prop_assert!((0.0..=1.0).contains(&share));
        let last = hours.iter().copied().rfind(|from| *from <= hour);
        prop_assert_eq!(Some(before), last.or(hours.last().copied()));
        let next = hours.iter().copied().find(|from| *from > hour);
        prop_assert_eq!(Some(after), next.or(hours.first().copied()));
    }
}

#[test]
fn what_a_file_leaves_out_is_the_clients_own() {
    assert_eq!(one("()").unwrap(), SkyLook::default());
    let look = one(r##"(sky: [(hour: 0, zenith: "#000001", horizon: "#000002")])"##).unwrap();
    let colors = look.colors.values().next().unwrap();
    assert_eq!(colors.lit, colors.horizon);
    assert_eq!(look.light, ByHour::default());
}

#[test]
fn a_wrong_value_is_refused_with_its_place() {
    let hours = |count: usize| {
        let keys: Vec<String> = (0..count)
            .map(|index| format!("(hour: {}, level: 1.0)", index as f32 / 2.0))
            .collect();
        format!("(light: [{}])", keys.join(", "))
    };
    assert!(one(&hours(MAX_HOUR_KEYS)).is_ok());
    for (file, says) in [
        ("(light: [])".to_owned(), "0 hours"),
        (hours(MAX_HOUR_KEYS + 1), "33 hours"),
        ("(light: [(hour: 24.0, level: 1.0)])".to_owned(), "hour 24"),
        ("(light: [(hour: -1.0, level: 1.0)])".to_owned(), "hour -1"),
        ("(light: [(hour: NaN, level: 1.0)])".to_owned(), "hour NaN"),
        (
            "(light: [(hour: 6.0, level: 1.0), (hour: 6.0, level: 0.5)])".to_owned(),
            "hour 6 is not after 6",
        ),
        ("(light: [(hour: 6.0, level: 1.5)])".to_owned(), "`level`"),
        ("(light: [(hour: 6.0, level: NaN)])".to_owned(), "`level`"),
        (
            "(light: [(hour: 6.0, level: 1.0, at_new: -0.1)])".to_owned(),
            "`at_new`",
        ),
        (
            r##"(light: [(hour: 6.0, level: 1.0, tint: "#FFFFFF")])"##.to_owned(),
            "`tint`",
        ),
        (
            r##"(sky: [(hour: 6.0, zenith: "blue", horizon: "#ffffff")])"##.to_owned(),
            "`zenith`",
        ),
        ("(horizon_degrees: 4.0)".to_owned(), "`horizon_degrees`"),
        ("(light_least: 1.1)".to_owned(), "`light_least`"),
        ("(darkness: inf)".to_owned(), "`darkness`"),
        ("(fog: (start: 1.2))".to_owned(), "`start`"),
        ("(fog: (end: 0.05))".to_owned(), "`end`"),
        ("(gleam: 1)".to_owned(), "gleam"),
    ] {
        let errors = one(&file).unwrap_err();
        assert_eq!(errors.len(), 1, "{file}: {errors:?}");
        assert!(errors[0].contains(says), "{file}: {errors:?}");
        assert!(errors[0].contains("a/assets/skies/day.ron"), "{errors:?}");
    }
}

/// An entry is taken whole, from a pack that depends on the one that wrote it.
#[test]
fn another_pack_changes_an_entry_without_touching_the_others() {
    let game: &[(&str, &str)] = &[(
        "day.ron",
        "(light: [(hour: 0, level: 1.0)], darkness: 0.1, fog: (start: 0.5, end: 0.9))",
    )];
    let darker = "(extends: \"a:day\", light: [(hour: 0, level: 0.5)], fog: (end: 0.8))";
    let looks = load(&[("a", &[], game), ("b", &["a"], &[("more.ron", darker)])]).unwrap();
    assert_eq!(looks.len(), 1);
    let look = &looks["a:day"];
    assert_eq!(look.light.values().next().unwrap().level, 0.5);
    assert_eq!(look.darkness, Some(0.1), "left as it was");
    assert_eq!((look.fog.start, look.fog.end), (None, 0.8), "whole");

    // Two that do not know each other may not both write it.
    let two = load(&[
        ("a", &[], game),
        ("b", &["a"], &[("more.ron", darker)]),
        (
            "c",
            &["a"],
            &[("more.ron", "(extends: \"a:day\", darkness: 0.2)")],
        ),
    ]);
    assert!(two.is_ok(), "not the same entry");
    let errors = load(&[
        ("a", &[], game),
        ("b", &["a"], &[("more.ron", darker)]),
        ("c", &["a"], &[("more.ron", darker)]),
    ])
    .unwrap_err();
    assert_eq!(errors.len(), 2, "the light and the fog: {errors:?}");
}

#[test]
fn a_disc_and_the_stars_read_their_values() {
    let look = one(
        r##"(
            discs: {"far": (texture: "one"), "near": (texture: "a:two", phases: 4, noon: 3.0, leads: true)},
            stars: (count: 10, shown: [(5.0, 1.0), (6.0, 0.0)]),
        )"##,
    )
    .unwrap();
    let (name, far) = &look.discs[0];
    assert_eq!((name.as_str(), far.texture.as_str()), ("far", "a:one"));
    assert_eq!((far.size_degrees, far.noon, far.phases), (8.0, 12.0, 1));
    let images: Vec<_> = look.images().collect();
    assert_eq!(images, [("a:one", 1), ("a:two", 4)]);
    let stars = look.stars.unwrap();
    assert_eq!((stars.size_degrees, stars.color), (0.35, [255; 3]));
    assert_eq!(stars.shown.around(5.5), Some((&1.0, &0.0, 0.5)));
}

#[test]
fn a_wrong_disc_is_refused_with_its_place() {
    let disc = |fields: &str| format!("(discs: {{\"it\": ({fields})}})");
    let many: Vec<String> = (0..=MAX_DISCS)
        .map(|index| format!("\"d{index}\": (texture: \"one\")"))
        .collect();
    for (file, says) in [
        (disc("texture: \"One\""), "`One`"),
        (disc("texture: \"b:one\""), "does not depend on `b`"),
        (disc("texture: \"one\", phases: 0"), "`phases`"),
        (disc("texture: \"one\", phases: 65"), "`phases`"),
        (
            disc("texture: \"one\", size_degrees: 0.1"),
            "`size_degrees`",
        ),
        (disc("texture: \"one\", noon: 25.0"), "`noon`"),
        (
            disc("texture: \"one\", tilt_degrees: 61.0"),
            "`tilt_degrees`",
        ),
        (format!("(discs: {{{}}})", many.join(", ")), "9 discs"),
        ("(stars: (count: 4097))".to_owned(), "4097 stars"),
        (
            "(stars: (count: 4096, size_degrees: 2.0))".to_owned(),
            "at most 1350",
        ),
        ("(stars: (count: 1, shown: []))".to_owned(), "0 hours"),
        (
            "(stars: (count: 1, shown: [(5.0, 1.5)]))".to_owned(),
            "`shown`",
        ),
    ] {
        let errors = one(&file).unwrap_err();
        assert_eq!(errors.len(), 1, "{file}: {errors:?}");
        assert!(errors[0].contains(says), "{file}: {errors:?}");
    }
}

#[test]
fn clouds_read_their_values() {
    let look = one("(clouds: (height: 192, cover: 0.5))").unwrap();
    let clouds = look.clouds.unwrap();
    assert_eq!((clouds.height, clouds.cell, clouds.cover), (192, 16, 0.5));
    assert!(clouds.color.is_empty());
    for (fields, says) in [
        ("", "height"),
        ("height: 5000", "`height`"),
        ("height: 1, cell: 7", "`cell`"),
        ("height: 1, thickness: 33.0", "`thickness`"),
        ("height: 1, cover: 1.1", "`cover`"),
        ("height: 1, opacity: -0.1", "`opacity`"),
        ("height: 1, speed: 21.0", "`speed`"),
        ("height: 1, toward_degrees: 361.0", "`toward_degrees`"),
        ("height: 1, underside: 2.0", "`underside`"),
        ("height: 1, color: [(1.0, \"white\")]", "`color`"),
    ] {
        let errors = one(&format!("(clouds: ({fields}))")).unwrap_err();
        assert_eq!(errors.len(), 1, "{fields}: {errors:?}");
        assert!(errors[0].contains(says), "{fields}: {errors:?}");
    }
}

#[test]
fn a_biome_reads_its_changes() {
    let look = one("(biomes: {\"b:one\": (
            sky: gray(0.75, 0.7),
            light: (times: 0.5),
            fog: (start: 0.2, end_least: 64.0),
            clouds: (cover: 1.0, color: keys([(5.0, \"#010203\")])),
        ), \"b:two\": (sky: keys([(hour: 1.0, zenith: \"#000001\", horizon: \"#000002\")]))},
        blend: (blocks: 8.0))")
    .unwrap();
    assert_eq!(
        look.blend,
        Blend {
            blocks: 8.0,
            seconds: 1.5
        }
    );
    let [(one, first), (_, second)] = &look.biomes[..] else {
        panic!("{:?}", look.biomes);
    };
    assert_eq!(one, "b:one");
    let gray = Mix::Gray {
        level: 0.75,
        share: 0.7,
    };
    assert_eq!(first.sky, Some(ColorChange::Mixed(gray)));
    assert_eq!(first.light.unwrap().tint, [255; 3]);
    let fog = first.fog.unwrap();
    assert_eq!((fog.start, fog.end, fog.end_least), (Some(0.2), None, 64.0));
    let clouds = first.clouds.as_ref().unwrap();
    let keys = ByHour::constant([1, 2, 3]);
    assert!(matches!(&clouds.color, Some(ColorChange::Keys(found))
        if found.values().eq(keys.values())));
    assert!(matches!(&second.sky, Some(ColorChange::Keys(keys)) if !keys.is_empty()));

    let rules = SkyRules {
        biomes: vec![("b:one".to_owned(), crate::skies::BiomeSky::default())],
        ..SkyRules::default()
    };
    assert_eq!(look.unlisted(&rules).collect::<Vec<_>>(), ["b:two"]);
}

#[test]
fn a_wrong_change_is_refused_with_its_place() {
    for (fields, says) in [
        ("sky: gray(1.5, 0.5)", "`gray`"),
        ("sky: tint(\"red\")", "`tint`"),
        ("sky: toward(\"#ffffff\", -0.5)", "`toward`"),
        ("sky: keys([])", "0 hours"),
        ("light: (times: 3.0)", "`times`"),
        ("fog: (end: 0.0)", "`end`"),
        ("fog: (end_least: -1.0)", "`end_least`"),
        ("clouds: (cover: 2.0)", "`cover`"),
        ("clouds: (height: 3)", "height"),
        ("comes: ()", "comes"),
    ] {
        let errors = one(&format!("(biomes: {{\"b:one\": ({fields})}})")).unwrap_err();
        assert_eq!(errors.len(), 1, "{fields}: {errors:?}");
        assert!(errors[0].contains(says), "{fields}: {errors:?}");
    }
    let errors = one("(biomes: {\"one\": ()})").unwrap_err();
    assert!(errors[0].contains("the name of a biome"), "{errors:?}");
    let errors = one("(blend: (blocks: 65.0))").unwrap_err();
    assert!(errors[0].contains("`blocks`"), "{errors:?}");
}

#[test]
fn a_weather_reads_its_look() {
    let look = one("(weathers: {\"b:wet\": (
            comes: (clouds: (0.0, 0.5)),
            sky: gray(0.5, 1.0),
            clouds: (cover: 1.0),
            clear: 0.0,
        ), \"b:dry\": ()})")
    .unwrap();
    let [(_, dry), (name, wet)] = &look.weathers[..] else {
        panic!("{:?}", look.weathers);
    };
    assert_eq!((name.as_str(), dry), ("b:wet", &WeatherLook::default()));
    assert_eq!(
        (wet.clouds_come, wet.sky_comes),
        (Comes(0.0, 0.5), Comes(0.0, 1.0))
    );
    assert_eq!(wet.change.clear, Some(0.0));
    assert!(wet.change.sky.is_some() && wet.change.light.is_none());
    let rules = SkyRules::default();
    assert_eq!(
        look.unlisted(&rules).collect::<Vec<_>>(),
        ["b:dry", "b:wet"]
    );

    for (fields, says) in [
        ("comes: (sky: (0.5, 0.5))", "`comes`"),
        ("comes: (sky: (-0.1, 0.5))", "`comes`"),
        ("comes: (clouds: (0.0, 1.1))", "`comes`"),
        ("comes: (other: (0.0, 1.0))", "other"),
        ("clear: 1.5", "`clear`"),
        ("fog: (start: 2.0)", "`start`"),
    ] {
        let errors = one(&format!("(weathers: {{\"b:one\": ({fields})}})")).unwrap_err();
        assert_eq!(errors.len(), 1, "{fields}: {errors:?}");
        assert!(errors[0].contains(says), "{fields}: {errors:?}");
    }
    let errors = one("(weathers: {\"one\": ()})").unwrap_err();
    assert!(errors[0].contains("the name of a weather"), "{errors:?}");
}

#[test]
fn what_falls_reads_its_look() {
    let look = one("(weathers: {\"b:wet\": (
            comes: (precipitation: (0.5, 1.0)),
            precipitation: (
                warm: (texture: \"lines\", speed: 14.0, slant: 0.15, splash: true),
                cold: (texture: \"a:dots\", speed: 2.5, sway: 0.4),
            ),
        ), \"b:more\": (precipitation: (warm: (texture: \"lines\", speed: 9.0)))})");
    // `one` has a single pack: a picture of another is refused by its name.
    assert!(look.unwrap_err()[0].contains("a:dots"));
    let look = one("(weathers: {\"b:wet\": (precipitation: (
            warm: (texture: \"lines\", speed: 14.0, slant: 0.15, splash: true),
            cold: (texture: \"dots\", speed: 2.5, sway: 0.4),
        )), \"b:more\": (precipitation: (warm: (texture: \"lines\", speed: 9.0)))})")
    .unwrap();
    let (_, wet) = &look.weathers[1];
    let warm = wet.warm.as_ref().unwrap();
    assert_eq!((warm.speed, warm.slant, warm.sway), (14.0, 0.15, 0.0));
    assert!(warm.splash && !wet.cold.as_ref().unwrap().splash);
    // Each picture once, whatever the weathers that share it.
    let images: Vec<_> = look.images().map(|(_, squares)| squares).collect();
    assert_eq!(images, [1, 1]);

    for (fields, says) in [
        ("speed: 0.0", "`speed`"),
        ("speed: 41.0", "`speed`"),
        ("speed: 9.0, slant: 0.3", "`slant`"),
        ("speed: 9.0, slant: -0.1", "`slant`"),
        ("speed: 9.0, sway: 3.0", "`sway`"),
        ("speed: 9.0, width: 3.0", "width"),
    ] {
        let warm = format!("(warm: (texture: \"lines\", {fields}))");
        let look = format!("(weathers: {{\"b:one\": (precipitation: {warm})}})");
        let errors = one(&look).unwrap_err();
        assert_eq!(errors.len(), 1, "{fields}: {errors:?}");
        assert!(errors[0].contains(says), "{fields}: {errors:?}");
    }
}

#[test]
fn strikes_are_read_within_their_bounds() {
    let look = one(
        "(weathers: {\"b:one\": (strikes: (per_minute: 2, color: \"#102030\", flash: 0.5)),
        \"b:two\": (strikes: (per_minute: 0.5))})",
    )
    .unwrap();
    let strikes: Vec<_> = (look.weathers.iter())
        .map(|(_, look)| look.strikes.clone().unwrap())
        .map(|strikes| (strikes.per_minute, strikes.color, strikes.flash))
        .collect();
    assert_eq!(strikes, [(2.0, [16, 32, 48], 0.5), (0.5, [255; 3], 0.0)]);
    for (fields, says) in [
        ("per_minute: 21", "`per_minute`"),
        ("per_minute: -1", "`per_minute`"),
        ("per_minute: 2, flash: 1.5", "`flash`"),
        ("per_minute: 2, color: \"blue\"", "`color`"),
        ("flash: 0.1", "per_minute"),
    ] {
        let look = format!("(weathers: {{\"b:one\": (strikes: ({fields}))}})");
        let errors = one(&look).unwrap_err();
        assert!(errors[0].contains(says), "{fields}: {errors:?}");
    }
}

/// An add-on brings the look of a weather of its own, and gives another to one of the game's.
#[test]
fn another_pack_adds_a_weather() {
    let game: &[(&str, &str)] = &[("day.ron", "(weathers: {\"a:wet\": (clear: 0.5)})")];
    let more: &[(&str, &str)] = &[(
        "more.ron",
        "(extends: \"a:day\", weathers: {\"a:wet\": (clear: 0.2), \"b:ash\": (clear: 0.1)})",
    )];
    let looks = load(&[("a", &[], game), ("b", &["a"], more)]).unwrap();
    let clear: Vec<_> = (looks["a:day"].weathers.iter())
        .map(|(name, look)| (name.as_str(), look.change.clear))
        .collect();
    assert_eq!(clear, [("a:wet", Some(0.2)), ("b:ash", Some(0.1))]);
}

#[test]
fn a_part_comes_in_its_time() {
    let comes = Comes(0.5, 1.0);
    let seen = [-1.0, 0.5, 0.75, 1.0, 9.0].map(|share| comes.at(share));
    assert_eq!(seen, [0.0, 0.0, 0.5, 1.0, 1.0]);
}

/// An add-on gives a biome its sky, or gives another to one the game changes, and touches nothing else.
#[test]
fn another_pack_changes_a_biome() {
    let game: &[(&str, &str)] = &[(
        "day.ron",
        "(biomes: {\"b:one\": (light: (times: 0.5)), \"b:two\": (light: (times: 0.6))})",
    )];
    let more: &[(&str, &str)] = &[(
        "more.ron",
        "(extends: \"a:day\", biomes: {\"b:two\": (light: (times: 0.7)), \"b:three\": ()})",
    )];
    let looks = load(&[("a", &[], game), ("b", &["a"], more)]).unwrap();
    let times: Vec<_> = (looks["a:day"].biomes.iter())
        .map(|(name, change)| (name.as_str(), change.light.map(|light| light.times)))
        .collect();
    assert_eq!(
        times,
        [
            ("b:one", Some(0.5)),
            ("b:three", None),
            ("b:two", Some(0.7))
        ]
    );
    // Two that do not know each other.
    let errors = load(&[("a", &[], game), ("b", &["a"], more), ("c", &["a"], more)]).unwrap_err();
    assert!(errors.iter().all(|error| error.contains("already said")));
    assert_eq!(errors.len(), 2, "{errors:?}");
}

/// An add-on hangs a disc of its own beside the game's; a second that leads, or that has phases, is
/// told with both places.
#[test]
fn another_pack_adds_a_disc() {
    let game: &[(&str, &str)] = &[(
        "day.ron",
        "(discs: {\"one\": (texture: \"one\", leads: true, phases: 2)})",
    )];
    let with = |fields: &str| {
        let more = format!("(extends: \"a:day\", discs: {{\"two\": (texture: \"two\"{fields})}})");
        load(&[("a", &[], game), ("b", &["a"], &[("more.ron", &more)])])
    };
    let looks = with("").unwrap();
    let images: Vec<_> = looks["a:day"].images().collect();
    assert_eq!(images, [("a:one", 2), ("b:two", 1)]);
    for (fields, says) in [(", leads: true", "leads"), (", phases: 3", "has phases")] {
        let errors = with(fields).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains(says) && errors[0].contains("a/assets/skies/day.ron"));
        assert!(errors[0].contains("b/assets/skies/more.ron"));
    }
}

#[test]
fn an_image_is_squares_side_by_side() {
    assert_eq!(image_problem(16, 16, 1), None);
    assert_eq!(image_problem(256 * 8, 256, 8), None);
    for (width, height, squares) in [(16, 32, 1), (16, 16, 2), (257, 257, 1), (0, 0, 1)] {
        let problem = image_problem(width, height, squares);
        assert!(problem.is_some(), "{width} x {height}");
    }
}
