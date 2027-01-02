//! The rules of skies: what the shipped one says, one refusal a rule, what two packs may do to the
//! same sky, and what no file of ours may have written.

use super::*;
use crate::pack_rules::unknown_sky_biomes;
use crate::{ContentError, LoadError, pack::PackManifest};

fn manifest(id: &str, needs: &[&str], sky: Option<&str>) -> PackManifest {
    PackManifest {
        id: id.to_owned(),
        version: semver::Version::new(0, 1, 0),
        depends: needs
            .iter()
            .map(|id| crate::pack::Dependency {
                id: (*id).to_owned(),
                version: semver::VersionReq::STAR,
            })
            .collect(),
        game: sky.is_some(),
        world_sky: sky.map(str::to_owned),
        ..test_manifest()
    }
}

/// The fields a test does not read.
fn test_manifest() -> PackManifest {
    ron::from_str("(id: \"test\", version: \"0.1.0\", api_version: 1)").unwrap()
}

type Files<'a> = &'a [(&'a str, &'a str)];

/// The skies of `(pack, what it needs, its `world_sky`, its files)`.
fn load(packs: &[(&str, &[&str], Option<&str>, Files<'_>)]) -> Result<PackSkies, Vec<String>> {
    load_all(packs).map(|loaded| loaded.skies)
}

/// The same, with the light of the worlds' sky.
fn load_all(
    packs: &[(&str, &[&str], Option<&str>, Files<'_>)],
) -> Result<LoadedSkies, Vec<String>> {
    let manifests: Vec<PackManifest> = packs
        .iter()
        .map(|(id, needs, sky, _)| manifest(id, needs, *sky))
        .collect();
    let sources: Vec<SkyPack<'_, &str>> = packs
        .iter()
        .zip(&manifests)
        .map(|((id, _, _, files), manifest)| SkyPack {
            dir: id,
            manifest,
            files,
        })
        .collect();
    load_skies(&sources).map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ContentError::to_string).collect(),
        other => vec![other.to_string()],
    })
}

fn one(file: &str) -> Result<PackSkies, Vec<String>> {
    load(&[("a", &[], Some("day"), &[("day.ron", file)])])
}

const WEATHERS: &str = r#"first_weather: "a:clear", weathers: {
    "a:clear": (lasts_s: (60, 60), after: {"a:wet": 1}),
    "a:wet": (lasts_s: (60, 90), comes_s: 30, precipitation: 0.5, after: {"a:clear": 3}),
}"#;

#[test]
fn the_shipped_day_lasts_half_an_hour_with_nine_minutes_of_night() {
    let shipped = crate::test_support::shipped().skies;
    let (name, rules) = shipped.world().unwrap();
    assert_eq!(name, "mossholm_survival:day");
    let night = rules
        .parts
        .iter()
        .find(|part| part.name == "night")
        .unwrap();
    assert_eq!(night.lasts_s, 540);
    assert_eq!(
        rules.parts.iter().map(|part| part.lasts_s).sum::<u32>(),
        1800
    );
    assert_eq!(rules.starts_at, 7_500);
    assert_eq!(rules.problem(), None);
    let first = usize::from(rules.first_weather.unwrap());
    assert_eq!(rules.weathers[first].0, "mossholm_survival:clear");
}

#[test]
fn a_sky_reads_its_files_values() {
    let file = format!(
        r#"(
            day: (parts: [(name: "light", from: 6.0, lasts_s: 100), (name: "dark", from: 18.25, lasts_s: 50)],
                cycle_days: 4),
            biomes: {{"b:high": (cold_above: 180), "b:cold": (precipitation: cold), "b:any": ()}},
            {WEATHERS},
        )"#
    );
    let skies = one(&file).unwrap();
    let (name, rules) = skies.world().unwrap();
    assert_eq!(name, "a:day");
    assert_eq!(rules.parts[1].from, 18_250);
    // Left out: the first part's hour.
    assert_eq!((rules.starts_at, rules.cycle_days), (6_000, 4));
    // By name, whatever the file's order.
    let biomes: Vec<&str> = rules.biomes.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(biomes, ["b:any", "b:cold", "b:high"]);
    assert_eq!(rules.biomes[2].1.cold_above, Some(180));
    assert_eq!(rules.first_weather, Some(0));
    let (_, wet) = &rules.weathers[1];
    assert_eq!((wet.precipitation, &wet.after), (500, &vec![(0, 3)]));
    assert_eq!(rules.successors(0), [(1, 3)]);
}

