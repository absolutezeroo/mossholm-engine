//! What a file of `projectiles/` says, what clients are told of it, and every wrong one with its file; the `drawn`,
//! `throws` and `projectile` of items with it.

use super::*;
use crate::blocks::{LoadedPacks, PackSource, load_packs};
use crate::items::Drawn;
use crate::pack_rules::{PackRules, settle};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

const MANIFEST: &str = r#"(id: "mymod", version: "0.1.0", api_version: 1, depends: [(id: "mossholm", version: "^0.1")])"#;
const LIFE: (&str, &str) = ("life.ron", "(max: 20)");
const DART: &str = r##"(
    gravity: 80, size: 0.25, lasts_s: 5, through: ["#mymod:thin"],
    strikes: (harm: "mymod:blow", amount: 6, push: 3),
    on_block: stays, on_body: goes_through(2),
    at_block: (sound: "mymod:thud"),
    at_body: (gives: [(status: "mymod:slow", lasts_s: 2)]),
)"##;
const SLING: &str = r##"(
    durability: (max: 120, costs: (throw: 2)),
    drawn: (full_s: 1, gives: ["mymod:aiming"]),
    throws: (takes: "#mymod:darts", speed: 40, spread: 1),
)"##;
const TAKEN: &str = r#"(projectile: "mymod:dart", tags: ["mymod:darts"])"#;

type Files<'a> = &'a [(&'a str, &'a str)];

/// The pack `mymod` with two blocks, one of them in the tag `mymod:thin`, and these files.
fn load(projectiles: Files<'_>, items: Files<'_>) -> Result<LoadedPacks, crate::LoadError> {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    };
    let pack = PackSource {
        dir: "content/mymod",
        manifest: MANIFEST,
        block_files: &[
            ("floor.ron", "(color: (1, 1, 1))"),
            ("reed.ron", r#"(color: (1, 1, 1), tags: ["mymod:thin"])"#),
        ],
        tag_files: &[("thin.ron", "()")],
        item_files: items,
        item_change_files: &[],
        projectile_files: projectiles,
        gauge_files: &[LIFE],
        ..engine
    };
    load_packs(&[engine, pack])
}

