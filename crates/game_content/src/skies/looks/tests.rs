//! What skies look like: the shipped one, the hours around midnight, one refusal a rule, and what
//! another pack may add.

use std::collections::BTreeMap;

use proptest::prelude::*;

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