/// A sky that says nothing is one: noon for ever, no weather. And no sky at all is no error.
#[test]
fn an_empty_sky_is_noon_for_ever() {
    let skies = one("()").unwrap();
    assert_eq!(skies.world().unwrap().1, &SkyRules::default());
    assert_eq!(SkyRules::default().starts_at, 12_000);
    let none = load(&[("a", &[], None, &[])]).unwrap();
    assert_eq!(none, PackSkies::default());
    assert_eq!(none.world(), None);
}

/// The light of the worlds' sky, beside its rules: another pack may say it whole, and no client is told.
#[test]
fn the_light_that_falls_is_read_for_the_server() {
    let light = |file: &str, more: &str| {
        let (game, add_on): (Files<'_>, Files<'_>) = (
            &[("day.ron", file), ("other.ron", "(daylight: (night: 1))")],
            &[("more.ron", more)],
        );
        let loaded = load_all(&[("a", &[], Some("day"), game), ("c", &["a"], None, add_on)]);
        let loaded = loaded.unwrap();
        assert_eq!(loaded.skies.world().unwrap().1, &SkyRules::default());
        loaded.daylight
    };
    let nothing = r#"(extends: "a:day")"#;
    assert_eq!(light("()", nothing), Daylight::DEFAULT);
    assert_eq!(light("(daylight: ())", nothing), Daylight::DEFAULT);
    let bright = Daylight {
        night: 8,
        dawn: (3_500, 5_000),
        ..Daylight::DEFAULT
    };
    let says = "(daylight: (night: 8, dawn: (3.5, 5)))";
    assert_eq!(light(says, nothing), bright);
    // Replaced whole.
    let again = r#"(extends: "a:day", daylight: (night: 0))"#;
    let dark = Daylight {
        night: 0,
        ..Daylight::DEFAULT
    };
    assert_eq!(light(says, again), dark);
    assert_eq!(load_all(&[]).unwrap().daylight, Daylight::DEFAULT);
}

/// A sky that no pack gives worlds is loaded all the same, so that what is wrong with it is said.
#[test]
fn a_sky_that_no_pack_names_is_checked() {
    let files: Files<'_> = &[("day.ron", "()"), ("other.ron", "()")];
    let skies = load(&[("a", &[], Some("day"), files)]).unwrap();
    assert_eq!(skies.iter().len(), 2);
    let files: Files<'_> = &[
        ("day.ron", "()"),
        ("other.ron", "(first_weather: \"a:none\")"),
    ];
    let errors = load(&[("a", &[], Some("day"), files)]).unwrap_err();
    assert!(errors[0].contains("other.ron"), "{errors:?}");
}