/// The same with what `settle` reads: a harm, two statuses and the tag of the darts.
fn settled(projectiles: Files<'_>, items: Files<'_>) -> Result<LoadedPacks, String> {
    let mut loaded = load(projectiles, items).map_err(|error| error.to_string())?;
    let rules = PackRules::read("mymod", "content/mymod", |folder| {
        let files: Files<'_> = match folder {
            "rules/harms" => &[("blow.ron", r#"(takes_from: "mymod:life")"#)],
            "rules/statuses" => &[("aiming.ron", "()"), ("slow.ron", "(lasts_s: 1)")],
            "tags/items" => &[("darts.ron", "()")],
            _ => &[],
        };
        let owned = files
            .iter()
            .map(|&(name, text)| (name.to_owned(), text.to_owned()));
        Ok::<_, ()>(owned.collect())
    });
    settle(&mut loaded, &[rules.unwrap()]).map_err(|error| error.error.to_string())?;
    Ok(loaded)
}

#[test]
fn the_way_is_told_and_what_it_does_is_kept() {
    let loaded = settled(
        &[("dart.ron", DART)],
        &[("sling.ron", SLING), ("dart.ron", TAKEN)],
    )
    .unwrap();
    let flight = Flight {
        gravity: 80,
        drag: 1,
        size: 1024,
        lasts_ms: 5000,
        bounces: None,
        through: vec!["mymod:reed".to_owned()],
        shows: None,
    };
    let flights = loaded.items.flights();
    assert_eq!(flights.number("mymod:dart"), Some(0));
    assert_eq!(flights.get(0), Some(("mymod:dart", &flight)));
    let id = |name: &str| loaded.items.id_of(name).unwrap();
    let get = |name: &str| loaded.items.get(id(name)).unwrap();
    assert_eq!(get("mymod:dart").projectile, Some(0));
    let sling = get("mymod:sling");
    let drawn = Drawn {
        least_ms: 200,
        full_ms: 1000,
    };
    assert_eq!(sling.drawn, Some(drawn));
    let throws = sling.throws.as_ref().unwrap();
    assert_eq!((throws.speed, throws.itself()), (40_000, false));
    assert!(throws.takes(id("mymod:dart")) && !throws.takes(id("mymod:sling")));
    assert_eq!(sling.durability.as_ref().unwrap().costs.throw, 2);

    let rules = loaded.rules.projectiles.get("mymod:dart").unwrap();
    assert!(rules.leaves_it());
    assert_eq!(rules.on_body, OnBody::GoesThrough(2));
    assert_eq!(rules.strikes.as_ref().unwrap().amount, 6000);
    let reed = loaded.registry.id_of("mymod:reed").unwrap();
    let floor = loaded.registry.id_of("mymod:floor").unwrap();
    assert!(flight.goes_through(&loaded.registry, reed));
    assert!(!flight.goes_through(&loaded.registry, floor));

    let built = crate::snapshot::build_snapshot(
        &loaded.registry,
        &loaded.items,
        &loaded.bodies,
        &loaded.screens,
        &loaded.skies,
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
    .unwrap();
    let read = crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed);
    let read = read.unwrap();
    assert_eq!(read.items().flights(), loaded.items.flights());
    let sent = read.items().get(id("mymod:sling")).unwrap();
    assert_eq!((sent.drawn, &sent.throws), (sling.drawn, &sling.throws));
}

#[test]
fn what_bounces_and_what_is_gone_everywhere() {
    let one = |text: &str| {
        let loaded = load(&[("ball.ron", text)], &[]).unwrap();
        let bounces = loaded.items.flights().get(0).unwrap().1.bounces;
        let leaves = loaded
            .rules
            .projectiles
            .get("mymod:ball")
            .unwrap()
            .leaves_it();
        (bounces, leaves)
    };
    let thrice = Bounces {
        percent: 60,
        times: 3,
    };
    assert_eq!(one("()"), (None, false));
    assert_eq!(one("(on_body: falls)"), (None, true));
    assert_eq!(
        one("(on_block: bounces(percent: 60, times: 3))"),
        (Some(thrice), true)
    );
}

#[test]
fn power_grows_from_the_least_to_the_full_time() {
    let drawn = Drawn {
        least_ms: 200,
        full_ms: 1000,
    };
    let powers = [0, 199, 200, 600, 999, 1000, u32::MAX].map(|after| drawn.power(after));
    let expected = [
        None,
        None,
        Some(1),
        Some(50),
        Some(99),
        Some(100),
        Some(100),
    ];
    assert_eq!(powers, expected);
    // As long to do anything as to do all.
    let one = Drawn {
        least_ms: 500,
        full_ms: 500,
    };
    assert_eq!([499, 500].map(|after| one.power(after)), [None, Some(100)]);
}

#[test]
fn a_wrong_projectile_is_told_with_its_file() {
    let wrong = [
        ("(gravity: 301)", "`gravity` is from 0 to 300"),
        ("(drag: 51)", "`drag` is from 0 to 50"),
        ("(size: 2)", "`size` is from 0.05 to 1"),
        ("(lasts_s: 61)", "`lasts_s` is from 0.1 to 60"),
        ("(lasts_s: -1)", "`lasts_s` is from 0.1 to 60"),
        (
            "(on_block: bounces(percent: 0, times: 1))",
            "`bounces` keeps 1 to 100 percent",
        ),
        (
            "(on_body: goes_through(17))",
            "it goes through 1 to 16 bodies",
        ),
        (r#"(through: ["mymod:gone"])"#, "`mymod:gone` is no block"),
        (
            r#"(strikes: (harm: "other:blow", amount: 1))"#,
            "does not depend on `other`",
        ),
        (
            r#"(strikes: (harm: "mymod:blow", amount: 0))"#,
            "`amount` is above 0",
        ),
        (
            r#"(at_block: (gives: [(status: "mymod:slow")]))"#,
            "`at_block` strikes nobody",
        ),
        ("(at_body: (around: (within: 9)))", "`within` is above 0"),
        ("(speed: 3)", "speed"),
    ];
    for (text, expected) in wrong {
        let error = load(&[("dart.ron", text)], &[]).unwrap_err().to_string();
        assert!(error.contains(expected), "{text}: {error}");
        let file = "content/mymod/projectiles/dart.ron";
        assert!(error.contains(file), "{text}: {error}");
    }
}

#[test]
fn a_wrong_throw_is_told_with_its_item() {
    let wrong = [
        ("(throws: (speed: 20))", "has no `projectile` to fly as"),
        (
            r#"(projectile: "mymod:gone")"#,
            "no loaded pack has the projectile `mymod:gone`",
        ),
        (
            r#"(projectile: "mymod:dart", throws: (speed: 101))"#,
            "`speed` is from 1 to 100",
        ),
        (
            r#"(projectile: "mymod:dart", throws: (speed: 1, spread: 46))"#,
            "`spread` is from 0 to 45",
        ),
        ("(drawn: (full_s: 0.1))", "no less than `least_s`"),
        (
            r#"(drawn: (full_s: 1), places: "mymod:floor")"#,
            "one use for one item",
        ),
        (
            "(drawn: (full_s: 1), consumed: (takes_s: 1))",
            "one use for one item",
        ),
        (
            "(durability: (max: 9, costs: (throw: 2)))",
            "`throw` is the cost of what `throws` or is `drawn`",
        ),
        (
            "(durability: (max: 9, costs: (guard: 2)))",
            "`guard` is the cost of what is `drawn`",
        ),
    ];
    for (text, expected) in wrong {
        let error = load(&[("dart.ron", "()")], &[("sling.ron", text)]);
        let error = error.unwrap_err().to_string();
        assert!(error.contains(expected), "{text}: {error}");
    }
}

/// What is only drawn, a shield, is let go of too, for as many uses as it says.
#[test]
fn what_is_only_drawn_says_what_letting_go_costs() {
    let shield = "(durability: (max: 9, costs: (guard: 1, throw: 0)), drawn: (full_s: 1))";
    let loaded = load(&[], &[("shield.ron", shield)]).unwrap();
    let id = loaded.items.id_of("mymod:shield").unwrap();
    let costs = &loaded
        .items
        .get(id)
        .unwrap()
        .durability
        .as_ref()
        .unwrap()
        .costs;
    assert_eq!((costs.guard, costs.throw), (1, 0));
}

#[test]
fn what_is_taken_flies_and_what_is_named_is_there() {
    let none = settled(&[("dart.ron", DART)], &[("sling.ron", SLING)]);
    assert!(none.unwrap_err().contains("no item is in `#mymod:darts`"));
    let still = r#"(tags: ["mymod:darts"])"#;
    let still = settled(
        &[("dart.ron", DART)],
        &[("sling.ron", SLING), ("dart.ron", still)],
    );
    assert!(
        still
            .unwrap_err()
            .contains("`mymod:dart` has no `projectile`")
    );
    let named = [
        (
            r#"(strikes: (harm: "mymod:cut", amount: 1))"#,
            "no loaded pack has the harm `mymod:cut`",
        ),
        (
            r#"(at_block: (around: (within: 2, gives: [(status: "mymod:cold")])))"#,
            "no loaded pack has the status `mymod:cold`",
        ),
        (
            r#"(shows: "mymod:spark")"#,
            "no loaded pack has the item `mymod:spark`",
        ),
    ];
    for (text, expected) in named {
        let error = settled(&[("dart.ron", text)], &[]).unwrap_err();
        assert!(error.contains(expected), "{text}: {error}");
    }
}