#[test]
fn every_rule_refuses_what_breaks_it() {
    let day = |parts: &str| format!("(day: (parts: [{parts}]))");
    let part = |rest: &str| day(&format!("(name: \"p\", from: 0.0, lasts_s: 60), {rest}"));
    let weather = |rest: &str| {
        format!("(first_weather: \"a:w\", weathers: {{\"a:w\": (lasts_s: (60, 90), {rest})}})")
    };
    let long = "x".repeat(33);
    let parts: String = (0..9)
        .map(|n| format!("(name: \"p{n}\", from: {n}.0, lasts_s: 60),"))
        .collect();
    let cases = [
        (day(""), "expected a part"),
        (day(&parts), "9 parts, at most 8"),
        (
            part("(name: \"p\", from: 2.0, lasts_s: 60)"),
            "already a part",
        ),
        (
            part("(name: \"q\", from: 0.0, lasts_s: 60)"),
            "a later hour",
        ),
        (
            part("(name: \"Q\", from: 2.0, lasts_s: 60)"),
            "characters of",
        ),
        (
            part(&format!("(name: \"{long}\", from: 2.0, lasts_s: 60)")),
            "characters of",
        ),
        (
            part("(name: \"q\", from: 24.0, lasts_s: 60)"),
            "expected an hour",
        ),
        (
            part("(name: \"q\", from: -1.0, lasts_s: 60)"),
            "expected an hour",
        ),
        (
            part("(name: \"q\", from: NaN, lasts_s: 60)"),
            "expected an hour",
        ),
        (
            part("(name: \"q\", from: 1e300, lasts_s: 60)"),
            "expected an hour",
        ),
        (
            part("(name: \"q\", from: 2.0, lasts_s: 0)"),
            "expected 1 to 86400",
        ),
        (
            part("(name: \"q\", from: 2.0, lasts_s: 86401)"),
            "expected 1 to 86400",
        ),
        (
            day("(name: \"p\", from: 0.0, lasts_s: 59)"),
            "a day of 59 s",
        ),
        (
            "(day: (parts: [(name: \"p\", from: 0.0, lasts_s: 60)], starts_at: 24.0))".to_owned(),
            "day.starts_at: expected an hour",
        ),
        (
            "(day: (parts: [(name: \"p\", from: 0.0, lasts_s: 60)], cycle_days: 0))".to_owned(),
            "day.cycle_days: expected 1 to 64",
        ),
        (
            "(biomes: {\"high\": ()})".to_owned(),
            "expected `namespace:name`",
        ),
        (
            "(biomes: {\"b:h\": (cold_above: 513)})".to_owned(),
            "expected -512 to 512",
        ),
        (
            "(biomes: {\"b:h\": (precipitation: nothing, cold_above: 9)})".to_owned(),
            "where `warm` falls",
        ),
        (
            "(biomes: {\"b:h\": (), \"b:h\": ()})".to_owned(),
            "written twice",
        ),
        (
            "(first_weather: \"a:none\")".to_owned(),
            "no weather `a:none`",
        ),
        (
            "(weathers: {\"a:w\": (lasts_s: (60, 90))})".to_owned(),
            "needs a `first_weather`",
        ),
        (
            "(first_weather: \"a:w\", weathers: {\"a:w\": (lasts_s: (59, 90), comes_s: 9)})"
                .to_owned(),
            "the least then the most",
        ),
        (
            "(first_weather: \"a:w\", weathers: {\"a:w\": (lasts_s: (90, 60), comes_s: 9)})"
                .to_owned(),
            "the least then the most",
        ),
        (weather("comes_s: 61"), "no more than it lasts"),
        (weather("comes_s: 0"), "expected 1 to 600"),
        (weather("precipitation: 1.1"), "past 1"),
        (weather("precipitation: -0.1"), "past 1"),
        (weather("after: {\"a:w\": 0}"), "a weight of 0"),
        (weather("after: {\"a:none\": 1}"), "no weather `a:none`"),
        (
            "(first_weather: \"a:w\", weathers: {\"a:w\": (lasts_s: (60, 90)), \
              \"a:x\": (lasts_s: (60, 90))})"
                .to_owned(),
            "`a:x` never comes",
        ),
        ("(night: 3)".to_owned(), "night"),
        ("(daylight: (night: 16))".to_owned(), "a `night` past 15"),
        (
            "(daylight: (dawn: (5, 5)))".to_owned(),
            "each after the one before it",
        ),
        (
            "(daylight: (dawn: (5, 18)))".to_owned(),
            "each after the one before it",
        ),
        (
            "(daylight: (dusk: (17, 24.001)))".to_owned(),
            "each after the one before it",
        ),
        (
            "(daylight: (dusk: (NaN, 20)))".to_owned(),
            "each after the one before it",
        ),
        (" ".repeat(MAX_SKY_FILE_BYTES + 1), "bytes, at most"),
    ];
    for (file, expected) in cases {
        let errors = one(&file).unwrap_err();
        assert!(
            errors.iter().any(|error| error.contains(expected)),
            "{expected}: {errors:?}"
        );
        assert!(
            errors
                .iter()
                .all(|error| error.contains("a/world/skies/day.ron")),
            "{errors:?}"
        );
    }
    let missing = load(&[("a", &[], Some("day"), &[])]).unwrap_err();
    assert!(
        missing[0].contains("the pack has no sky `world/skies/day.ron`"),
        "{missing:?}"
    );
    let badly_named = load(&[("a", &[], None, &[("Day.ron", "()")])]).unwrap_err();
    assert_eq!(badly_named.len(), 1);
}

/// What an add-on needs to do without a word in the game's files: a weather, a biome, the day.
#[test]
fn an_add_on_adds_to_a_sky_and_replaces_whole_entries() {
    let base = format!("(biomes: {{\"b:one\": (cold_above: 9)}}, {WEATHERS})");
    let add_on = r#"(
        extends: "a:day",
        day: (parts: [(name: "all", from: 3.0, lasts_s: 60)]),
        biomes: {"b:one": (), "b:two": (precipitation: nothing)},
        weathers: {"c:fog": (lasts_s: (60, 60), after: {"a:clear": 2, "a:wet": 1})},
    )"#;
    let (game, more): (Files<'_>, Files<'_>) = (&[("day.ron", &base)], &[("more.ron", add_on)]);
    let skies = load(&[("a", &[], Some("day"), game), ("c", &["a"], None, more)]).unwrap();
    assert_eq!(skies.iter().len(), 1, "an addition is no sky");
    let (_, rules) = skies.world().unwrap();
    assert_eq!(rules.parts[0].name, "all");
    // Replaced whole: nothing of the entry before stays.
    assert_eq!(rules.biomes[0], ("b:one".to_owned(), BiomeSky::default()));
    assert_eq!(rules.biomes.len(), 2);
    let names: Vec<&str> = rules
        .weathers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(names, ["a:clear", "a:wet", "c:fog"]);
    assert_eq!(rules.successors(0), [(1, 3), (2, 2)]);
    // No file says what follows the new one: the first weather.
    assert_eq!(rules.successors(2), [(0, 1)]);
    // The order the packs are given in changes nothing.
    let other = load(&[("c", &["a"], None, more), ("a", &[], Some("day"), game)]).unwrap();
    assert_eq!(other, skies);
}

#[test]
fn two_packs_that_do_not_know_each_other_cannot_say_the_same_thing() {
    let game: Files<'_> = &[("day.ron", "()")];
    let more: Files<'_> = &[("more.ron", "(extends: \"a:day\", biomes: {\"b:one\": ()})")];
    let errors = load(&[
        ("a", &[], Some("day"), game),
        ("c", &["a"], None, more),
        ("d", &["a"], None, more),
    ])
    .unwrap_err();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("d/world/skies/more.ron"), "{errors:?}");
    assert!(
        errors[0].contains("only a pack that depends on `c`"),
        "{errors:?}"
    );
    // One built on the other replaces it.
    let known = load(&[
        ("a", &[], Some("day"), game),
        ("c", &["a"], None, more),
        ("d", &["c"], None, more),
    ]);
    // `d` needs `a` through `c`.
    assert!(known.is_ok(), "{known:?}");
    // Two files of one pack: neither wins.
    let twice: Files<'_> = &[more[0], ("again.ron", more[0].1)];
    let errors = load(&[("a", &[], Some("day"), game), ("c", &["a"], None, twice)]).unwrap_err();
    assert!(
        errors[0].contains("already said by c/world/skies/"),
        "{errors:?}"
    );
}

#[test]
fn an_addition_names_a_sky_its_pack_depends_on() {
    let game: Files<'_> = &[("day.ron", "()"), ("more.ron", "(extends: \"a:day\")")];
    let refused = |extends: &str, needs: &[&str]| {
        let file = format!("(extends: \"{extends}\")");
        let packs: [(&str, &[&str], Option<&str>, Files<'_>); 2] = [
            ("a", &[], Some("day"), game),
            ("c", needs, None, &[("more.ron", &file)]),
        ];
        load(&packs).unwrap_err().remove(0)
    };
    assert!(refused("a:day", &[]).contains("does not depend on `a`"));
    assert!(refused("a:night", &["a"]).contains("no loaded pack has this sky"));
    assert!(refused("a:more", &["a"]).contains("name that sky"));
    assert!(refused("day", &["a"]).contains("expected the name of a sky"));
    // A sky that cannot be read is told once, not by everything that adds to it.
    let broken: Files<'_> = &[("day.ron", "(oops)")];
    let more: Files<'_> = &[("more.ron", "(extends: \"a:day\")")];
    let errors = load(&[("a", &[], Some("day"), broken), ("c", &["a"], None, more)]).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
}

/// A biome the land does not have; one that a pack took out of it is no error.
#[test]
fn a_sky_names_biomes_of_the_land() {
    let land = |names: &[&str]| {
        let shipped = crate::worldgen::load_worldgen(
            include_str!("../../../../content/mossholm_survival/world/worldgen.ron"),
            &crate::test_support::shipped_registry(),
        );
        let mut land = shipped.unwrap();
        land.biomes.truncate(names.len());
        for (biome, name) in land.biomes.iter_mut().zip(names) {
            biome.name = (*name).to_owned();
        }
        land
    };
    let skies = one("(biomes: {\"b:one\": (), \"b:two\": ()})").unwrap();
    let (base, merged) = (land(&["b:one", "b:two"]), land(&["b:one"]));
    assert!(unknown_sky_biomes(&skies, &[&merged, &base]).is_empty());
    let errors = unknown_sky_biomes(&skies, &[&merged]);
    assert_eq!(errors.len(), 1);
    assert!(errors[0].to_string().contains("`b:two`"));
}

/// What a server that may be hostile could put together, which no loader of ours would.
#[test]
fn rules_that_no_file_gives_are_refused() {
    let file = format!("(biomes: {{\"b:one\": (), \"b:two\": ()}}, {WEATHERS})");
    let good = one(&file).unwrap().world().unwrap().1.clone();
    assert_eq!(good.problem(), None);
    let breaks: [fn(&mut SkyRules); 9] = [
        |sky| sky.biomes.swap(0, 1),
        |sky| sky.biomes[1] = sky.biomes[0].clone(),
        |sky| sky.weathers[0].1.after = vec![(9, 1)],
        |sky| sky.weathers[0].1.after = vec![(1, 1), (1, 1)],
        |sky| sky.first_weather = Some(2),
        |sky| sky.first_weather = None,
        |sky| sky.weathers.clear(),
        |sky| sky.starts_at = 24_000,
        |sky| sky.biomes = vec![("b:one".to_owned(), BiomeSky::default()); MAX_SKY_BIOMES + 1],
    ];
    for (index, change) in breaks.iter().enumerate() {
        let mut bad = good.clone();
        change(&mut bad);
        assert!(bad.problem().is_some(), "change {index}");
        let skies = vec![("a:day".to_owned(), bad)];
        assert!(PackSkies::new(skies, None).is_err(), "change {index}");
    }
    let named = |names: &[&str], world| {
        let skies = names.iter().map(|name| ((*name).to_owned(), good.clone()));
        PackSkies::new(skies.collect(), world)
    };
    let two = named(&["a:a", "a:b"], Some(1)).unwrap();
    assert_eq!(two.place_of("a:a"), Some(0));
    assert_eq!(two.place_of("a:b"), two.world_index());
    assert_eq!(two.at(1), two.world());
    assert_eq!((two.place_of("a:c"), two.at(2)), (None, None));
    assert_eq!(named(&["a:a"], Some(1)), Err(PackSkiesError::World(1)));
    assert!(named(&["a:b", "a:a"], None).is_err());
    assert!(named(&["a:a", "a:a"], None).is_err());
    assert!(named(&["A"], None).is_err());
    let names: Vec<String> = (0..=MAX_SKIES).map(|n| format!("a:s{n:03}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(named(&names, None), Err(PackSkiesError::TooMany(65)));
}
