//! Creatures: what a file becomes, and every way one is refused.

use super::*;
use crate::LoadError;
use crate::blocks::{PackSource, load_packs};
use crate::pack::parse_manifest;
use crate::pack_rules::{HarmSource, ItemTagSource, load_harms, load_item_tags};
use crate::realms::PackRealms;
use crate::test_support::{
    ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_CREATURE_FILES, GAME_CREATURE_TAG_FILES,
    GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, GAME_PACK_ID, GAME_SPAWN_FILES, shipped,
    shipped_item_tags,
};
use crate::worldgen::load_worldgen;

mod born;
mod changes;
mod eaten;
mod raised;

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../content/mossholm_survival/world/worldgen.ron");

const MANIFEST: &str = r#"(id: "mymod", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;

fn load(files: &[(&str, &str)]) -> Result<PackCreatures, String> {
    load_with(files, &[])
}

fn load_with(files: &[(&str, &str)], spawns: &[(&str, &str)]) -> Result<PackCreatures, String> {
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
            (
                "clover.ron",
                r#"(color: (1, 9, 1), tags: ["mymod:pasture"])"#,
            ),
            ("hay.ron", r#"(color: (9, 9, 1), tags: ["mymod:pasture"])"#),
        ],
        tag_files: &[("pasture.ron", "()")],
        item_files: &[
            ("root.ron", r#"(tags: ["mymod:fodder"])"#),
            ("leaf.ron", r#"(tags: ["mymod:fodder"])"#),
            ("comb.ron", "()"),
        ],
        body_files: &[
            ("walker.ron", "()"),
            ("stayer.ron", "(can: (fly: false))"),
            ("sinker.ron", "(can: (swim: false))"),
            ("clinger.ron", "(can: (cling: true))"),
        ],
        ..engine
    };
    let loaded = load_packs(&[engine, pack]).expect("the packs load");
    let manifest = parse_manifest(MANIFEST).unwrap();
    let source = CreatureSource {
        dir: "content/mymod",
        manifest: &manifest,
        files,
        changes: &[],
        tags: &[
            ("hunters.ron", r#"(description: "They eat others.")"#),
            ("nobody.ron", "()"),
        ],
        spawns,
    };
    let items = ItemTagSource {
        dir: "content/mymod",
        manifest: &manifest,
        files: &[("fodder.ron", "()")],
    };
    let items = load_item_tags(&[items], &loaded).expect("the tags load");
    load_creatures(&[source], &loaded, &items).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

#[test]
fn a_file_is_a_creature_with_its_body_and_its_deeds() {
    let creatures = load(&[
        (
            "grazer.ron",
            r#"(body: "walker", does: [
                (name: "wait", do: stand(s: 3), weight: 2.5),
                (name: "roam", do: wander(within: 8, pace: run), rank: 1, again_s: (2, 5)),
                (name: "look", do: look_around(s: (1, 2))),
            ])"#,
        ),
        ("statue.ron", r#"(body: "mymod:walker")"#),
    ])
    .unwrap();
    assert_eq!(creatures.iter().len(), 2);
    let grazer = creatures.get("mymod:grazer").unwrap();
    assert_eq!(grazer.body, "mymod:walker");
    let [wait, roam, look] = &grazer.does[..] else {
        panic!("{grazer:?}");
    };
    let s = Between::one(3.0);
    assert_eq!(wait.step, Step::Stand { s });
    assert_eq!((wait.rank, wait.weight, wait.again_s), (0, 2.5, None));
    let within = 8.0;
    let pace = Pace::Run;
    assert_eq!(roam.step, Step::Wander { within, pace });
    assert_eq!(roam.again_s, Some(Between::new(2.0, 5.0)));
    assert_eq!((roam.rank, roam.weight), (1, 1.0));
    let s = Between::new(1.0, 2.0);
    assert_eq!(look.step, Step::LookAround { s });
    let statue = creatures.get("mymod:statue").unwrap();
    assert_eq!((&statue.does[..], statue.senses), (&[][..], None));
    assert_eq!(creatures.get("grazer"), None);
}

/// The gauge a harm takes from kills it, it knows who harmed it, and what it gives is held against the tables.
#[test]
fn a_creature_dies_and_gives_as_its_file_says() {
    let creatures = load(&[(
        "grazer.ron",
        r#"(
            body: "walker",
            gauges: {"life": (max: 8, at_min: die)},
            senses: (hears: 1),
            does: [(name: "bolt", when: harmed_within(5), while: knows(who: striker), do: flee(from: striker, to: 20))],
            gives: "carcass",
            resists_push: 40,
        )"#,
    )])
    .unwrap();
    let grazer = creatures.get("mymod:grazer").unwrap();
    assert_eq!(grazer.gives.as_deref(), Some("mymod:carcass"));
    assert_eq!(grazer.resists_push, 40);
    assert_eq!(grazer.does[0].when, Some(CreatureTest::HarmedWithin(5.0)));
    let (_, life) = grazer.gauges.iter().next().unwrap();
    assert_eq!(life.at_min, Some(crate::gauges::AtMin::Die));

    let mut loot = PackLoot::default();
    let [unknown] = &unknown_tables(&creatures, &loot)[..] else {
        panic!("one table is not there");
    };
    let said = unknown.to_string();
    assert!(said.contains("mymod:grazer") && said.contains("mymod:carcass"));
    // Whether there is none or its file is none.
    assert!(said.contains("only changes those of others"), "{said}");
    let table = crate::loot::LootTable {
        entries: Vec::new(),
    };
    loot.tables.insert("mymod:carcass".to_owned(), table);
    assert_eq!(unknown_tables(&creatures, &loot), []);
}

/// Short names, groups of creatures and tags of blocks: what is loaded has none left.
#[test]
fn what_a_file_names_comes_out_whole() {
    let creatures = load(&[
        (
            "grazer.ron",
            r##"(
                body: "walker",
                gauges: {
                    "hunger": (max: 100, start: 60, changes: [
                        (each_s: -0.1, when: gauge(name: "fear", under: 5)),
                    ]),
                    "fear": (max: 100, start: 0, changes: [(each_s: -8)]),
                },
                senses: (sees: (range: 20), hears: 1),
                feels: [(of: one_of(["#hunters", "stalker"]), gauge: "fear", within: 16, each_s: 60)],
                does: [
                    (name: "run", rank: 9, when: gauge(name: "fear", at_least: 50),
                        while: any([gauge(name: "fear", at_least: 15), knows(who: cause("fear"), within: 6)]),
                        do: flee(from: cause("fear"), to: 24)),
                    (name: "eat", by: [low("hunger")], when: hours(from: 6, to: 20),
                        do: go_to(blocks: ["#mymod:pasture"], within: 12),
                        then: [act(name: "graze", s: 2), adds(gauge: "hunger", amount: 12.5)]),
                ],
            )"##,
        ),
        ("stalker.ron", r#"(body: "walker", tags: ["hunters"])"#),
        ("lurker.ron", r#"(body: "walker", tags: ["mymod:hunters"])"#),
    ])
    .unwrap();
    let grazer = creatures.get("mymod:grazer").unwrap();
    let gauges: Vec<&str> = grazer.gauges.iter().map(|(name, _)| name).collect();
    assert_eq!(gauges, ["mymod:fear", "mymod:hunger"]);
    let (_, hunger) = grazer.gauges.iter().last().unwrap();
    let when = hunger.changes[0].when.clone().unwrap();
    assert_eq!(
        when,
        crate::gauges::GaugeTest::Gauge {
            name: "mymod:fear".to_owned(),
            at_least: None,
            under: Some(5000),
        }
    );
    assert_eq!(grazer.senses.unwrap().sees.unwrap().angle, 360.0);
    let hunters = ["mymod:lurker", "mymod:stalker"].map(str::to_owned);
    assert_eq!(grazer.feels[0].of, Who::OneOf(hunters.to_vec()));
    assert_eq!(grazer.feels[0].each_s, 60_000);
    let [flees, eats] = &grazer.does[..] else {
        panic!("{grazer:?}");
    };
    let from = Who::Cause("mymod:fear".to_owned());
    let to = 24.0;
    let pace = Pace::Run;
    assert_eq!(flees.step, Step::Flee { from, to, pace });
    assert!(matches!(&flees.lasts, Some(CreatureTest::Any(tests)) if tests.len() == 2));
    assert_eq!(eats.by, [Worth::Low("mymod:hunger".to_owned())]);
    let Step::GoTo { blocks, .. } = &eats.step else {
        panic!("{eats:?}");
    };
    assert_eq!(blocks[..], ["mymod:clover", "mymod:hay"]);
    assert_eq!(eats.steps().count(), 3);
    assert!(matches!(
        eats.step(2),
        Some(Step::Adds { amount: 12_500, .. })
    ));
    assert_eq!(eats.step(3), None);
}

#[test]
fn what_it_makes_of_the_ground_is_read() {
    let file = with(r##"ways: (never: ["hay"], avoids: ["#pasture"], fluids: wades, drops: 6)"##);
    let creatures = load(&[("a.ron", file.as_str()), ("b.ron", &with(""))]).unwrap();
    let ways = &creatures.get("mymod:a").unwrap().ways;
    assert_eq!(ways.avoids, ["mymod:clover", "mymod:hay"]);
    assert_eq!(ways.never, ["mymod:hay"]);
    assert_eq!((ways.fluids, ways.drops), (FluidWays::Wades, Some(6.0)));
    let plain = &creatures.get("mymod:b").unwrap().ways;
    assert_eq!(*plain, CreatureWays::default());
    assert_eq!(plain.fluids, FluidWays::Never);
}

#[test]
fn one_flies_whose_body_can() {
    let file = with(
        r#"ways: (flies: (3, 9)), does: [
            (name: "off", do: wander(within: 9, pace: fly)),
            (name: "dive", do: go_to(blocks: ["hay"], within: 9, pace: fly_fast)),
        ]"#,
    );
    let creatures = load(&[("a.ron", file.as_str())]).unwrap();
    let flier = creatures.get("mymod:a").unwrap();
    let paces: Vec<_> = (flier.does.iter()).map(|deed| deed.step.pace()).collect();
    assert_eq!(paces, [Some(Pace::Fly), Some(Pace::FlyFast)]);
    assert_eq!(flier.ways.flies, Some(Between::new(3.0, 9.0)));

    for (step, at) in [
        ("circle(radius: 2, high: 9, s: 3)", "a.do.radius"),
        ("circle(radius: 9, high: 60, s: 3)", "a.do.high"),
        ("circle(radius: 9, high: 9, s: 3, pace: run)", "a.do.pace"),
    ] {
        let file = with(&format!(r#"does: [(name: "a", do: {step})]"#));
        let errors = load(&[("a.ron", file.as_str())]).unwrap_err();
        assert!(errors.contains(at), "{step}: {errors}");
    }

    let ground = file.replace("walker", "stayer");
    let errors = load(&[("a.ron", ground.as_str())]).unwrap_err();
    assert!(errors.contains("`does.off`: it flies"), "{errors}");
    let high = with("ways: (flies: 40)");
    let errors = load(&[("a.ron", high.as_str())]).unwrap_err();
    assert!(errors.contains("`ways.flies`"), "{errors}");
}

#[test]
fn one_swims_whose_body_can() {
    let file = with(
        r#"gauges: { "breath": (max: 9, changes: [(each_s: -1, when: breathless)]) },
        ways: (fluids: lives, deep: (0.5, 6)), does: [
            (name: "off", do: wander(within: 9, pace: swim)),
            (name: "dive", do: go_to(blocks: ["hay"], within: 9, pace: swim_fast)),
        ]"#,
    );
    let creatures = load(&[("a.ron", file.as_str())]).unwrap();
    let swimmer = creatures.get("mymod:a").unwrap();
    let paces: Vec<_> = (swimmer.does.iter()).map(|deed| deed.step.pace()).collect();
    assert_eq!(paces, [Some(Pace::Swim), Some(Pace::SwimFast)]);
    assert!(swimmer.ways.fluids.swims());
    assert_eq!(swimmer.ways.deep, Some(Between::new(0.5, 6.0)));

    for step in [
        "to_cover(within: 9, pace: swim)",
        r#"go_to(blocks: ["hay"], within: 9, beside: true, pace: swim)"#,
        "circle(radius: 9, high: 9, s: 3, pace: swim)",
    ] {
        let file = with(&format!(r#"does: [(name: "a", do: {step})]"#));
        let errors = load(&[("a.ron", file.as_str())]).unwrap_err();
        assert!(errors.contains("a.do.pace"), "{step}: {errors}");
    }

    let ground = file.replace("walker", "sinker");
    let errors = load(&[("a.ron", ground.as_str())]).unwrap_err();
    assert!(errors.contains("`does.off`: it swims"), "{errors}");
    let deep = with("ways: (deep: 60)");
    let errors = load(&[("a.ron", deep.as_str())]).unwrap_err();
    assert!(errors.contains("`ways.deep`"), "{errors}");
}

#[test]
fn one_holds_on_to_blocks_whose_body_does() {
    let file = with(
        r#"does: [
            (name: "up", do: go_to(blocks: ["hay"], within: 9, clings: side, up: (2, 8), pace: run)),
            (name: "over", when: holds_on, do: wander(within: 9, pace: climb)),
            (name: "hang", do: go_to(blocks: ["hay"], within: 9, clings: under, pace: fly)),
        ]"#,
    )
    .replace("walker", "clinger");
    let creatures = load(&[("a.ron", file.as_str())]).unwrap();
    let does = &creatures.get("mymod:a").unwrap().does;
    let ways: Vec<_> = (does.iter())
        .map(|deed| match &deed.step {
            Step::GoTo { clings, up, .. } => (*clings, *up),
            step => {
                assert_eq!(step.pace(), Some(Pace::Climb));
                (None, None)
            }
        })
        .collect();
    let up = Some(Between::new(2.0, 8.0));
    assert_eq!(
        ways,
        [
            (Some(Clings::Side), up),
            (None, None),
            (Some(Clings::Under), None)
        ]
    );
    assert_eq!(does[1].when, Some(CreatureTest::HoldsOn));

    for (step, at) in [
        (
            r#"go_to(blocks: ["hay"], within: 9, clings: under)"#,
            "a.do.clings",
        ),
        (
            r#"go_to(blocks: ["hay"], within: 9, clings: side, beside: true)"#,
            "not both",
        ),
        (
            r#"go_to(blocks: ["hay"], within: 9, clings: side, pace: swim)"#,
            "a.do.pace",
        ),
        (
            r#"go_to(blocks: ["hay"], within: 9, clings: side, up: 60)"#,
            "a.do.up",
        ),
        (r#"go_to(blocks: ["hay"], within: 9, up: 3)"#, "a.do.up"),
        ("to_cover(within: 9, pace: climb)", "a.do.pace"),
    ] {
        let file = with(&format!(r#"does: [(name: "a", do: {step})]"#));
        let file = file.replace("walker", "clinger");
        let errors = load(&[("a.ron", file.as_str())]).unwrap_err();
        assert!(errors.contains(at), "{step}: {errors}");
    }

    // A body does not unless its file says so.
    let ground = file.replace("clinger", "walker");
    let errors = load(&[("a.ron", ground.as_str())]).unwrap_err();
    assert!(errors.contains("`does.up`: it holds on"), "{errors}");
}

/// Its group is its own kind unless it says others; `group` of what it heeds comes out as those kinds.
#[test]
fn those_it_keeps_to_and_what_they_say_come_out_whole() {
    let herd = with(
        r##"gauges: { "fear": (max: 9) }, senses: (hears: 1, sees: (range: 20)),
            group: (most: 5),
            calls: { "here": (), "alarm": (reaches: 32, about: leader) },
            voice: [(call: "here", every_s: (20, 60), when: group_of(2))],
            heeds: [(call: "alarm", gauge: "fear", adds: 2.5)],
            does: [
                (name: "rejoin", when: not(knows(who: leader, within: 10)), do: approach(who: leader, stops: 5)),
                (name: "keeps", do: follow(who: group, least: 2, most: 6, s: 4), then: [call("here")]),
                (name: "shelter", when: all([under_sky, lit(most: 4)]), do: to_cover(within: 16)),
            ]"##,
    );
    let stalker = with(
        r##"gauges: { "calm": (max: 9) }, senses: (hears: 1), group: (of: ["#hunters"]),
            heeds: [(call: "alarm", of: one_of(["herd"]), gauge: "calm", adds: -1)]"##,
    );
    let hunter = r#"(body: "walker", tags: ["hunters"])"#;
    let creatures = load(&[
        ("herd.ron", herd.as_str()),
        ("hunter.ron", hunter),
        ("stalker.ron", stalker.as_str()),
    ])
    .unwrap();
    let herd = creatures.get("mymod:herd").unwrap();
    let group = herd.group.as_ref().unwrap();
    assert_eq!((group.within, group.most), (24.0, 5));
    assert_eq!(group.of, ["mymod:herd"]);
    assert_eq!(herd.calls["here"].reaches, 24.0);
    assert_eq!(herd.calls["alarm"].about, Some(Who::Leader));
    assert_eq!(herd.voice[0].every_s, Between::new(20.0, 60.0));
    let own = Who::OneOf(vec!["mymod:herd".to_owned()]);
    assert_eq!((&herd.heeds[0].of, herd.heeds[0].adds), (&own, 2500));
    assert_eq!(herd.senses.unwrap().sees.unwrap().dark, 0.5);
    assert_eq!(herd.does[1].step(1), Some(&Step::Call("here".to_owned())));
    let when = herd.does[2].when.as_ref().unwrap();
    let lit = CreatureTest::Lit { least: 0, most: 4 };
    assert_eq!(*when, CreatureTest::All(vec![CreatureTest::UnderSky, lit]));
    let stalker = creatures.get("mymod:stalker").unwrap();
    assert_eq!(stalker.group.as_ref().unwrap().of, ["mymod:hunter"]);
    assert_eq!((&stalker.heeds[0].of, stalker.heeds[0].adds), (&own, -1000));
}

/// What a file leaves out of the senses is what each creature had before it could be said.
#[test]
fn how_well_it_senses_is_read_and_has_its_defaults() {
    let creatures = load(&[
        ("plain.ron", &with("senses: (sees: (range: 20))")),
        ("nothing.ron", &with("senses: ()")),
        (
            "wary.ron",
            &with(
                "senses: (sees: (range: 20, dark: 1, sneaking: 0.9, lit: (2, 5)), hears: 2, through_walls: 0,
                    asleep: 1, remembers_s: 60, blames_s: 0.5)",
            ),
        ),
    ])
    .unwrap();
    let senses = |name: &str| creatures.get(name).unwrap().senses.unwrap();
    assert_eq!(senses("mymod:nothing"), CreatureSenses::default());
    let plain = senses("mymod:plain");
    assert_eq!((plain.through_walls, plain.asleep), (0.5, 0.5));
    assert_eq!((plain.remembers_s, plain.blames_s), (10.0, 30.0));
    let sight = plain.sees.unwrap();
    assert_eq!((sight.sneaking, sight.lit), (0.5, (4, 9)));
    let wary = senses("mymod:wary");
    assert_eq!((wary.through_walls, wary.asleep), (0.0, 1.0));
    assert_eq!((wary.remembers_s, wary.blames_s), (60.0, 0.5));
    let sight = wary.sees.unwrap();
    assert_eq!((sight.sneaking, sight.lit), (0.9, (2, 5)));
}

/// The file with `fields` beside its body.
fn with(fields: &str) -> String {
    format!(r#"(body: "walker", {fields})"#)
}

#[test]
fn each_rule_of_a_file_is_told() {
    let deed = |deed: &str| with(&format!("does: [{deed}]"));
    // A creature with a gauge and senses, for what names them.
    let whole = |rest: &str| {
        with(&format!(
            r#"gauges: {{ "fear": (max: 9), "calm": (max: 9) }}, senses: (hears: 1),
               feels: [(of: player, gauge: "fear", within: 8, each_s: 1)], {rest}"#
        ))
    };
    let does = |step: &str| whole(&format!(r#"does: [(name: "a", do: {step})]"#));
    let when = |test: &str| {
        whole(&format!(
            r#"does: [(name: "a", do: stand(s: 1), when: {test})]"#
        ))
    };
    let by = |worth: &str| {
        whole(&format!(
            r#"does: [(name: "a", do: stand(s: 1), by: [{worth}])]"#
        ))
    };
    let gauge = |rules: &str| with(&format!(r#"gauges: {{ "g": ({rules}) }}"#));
    let feels = |feeling: &str| {
        with(&format!(
            r#"gauges: {{ "fear": (max: 9) }}, senses: (hears: 1), feels: [({feeling})]"#
        ))
    };
    let strikes = |strike: &str| with(&format!(r#"strikes: {{ "bite": ({strike}) }}"#));
    let hunts = |how: &str| {
        whole(&format!(
            r#"strikes: {{ "bite": (harm: "bite", amount: 1) }},
               does: [(name: "a", do: attack(who: player, by: "bite", {how}))]"#
        ))
    };
    let many = deed(&r#"(name: "a", do: stand(s: 1)),"#.repeat(MAX_DEEDS + 1));
    let deep = format!("{}in_fluid{}", "not(".repeat(9), ")".repeat(9));
    let long_name = format!("{}.ron", "a".repeat(MAX_CREATURE_NAME_BYTES));
    let long = " ".repeat(MAX_CREATURE_FILE_BYTES) + "()";
    let plain = r#"(body: "walker")"#.to_owned();
    let act = format!(r#"act(name: "{}", s: 1)"#, "a".repeat(33));
    for (name, text, said) in [
        ("a.ron", "()".to_owned(), "body"),
        (
            "a.ron",
            r#"(body: "ghost")"#.to_owned(),
            "no pack has the body `mymod:ghost`",
        ),
        (
            "a.ron",
            r#"(body: "other:walker")"#.to_owned(),
            "does not depend on `other`",
        ),
        ("a.ron", with("legs: 6"), "legs"),
        ("a.ron", with(r#"tags: ["herd"]"#), "no pack has the group"),
        (
            "a.ron",
            with(r#"tags: ["hunters", "hunters"]"#),
            "is there twice",
        ),
        ("a.ron", deed(r#"(name: "A b", do: stand(s: 1))"#), "`A b`"),
        ("a.ron", does("fly_off(s: 1)"), "fly_off"),
        ("a.ron", does("stand(s: 1, at: 2)"), "at"),
        ("a.ron", does("stand(s: (5, 1))"), "the least first"),
        ("a.ron", does("stand(s: -1)"), "`a.do.s` is -1"),
        ("a.ron", does("wander(within: 65)"), "`a.do.within` is 65"),
        ("a.ron", does("wander(within: NaN)"), "`a.do.within`"),
        ("a.ron", does(r#"act(name: "Graze", s: 1)"#), "`Graze`"),
        ("a.ron", does(&act), "at most 32 bytes"),
        ("a.ron", does("flee(from: player, to: 0)"), "`a.do.to` is 0"),
        (
            "a.ron",
            does("approach(who: player, stops: 99)"),
            "`a.do.stops` is 99",
        ),
        (
            "a.ron",
            does(r#"go_to(blocks: ["hay"], within: 33)"#),
            "`a.do.within` is 33",
        ),
        (
            "a.ron",
            does(r#"go_to(blocks: [], within: 3)"#),
            "0 entries",
        ),
        (
            "a.ron",
            does(r#"go_to(blocks: ["straw"], within: 3)"#),
            "no pack has the block `mymod:straw`",
        ),
        (
            "a.ron",
            does(r##"go_to(blocks: ["#straw"], within: 3)"##),
            "no pack has the tag `mymod:straw` of blocks",
        ),
        (
            "a.ron",
            does(r#"adds(gauge: "fear", amount: 0)"#),
            "changes nothing",
        ),
        (
            "a.ron",
            does(r#"adds(gauge: "joy", amount: 1)"#),
            "it has no gauge `mymod:joy`",
        ),
        (
            "a.ron",
            does(r#"look_at(who: one_of(["ghost"]), s: 1)"#),
            "no pack has the creature `mymod:ghost`",
        ),
        (
            "a.ron",
            does(r##"look_at(who: one_of(["#herd"]), s: 1)"##),
            "no pack has the group `mymod:herd`",
        ),
        (
            "a.ron",
            does(r#"look_at(who: cause("calm"), s: 1)"#),
            "nobody is its cause",
        ),
        (
            "a.ron",
            deed(r#"(name: "a", do: look_at(who: player, s: 1))"#),
            "senses nobody",
        ),
        (
            "a.ron",
            deed(r#"(name: "a", do: stand(s: 1), weight: 0)"#),
            "`a.weight` is 0",
        ),
        (
            "a.ron",
            deed(r#"(name: "a", do: stand(s: 1), weight: NaN)"#),
            "`a.weight`",
        ),
        (
            "a.ron",
            deed(r#"(name: "a", do: stand(s: 1), rank: 101)"#),
            "`a.rank` is 101",
        ),
        (
            "a.ron",
            deed(r#"(name: "a", do: stand(s: 1), again_s: 3601)"#),
            "`a.again_s`",
        ),
        (
            "a.ron",
            deed(&format!(
                r#"(name: "a", do: stand(s: 1), then: [{}])"#,
                "stand(s: 1),".repeat(MAX_STEPS)
            )),
            "`a.then`: 8 entries",
        ),
        ("a.ron", when(r#"gauge(name: "fear")"#), "asks nothing"),
        ("a.ron", when("hours(from: 5, to: 5)"), "no time at all"),
        ("a.ron", when("hours(from: 5, to: 25)"), "`a.when.to` is 25"),
        ("a.ron", when("all([])"), "of nothing"),
        ("a.ron", when(&deep), "inside one another"),
        (
            "a.ron",
            by(r#"between(gauge: "fear", zero: 2, one: 2)"#),
            "the same value",
        ),
        ("a.ron", by("near(who: player, blocks: 0)"), "`a.by.blocks`"),
        ("a.ron", gauge("max: -1"), "`min` (0) must be under `max`"),
        (
            "a.ron",
            with(r#"gives: "carcass""#),
            "never dies without a gauge of `at_min: die`",
        ),
        ("a.ron", with("resists_push: 101"), "`resists_push`: 101"),
        (
            "a.ron",
            gauge(r#"max: 9, gives: [(status: "mymod:s", when: still)]"#),
            "`gauges.g.gives`",
        ),
        ("a.ron", when("harmed_within(0)"), "`a.when` is 0"),
        (
            "a.ron",
            feels(r#"of: striker, gauge: "fear", within: 4, each_s: 1"#),
            "say `player` or `one_of`",
        ),
        ("a.ron", gauge("max: 9, shown_to: nobody"), "of players"),
        (
            "a.ron",
            gauge(r#"max: 9, changes: [(name: "x", each_s: 1)]"#),
            "of players",
        ),
        (
            "a.ron",
            gauge("max: 9, changes: [(each_s: 1, when: gliding)]"),
            "`gliding`",
        ),
        (
            "a.ron",
            feels(r#"of: cause("fear"), gauge: "fear", within: 4, each_s: 1"#),
            "say `player` or `one_of`",
        ),
        (
            "a.ron",
            feels(r#"of: player, gauge: "fear", within: 4"#),
            "changes nothing",
        ),
        (
            "a.ron",
            feels(r#"of: player, gauge: "fear", within: 49, each_s: 1"#),
            "`feels[0].within` is 49",
        ),
        (
            "a.ron",
            with("senses: (sees: (range: 60))"),
            "`senses.sees.range` is 60",
        ),
        (
            "a.ron",
            with("senses: (sees: (range: 6, angle: 0))"),
            "`senses.sees.angle` is 0",
        ),
        ("a.ron", with("senses: (hears: 4)"), "`senses.hears` is 4"),
        (
            "a.ron",
            with(r#"ways: (avoids: ["straw"])"#),
            "no pack has the block `mymod:straw`",
        ),
        (
            "a.ron",
            with(r##"ways: (avoids: ["hay"], likes: ["#pasture"])"##),
            "both avoids and likes `mymod:hay`",
        ),
        ("a.ron", with("ways: (drops: 33)"), "`ways.drops` is 33"),
        (
            "a.ron",
            with("senses: (every_s: 6)"),
            "`senses.every_s` is 6",
        ),
        ("a.ron", with("ways: (fluids: dives)"), "dives"),
        (
            "a.ron",
            with("senses: (sees: (range: 6, dark: 2))"),
            "`senses.sees.dark` is 2",
        ),
        (
            "a.ron",
            with("senses: (sees: (range: 6, sneaking: 1.5))"),
            "`senses.sees.sneaking` is 1.5",
        ),
        (
            "a.ron",
            with("senses: (sees: (range: 6, lit: (9, 9)))"),
            "`senses.sees.lit` is (9, 9)",
        ),
        (
            "a.ron",
            with("senses: (sees: (range: 6, lit: (4, 16)))"),
            "`senses.sees.lit` is (4, 16)",
        ),
        (
            "a.ron",
            with("senses: (through_walls: -0.5)"),
            "`senses.through_walls` is -0.5",
        ),
        ("a.ron", with("senses: (asleep: 2)"), "`senses.asleep` is 2"),
        (
            "a.ron",
            with("senses: (remembers_s: 0)"),
            "`senses.remembers_s` is 0",
        ),
        (
            "a.ron",
            with("senses: (blames_s: 601)"),
            "`senses.blames_s` is 601",
        ),
        ("a.ron", with("group: ()"), "`group`: it knows nobody"),
        ("a.ron", whole("group: (within: 2)"), "`group.within` is 2"),
        ("a.ron", whole("group: (most: 1)"), "`group.most` is 1"),
        (
            "a.ron",
            whole(r#"group: (of: ["ghost"])"#),
            "no pack has the creature `mymod:ghost`",
        ),
        ("a.ron", whole(r#"calls: { "Moo": () }"#), "`calls`: `Moo`"),
        (
            "a.ron",
            whole(r#"calls: { "moo": (reaches: 50) }"#),
            "`calls.moo.reaches` is 50",
        ),
        (
            "a.ron",
            whole(r#"calls: { "moo": (about: group) }"#),
            "`calls.moo.about`: it keeps to nobody",
        ),
        (
            "a.ron",
            whole(r#"voice: [(call: "moo", every_s: 9)]"#),
            "`voice[0].call`: it has no call `moo`",
        ),
        (
            "a.ron",
            whole(r#"calls: { "moo": () }, voice: [(call: "moo", every_s: 0.1)]"#),
            "`voice[0].every_s`",
        ),
        (
            "a.ron",
            whole(r#"heeds: [(call: "moo", gauge: "fear", adds: 1)]"#),
            "`heeds[0].of`: it keeps to nobody",
        ),
        (
            "a.ron",
            whole(r#"heeds: [(call: "moo", of: player, gauge: "fear", adds: 1)]"#),
            "say `one_of` or `group`",
        ),
        (
            "a.ron",
            whole(r#"group: (), heeds: [(call: "moo", gauge: "fear", adds: 1)]"#),
            "none of those it heeds has the call `moo`",
        ),
        (
            "a.ron",
            whole(
                r#"group: (), calls: { "moo": () }, heeds: [(call: "moo", gauge: "fear", adds: 0)]"#,
            ),
            "`heeds[0].adds` is 0",
        ),
        (
            "a.ron",
            does("stand(s: 1), when: group_of(2)"),
            "without `group`",
        ),
        (
            "a.ron",
            does("follow(who: leader, most: 6, s: 1)"),
            "without `group`",
        ),
        (
            "a.ron",
            does("follow(who: player, least: 7, most: 6, s: 1)"),
            "the least first",
        ),
        ("a.ron", does(r#"call("moo")"#), "it has no call `moo`"),
        ("a.ron", does("to_cover(within: 40)"), "`a.do.within` is 40"),
        ("a.ron", when("lit(least: 9, most: 4)"), "the least first"),
        ("a.ron", when("lit(most: 16)"), "expected 0 to 15"),
        ("a.ron", when("weather([])"), "`a.when`"),
        (
            "a.ron",
            when(r#"weather(["hail"])"#),
            "no pack has the weather `mymod:hail`",
        ),
        (
            "a.ron",
            feels(r#"of: leader, gauge: "fear", within: 4, each_s: 1"#),
            "it feels for a kind",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 0"#),
            "`strikes.bite.amount`: expected above 0",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 1001"#),
            "`strikes.bite.amount`",
        ),
        (
            "a.ron",
            does(r#"breaks(blocks: ["hay"], most: 9)"#),
            "most` is 9, expected 1 to 8",
        ),
        (
            "a.ron",
            does(r#"opens(blocks: ["nothing_there"])"#),
            "nothing_there",
        ),
        (
            "a.ron",
            does(r#"brings(creature: "ghost", most: 2)"#),
            "no pack has the creature `mymod:ghost`",
        ),
        (
            "a.ron",
            does(r#"brings(creature: "a", count: (0, 2), most: 2)"#),
            "count` is (0, 2), expected 1 to 8",
        ),
        (
            "a.ron",
            does(r#"brings(creature: "a", most: 17)"#),
            "most` is 17, expected 1 to 16",
        ),
        (
            "a.ron",
            does(r#"brings(creature: "a", most: 2, away: 40)"#),
            "away` is 40, expected 2 to 32",
        ),
        (
            "a.ron",
            when("knows(who: player, lit: (9, 2))"),
            "a light from 9 to 2",
        ),
        (
            "a.ron",
            with("struck: (trust: 0)"),
            "`struck`: it changes nothing",
        ),
        (
            "a.ron",
            with(r#"struck: (back: (harm: "bite", amount: 0))"#),
            "`struck.back.amount`",
        ),
        (
            "a.ron",
            with(r#"struck: (back: (harm: "bite", amount: 1, within: 7))"#),
            "`struck.back.within` is 7",
        ),
        (
            "a.ron",
            with(&format!(
                "statuses: [{}]",
                r#"(status: "glow", when: in_fluid),"#.repeat(MAX_CREATURE_STATUSES + 1)
            )),
            "`statuses`",
        ),
        (
            "a.ron",
            strikes("reach: 2"),
            "`strikes.bite`: give it `harm` and `amount`, or `throws`",
        ),
        (
            "a.ron",
            strikes(r#"amount: 1, throws: (projectile: "dart", speed: 9)"#),
            "the projectile says its `harm`",
        ),
        (
            "a.ron",
            strikes(r#"reach: 41, throws: (projectile: "dart", speed: 9)"#),
            "`strikes.bite.reach` is 41",
        ),
        (
            "a.ron",
            strikes(r#"throws: (projectile: "dart", speed: 101), reach: 9"#),
            "`strikes.bite.throws.speed`",
        ),
        (
            "a.ron",
            strikes(r#"throws: (projectile: "dart", speed: 9, shots: 0), reach: 9"#),
            "`strikes.bite.throws.shots` is 0",
        ),
        (
            "a.ron",
            strikes(r#"throws: (projectile: "dart", speed: 9, apart: 46), reach: 9"#),
            "`strikes.bite.throws.apart`",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 1, reach: 7"#),
            "`strikes.bite.reach` is 7",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 1, reach: NaN"#),
            "`strikes.bite.reach`",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 1, push: -1"#),
            "`strikes.bite.push`: expected 0 to 20",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 1, every_s: 0"#),
            "`strikes.bite.every_s` is 0",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 1, lands_s: 2"#),
            "`strikes.bite.lands_s` is 2",
        ),
        (
            "a.ron",
            strikes(r#"harm: "bite", amount: 1, lands_s: NaN"#),
            "`strikes.bite.lands_s`",
        ),
        (
            "a.ron",
            strikes(r#"harm: "other:bite", amount: 1"#),
            "does not depend on `other`",
        ),
        (
            "a.ron",
            with(r#"strikes: { "Bite": (harm: "bite", amount: 1) }"#),
            "`strikes`: `Bite`",
        ),
        (
            "a.ron",
            does(r#"attack(who: player, by: "bite", s: 5)"#),
            "it has no `bite` among its `strikes`",
        ),
        ("a.ron", hunts("s: 5, blows: 0"), "`a.do.blows` is 0"),
        ("a.ron", hunts("s: 5, blows: 33"), "`a.do.blows` is 33"),
        ("a.ron", hunts("s: 3601"), "`a.do.s`"),
        ("a.ron", with("struck: ()"), "`struck`: it changes nothing"),
        ("a.ron", with("struck: (trust: -101)"), "`struck.trust`"),
        (
            "a.ron",
            with(r#"struck: (gauges: [(gauge: "fear", by: 5)])"#),
            "it has no gauge `mymod:fear`",
        ),
        ("a.ron", does("go_home()"), "it has no `home`"),
        ("a.ron", when("home_within(5)"), "it has no `home`"),
        (
            "a.ron",
            whole(r#"home: (), does: [(name: "a", do: stand(s: 1), when: home_within(65))]"#),
            "`a.when` is 65",
        ),
        (
            "a.ron",
            with(r#"home: (on: ["straw"])"#),
            "no pack has the block `mymod:straw`",
        ),
        ("a.ron", does("hide(s: -1)"), "`a.do.s` is -1"),
        (
            "a.ron",
            feels(r#"of: young, gauge: "fear", within: 4, each_s: 1"#),
            "say `player` or `one_of`",
        ),
        ("a.ron", many.clone(), "65 entries"),
        ("a.ron", many, "two are named `a`"),
        ("a.ron", long, "at most 65536"),
        ("A.ron", plain.clone(), "A.ron"),
        (&long_name, plain, "at most 64"),
    ] {
        let error = load(&[(name, text.as_str())]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
        assert!(error.contains("content/mymod/creatures/"), "{error}");
    }
}

/// One that hunts, one that is based on it, and what of its blows and of its home is as it is without a word.
#[test]
fn how_a_creature_strikes_and_where_its_home_is_come_out_whole() {
    let hunter = r##"(
        body: "walker",
        gauges: { "anger": (max: 9) },
        senses: (hears: 1),
        strikes: {
            "bite": (harm: "bite", amount: 1.5),
            "ram": (harm: "mymod:charge", amount: 2, reach: 1, push: 6, lands_s: 0.4, every_s: 2),
        },
        struck: (trust: -40, gauges: [(gauge: "anger", by: 5)]),
        home: (on: ["#pasture"]),
        does: [
            (name: "hunt", when: knows(who: young), do: attack(who: one_of(["prey"]), by: "bite", s: 5)),
            (name: "back", when: home_within(9), do: go_home(pace: run), then: [hide(s: 3)]),
        ],
    )"##;
    let creatures = load(&[
        ("hunter.ron", hunter),
        ("prey.ron", r#"(body: "walker")"#),
        (
            "mild.ron",
            r#"(based_on: "hunter", without: ["strikes.ram", "struck"])"#,
        ),
        (
            "tame.ron",
            r#"(based_on: "hunter", without: ["strikes", "does.hunt", "home", "does.back"])"#,
        ),
    ])
    .unwrap();
    let hunter = creatures.get("mymod:hunter").unwrap();
    let [bite, ram] = &hunter.strikes.values().collect::<Vec<_>>()[..] else {
        panic!("{:?}", hunter.strikes);
    };
    let plain = CreatureStrike {
        harm: "mymod:bite".to_owned(),
        amount: 1500,
        throws: None,
        reach: 0.8,
        push: 0,
        lands_s: 0.25,
        every_s: 1.0,
    };
    assert_eq!(**bite, plain);
    assert_eq!((ram.amount, ram.push), (2000, 6000));
    let struck = hunter.struck.as_ref().unwrap();
    assert_eq!((struck.trust, struck.gauges[0].by), (-40_000, 5000));
    assert_eq!(struck.gauges[0].gauge, "mymod:anger");
    let on = &hunter.home.as_ref().unwrap().on;
    assert_eq!(on[..], ["mymod:clover", "mymod:hay"]);
    let hunts = Step::Attack {
        who: Who::OneOf(vec!["mymod:prey".to_owned()]),
        by: "bite".to_owned(),
        s: Between::one(5.0),
        blows: None,
        pace: Pace::Run,
    };
    assert_eq!(hunter.does[0].step, hunts);

    let mild = creatures.get("mymod:mild").unwrap();
    assert_eq!(mild.strikes.keys().collect::<Vec<_>>(), ["bite"]);
    assert!(mild.struck.is_none() && mild.home == hunter.home);
    // Nobody it feels anything for: who struck it is behind its anger, and so is who a call was about.
    let struck = r#"struck: (gauges: [(gauge: "anger", by: 5)])"#;
    let heeds =
        r#"group: (), calls: { "help": () }, heeds: [(call: "help", gauge: "anger", adds: 5)]"#;
    for (says, known) in [(struck, true), (heeds, true), ("", false)] {
        let file = with(&format!(
            r#"gauges: {{ "anger": (max: 9) }}, senses: (hears: 1),
               does: [(name: "a", do: look_at(who: cause("anger"), s: 1))], {says}"#
        ));
        assert_eq!(load(&[("a.ron", &file)]).is_ok(), known, "{says}");
    }
    let tame = creatures.get("mymod:tame").unwrap();
    assert!(tame.strikes.is_empty() && tame.home.is_none());

    // The harms are read after them: each that is in no pack is told, with who strikes so.
    let unknown = unknown_harms(&creatures, &PackHarms::default());
    let said: Vec<String> = unknown.iter().map(ToString::to_string).collect();
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(
        said.iter()
            .any(|said| said.contains("mymod:mild") && said.contains("mymod:bite"))
    );
}

/// By whole names, over the one it is based on; each is a status of some pack that lasts from one thought to the next.
#[test]
fn what_one_has_by_itself_is_a_status() {
    let creatures = load(&[
        (
            "old.ron",
            r#"(body: "walker", statuses: [(status: "glow", when: lit(most: 4))], struck: (back: (harm: "spine", amount: 1)))"#,
        ),
        ("a.ron", r#"(based_on: "old")"#),
        ("bare.ron", r#"(based_on: "old", without: ["statuses", "struck"])"#),
    ])
    .unwrap();
    let has = |name: &str| creatures.get(name).unwrap().statuses.len();
    assert_eq!(["mymod:old", "mymod:a", "mymod:bare"].map(has), [1, 1, 0]);
    let harms = unknown_harms(&creatures, &PackHarms::default());
    assert_eq!(harms.len(), 2, "{harms:?}");
    assert!(harms[0].to_string().contains("`struck.back.harm`"));

    let told = |status: Option<&str>| {
        let rules = status.map(|says| {
            let says = format!("#![enable(implicit_some)]\n{says}");
            ("mymod:glow".to_owned(), ron::from_str(&says).unwrap())
        });
        let statuses = PackStatuses(rules.into_iter().collect());
        let wrong = unknown_statuses(&creatures, &statuses);
        wrong.iter().map(ToString::to_string).collect::<String>()
    };
    assert_eq!(told(Some("(lasts_s: 3)")), "");
    assert!(told(None).contains("no loaded pack has the status `mymod:glow`"));
    for short in ["(lasts_s: 1)", "()"] {
        assert!(told(Some(short)).contains("its `lasts_s` is 2 at least"));
    }
}

/// What is thrown is named whole, has no harm of its own, and is a projectile of some pack.
#[test]
fn what_one_throws_is_a_projectile() {
    let text = r#"(body: "walker", strikes: {"volley": (throws: (projectile: "dart", speed: 20, shots: 3), reach: 12)})"#;
    let creatures = load(&[("a.ron", text)]).unwrap();
    let strike = &creatures.get("mymod:a").unwrap().strikes["volley"];
    let throws = strike.throws.as_ref().unwrap();
    assert_eq!((&*throws.projectile, throws.speed), ("mymod:dart", 20_000));
    assert_eq!((throws.spread, throws.shots, throws.apart), (0, 3, 0));
    assert_eq!(strike.harm, "");
    assert_eq!(unknown_harms(&creatures, &PackHarms::default()), []);
    let unknown = unknown_projectiles(&creatures, &FlightTable::default());
    let [one] = &unknown[..] else {
        panic!("{unknown:?}");
    };
    assert!(
        one.to_string()
            .contains("no loaded pack has the projectile `mymod:dart`")
    );
}

/// One that the air stops before it is there, or that ends first, is no way to strike from so far.
#[test]
fn what_one_throws_gets_as_far_as_it_throws() {
    let text = r#"(body: "walker", strikes: {"volley": (throws: (projectile: "dart", speed: 20), reach: 14)})"#;
    let creatures = load(&[("a.ron", text)]).unwrap();
    let told = |drag: u8, lasts_ms: u32| {
        let flight = crate::projectiles::Flight {
            gravity: 100,
            drag,
            size: 400,
            lasts_ms,
            bounces: None,
            through: Vec::new(),
            shows: None,
        };
        let flights = FlightTable::new(vec![("mymod:dart".to_owned(), flight)]).unwrap();
        let wrong = unknown_projectiles(&creatures, &flights);
        wrong.iter().map(ToString::to_string).collect::<String>()
    };
    assert_eq!(told(1, 60_000), "");
    // Six blocks, and ten.
    for wrong in [told(10, 60_000), told(0, 500)] {
        assert!(wrong.contains("`strikes.volley.reach`"), "{wrong}");
    }
}

/// By whole names, entry by entry over the one it is based on; the harms are looked for once they are read.
#[test]
fn what_one_resists_is_read_whole() {
    let cat = r#"(body: "walker", resists: {"fall": 100, "burn": 30})"#;
    let old = r#"(based_on: "cat", without: ["resists.burn"], resists: {"mymod:fall": 50})"#;
    let creatures = load(&[("cat.ron", cat), ("old.ron", old)]).unwrap();
    let resists = |name: &str| {
        let all = creatures.get(name).unwrap().resists.iter();
        all.map(|(harm, percent)| (harm.clone(), *percent))
            .collect::<Vec<_>>()
    };
    let fall = |percent| ("mymod:fall".to_owned(), percent);
    let burn = ("mymod:burn".to_owned(), 30);
    assert_eq!(resists("mymod:cat"), [burn, fall(100)]);
    assert_eq!(resists("mymod:old"), [fall(50)]);
    let unknown = unknown_harms(&creatures, &PackHarms::default());
    assert_eq!(unknown.len(), 3, "{unknown:?}");
    for (says, said) in [
        (r#""fall": 0"#, "`resists.fall`: 0 is not from 1 to 100"),
        (r#""fall": 101"#, "`resists.fall`: 101"),
        (r#""fall": 5, "mymod:fall": 6"#, "is there twice"),
    ] {
        let text = format!(r#"(body: "walker", resists: {{{says}}})"#);
        let error = load(&[("a.ron", &text)]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}

/// Tags of items come out as their members; what a rule names is whole, and one it asks for is there.
#[test]
fn what_is_done_to_a_creature_is_read_whole() {
    let creatures = load(&[(
        "pet.ron",
        r##"(body: "walker", gauges: { "hunger": (max: 100) }, senses: (sees: (range: 9)),
            feels: [(of: stranger(30), gauge: "hunger", within: 4, each_s: 1)],
            does: [
                (name: "comes", do: approach(who: holding(["#fodder", "comb"]), stops: 2),
                    when: knows(who: trusted(12.5))),
                (name: "chew", asked: true, do: stand(s: 1)),
            ],
            takes: [
                (name: "fed", of: ["#fodder"], takes: 1, when: gauge(name: "hunger", under: 80),
                    gauges: [(gauge: "hunger", by: 30)], trust: 5, does: "chew"),
                (name: "stroked", trusts: 10, trust: 0.5),
            ])"##,
    )])
    .unwrap();
    let pet = creatures.get("mymod:pet").unwrap();
    assert_eq!(pet.feels[0].of, Who::Stranger(30_000));
    let named = |names: &[&str]| {
        names
            .iter()
            .map(|&name| name.to_owned())
            .collect::<Vec<_>>()
    };
    let held = Who::Holding(named(&["mymod:comb", "mymod:leaf", "mymod:root"]));
    assert!(matches!(&pet.does[0].step, Step::Approach { who, .. } if *who == held));
    let [fed, stroked] = &pet.takes[..] else {
        panic!("{:?}", pet.takes);
    };
    assert_eq!(fed.of, named(&["mymod:leaf", "mymod:root"]));
    let hunger = TakesGauge {
        gauge: "mymod:hunger".to_owned(),
        by: 30_000,
    };
    assert_eq!(
        (fed.takes, fed.trust, &fed.gauges[..]),
        (1, 5000, &[hunger][..])
    );
    assert_eq!((stroked.trusts, stroked.trust), (10_000, 500));
    assert!(stroked.of.is_empty() && stroked.does.is_none());
}

/// No rule of its file asks for it: a script may.
#[test]
fn a_deed_for_scripts_alone_to_ask_for_is_told_to_them() {
    let creatures = load(&[(
        "pet.ron",
        r#"(body: "walker", does: [
            (name: "sit", asked: true, told: true, do: stand(s: 1)),
            (name: "fetch", asked: true, told: true, do: go_to_place(pace: run)),
        ])"#,
    )])
    .unwrap();
    let pet = creatures.get("mymod:pet").unwrap();
    assert!(pet.does[0].asked && pet.does[0].told);
    assert_eq!(pet.does[1].step, Step::GoToPlace { pace: Pace::Run });
}

#[test]
fn a_rule_that_does_nothing_sound_is_refused() {
    let plain = r#"senses: (hears: 1), gauges: { "hunger": (max: 100) }, does: [(name: "a", do: stand(s: 1))]"#;
    let takes = |rule: &str| format!(r#"(body: "walker", {plain}, takes: [{rule}])"#);
    for (text, said) in [
        (takes(r#"(name: "A b")"#), "`takes`: `A b`"),
        (takes(r#"(name: "a"), (name: "a")"#), "two are named `a`"),
        (takes(r#"(name: "a", takes: 1)"#), "an empty hand"),
        (takes(r#"(name: "a", of: ["leaf"], takes: 65)"#), "is 65"),
        (
            takes(r#"(name: "a", of: ["ghost"])"#),
            "no pack has the item",
        ),
        (takes(r##"(name: "a", of: ["#ghosts"])"##), "of items"),
        (takes(r#"(name: "a", trusts: 101)"#), "`takes.a.trusts`"),
        (takes(r#"(name: "a", trust: -101)"#), "`takes.a.trust`"),
        (
            takes(r#"(name: "a", gauges: [(gauge: "thirst", by: 1)])"#),
            "it has no gauge",
        ),
        (
            takes(r#"(name: "a", gauges: [(gauge: "hunger", by: 0)])"#),
            "changes nothing",
        ),
        (takes(r#"(name: "a", does: "b")"#), "it has no deed `b`"),
        (
            takes(r#"(name: "a", when: knows(who: trusted(0)))"#),
            "a trust of 0",
        ),
        (
            r#"(body: "walker", does: [(name: "a", asked: true, do: stand(s: 1))])"#.to_owned(),
            "no rule of `takes` asks for it",
        ),
        (
            r#"(body: "walker", does: [(name: "a", told: true, do: go_to_place())])"#.to_owned(),
            "goes where a script says",
        ),
    ] {
        let error = load(&[("a.ron", &text)]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}

/// Each shipped creature loads, has needs, senses and something to do.
#[test]
fn the_shipped_creatures_load() {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let source = CreatureSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_CREATURE_FILES[..],
        changes: &[],
        tags: &GAME_CREATURE_TAG_FILES[..],
        spawns: &GAME_SPAWN_FILES[..],
    };
    let creatures = load_creatures(&[source], &loaded, &shipped_item_tags(&loaded)).unwrap();
    assert!(creatures.get(&format!("{GAME_PACK_ID}:cow")).is_some());
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    assert_eq!(unknown_harms(&creatures, &harms), []);
    for (name, creature) in creatures.iter() {
        assert!(!creature.does.is_empty(), "{name}");
        assert!(creature.gauges.iter().len() > 0, "{name}");
        assert!(creature.senses.is_some(), "{name}");
    }
}

/// Entries go by their names, the other fields as a whole, and what is left out is not there.
#[test]
fn a_file_says_only_what_differs_from_the_one_it_is_based_on() {
    let creatures = load(&[
        (
            "ewe.ron",
            r##"(body: "walker", tags: ["hunters"],
                gauges: { "fear": (max: 100), "milk": (max: 50, changes: [(each_s: 1, when: gauge(name: "fear", under: 5))]) },
                senses: (sees: (range: 9)), group: (within: 9, of: ["ewe", "lamb"]),
                feels: [(of: player, gauge: "fear", within: 4, each_s: 1)],
                does: [
                    (name: "run", rank: 5, do: flee(from: cause("fear"), to: 9)),
                    (name: "eat", do: go_to(blocks: ["#pasture"], within: 4)),
                ],
                takes: [(name: "fed", of: ["#fodder"], takes: 1)])"##,
        ),
        (
            "lamb.ron",
            r#"(based_on: "ewe", without: ["gauges.milk", "takes"], grows: (into: "ewe", after_s: (60, 90)),
                does: [
                    (name: "eat", weight: 3, do: stand(s: 1)),
                    (name: "keep_up", when: knows(who: parent), do: approach(who: parent, stops: 2)),
                ])"#,
        ),
        ("twin.ron", r#"(based_on: "mymod:lamb", without: ["grows", "does.keep_up"])"#),
    ])
    .unwrap();
    let ewe = creatures.get("mymod:ewe").unwrap();
    let lamb = creatures.get("mymod:lamb").unwrap();
    assert_eq!((ewe.gauges.iter().len(), lamb.gauges.iter().len()), (2, 1));
    assert_eq!((ewe.takes.len(), lamb.takes.len()), (1, 0));
    assert_eq!((&lamb.body, &lamb.feels), (&ewe.body, &ewe.feels));
    assert_eq!((&lamb.group, lamb.senses), (&ewe.group, ewe.senses));
    let names = |creature: &Creature| -> Vec<String> {
        creature.does.iter().map(|deed| deed.name.clone()).collect()
    };
    assert_eq!(names(lamb), ["run", "eat", "keep_up"]);
    assert_eq!(
        (lamb.does[0].clone(), lamb.does[1].weight),
        (ewe.does[0].clone(), 3.0)
    );
    let grows = lamb.grows.as_ref().unwrap();
    assert_eq!(
        (&*grows.into, grows.after_s),
        ("mymod:ewe", Between::new(60.0, 90.0))
    );
    let twin = creatures.get("mymod:twin").unwrap();
    assert_eq!(
        (names(twin), &twin.grows),
        (vec!["run".to_owned(), "eat".to_owned()], &None)
    );

    let own = r#"(body: "walker")"#;
    for (files, said) in [
        (&[("a.ron", "()")][..], "`body`: it has none"),
        (
            &[("a.ron", r#"(based_on: "b")"#)][..],
            "no pack has the creature `mymod:b`",
        ),
        (
            &[("a.ron", r#"(based_on: "a")"#)][..],
            "comes round to `mymod:a` again",
        ),
        (
            &[
                ("a.ron", r#"(based_on: "b")"#),
                ("b.ron", r#"(based_on: "a")"#),
            ][..],
            "comes round",
        ),
        (
            &[
                ("a.ron", r#"(based_on: "b", without: ["does.nap"])"#),
                ("b.ron", own),
            ][..],
            "has no `does.nap`",
        ),
        (
            &[(
                "a.ron",
                r#"(body: "walker", grows: (into: "a", after_s: 5))"#,
            )][..],
            "it is that one already",
        ),
        (
            &[(
                "a.ron",
                r#"(body: "walker", grows: (into: "b", after_s: 5))"#,
            )][..],
            "`grows.into`: no pack",
        ),
        (
            &[
                (
                    "a.ron",
                    r#"(body: "walker", grows: (into: "b", after_s: 0))"#,
                ),
                ("b.ron", own),
            ][..],
            "`grows.after_s`",
        ),
        (
            &[
                (
                    "a.ron",
                    r#"(body: "walker", grows: (into: "b", after_s: 5))"#,
                ),
                (
                    "b.ron",
                    r#"(body: "walker", grows: (into: "a", after_s: 5))"#,
                ),
            ][..],
            "it comes round to itself",
        ),
        (
            &[("a.ron", r#"(body: "walker", without: ["does"])"#)][..],
            "it is `based_on` nothing",
        ),
        (
            &[
                (
                    "a.ron",
                    r#"(based_on: "b", does: [(name: "s", do: stand(s: 1)), (name: "s", do: stand(s: 2))])"#,
                ),
                ("b.ron", own),
            ][..],
            "two are named `s`",
        ),
    ] {
        let error = load(files).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}

/// What a `world/spawns/` file names comes out whole; what it does not say is not asked.
#[test]
fn a_file_says_where_a_creature_comes_from() {
    let statue = ("statue.ron", r#"(body: "walker")"#);
    let creatures = load_with(
        &[statue],
        &[
            (
                "meadow.ron",
                r##"(creature: "statue", with_land: (one_in: 8, group: (2, 5)), with: [(creature: "statue", count: (0, 2))],
                    where: (biomes: ["core:plains"], on: ["#pasture"], height: (0, 90), lit: (9, 15)))"##,
            ),
            (
                "night.ron",
                r#"(creature: "mymod:statue", over_time: (every_s: 60, most_near: 3), hours: (20, 5),
                    where: (under_sky: false), leaves: (beyond: 64),
                    population: (most: 40, back_s: 120, from_beside_s: 900))"#,
            ),
        ],
    )
    .unwrap();
    let spawns: Vec<_> = creatures.spawns().collect();
    let [(meadow, one), (night, other)] = &spawns[..] else {
        panic!("{spawns:?}");
    };
    assert_eq!((*meadow, *night), ("mymod:meadow", "mymod:night"));
    assert_eq!(
        (&*one.creature, &*other.creature),
        ("mymod:statue", "mymod:statue")
    );
    assert_eq!(one.with_land.unwrap().group, (2, 5));
    assert_eq!(one.place.on, ["mymod:clover", "mymod:hay"]);
    let beside = SpawnBeside {
        creature: "mymod:statue".to_owned(),
        count: (0, 2),
    };
    assert_eq!((&one.with[..], &other.with[..]), (&[beside][..], &[][..]));
    let over_time = other.over_time.unwrap();
    assert_eq!((over_time.near, over_time.group), (64.0, (1, 1)));
    assert_eq!(over_time.away, Between::new(24.0, 64.0));
    assert_eq!(other.leaves.unwrap().after_s, 0.0);
    let population = SpawnPopulation {
        most: 40,
        back_s: 120.0,
        from_beside_s: Some(900.0),
        region: 256,
    };
    assert_eq!((one.population, other.population), (None, Some(population)));
}

#[test]
fn a_file_that_says_nothing_sound_of_where_is_refused() {
    let statue = ("statue.ron", r#"(body: "walker")"#);
    for (says, said) in [
        ("", "none ever comes"),
        ("with_land: (one_in: 0)", "`with_land.one_in` is 0"),
        ("with_land: (one_in: 5, group: (0, 2))", "`with_land.group`"),
        ("with_land: (one_in: 5, group: (3, 2))", "`with_land.group`"),
        (
            "with_land: (one_in: 5, group: (1, 17))",
            "`with_land.group`",
        ),
        (
            "with_land: (one_in: 5), where: (under_sky: false)",
            "on the surface",
        ),
        (
            r#"with_land: (one_in: 5), where: (in: ["hay"])"#,
            "`mymod:hay` is no fluid",
        ),
        (
            r#"with_land: (one_in: 5), where: (in: ["hay"], on: ["clover"])"#,
            "`on` with `in`",
        ),
        ("with_land: (one_in: 5), leaves: (beyond: 64)", "come once"),
        ("with_land: (one_in: 5), hours: (1, 2)", "`hours`"),
        (
            "over_time: (every_s: 0, most_near: 1)",
            "`over_time.every_s`",
        ),
        (
            "over_time: (every_s: 9, most_near: 0)",
            "`over_time.most_near`",
        ),
        (
            "over_time: (every_s: 9, most_near: 1, away: (40, 20))",
            "`over_time.away`",
        ),
        (
            "over_time: (every_s: 9, most_near: 1, near: 900)",
            "`over_time.near`",
        ),
        (
            "over_time: (every_s: 9, most_near: 1), hours: (3, 25)",
            "`hours` is 25",
        ),
        (
            "over_time: (every_s: 9, most_near: 1), leaves: (beyond: 1)",
            "`leaves.beyond`",
        ),
        (
            "with_land: (one_in: 5), dangerous: true",
            "`dangerous`: it says how often",
        ),
        (
            "with_land: (one_in: 5), population: (most: 5, back_s: 9)",
            "made up for `over_time`",
        ),
        (
            "over_time: (every_s: 9, most_near: 1), population: (most: 5, back_s: 9)",
            "none ever comes without `with_land`",
        ),
        (
            "over_time: (every_s: 9, most_near: 1), population: (most: 0, back_s: 9)",
            "`population.most` is 0",
        ),
        (
            "over_time: (every_s: 9, most_near: 1), population: (most: 5, back_s: 0)",
            "`population.back_s`",
        ),
        (
            "over_time: (every_s: 9, most_near: 1), population: (most: 5, back_s: 9, from_beside_s: 0)",
            "`population.from_beside_s`",
        ),
        (
            "over_time: (every_s: 9, most_near: 1), population: (most: 5, back_s: 9, region: 100)",
            "`population.region` is 100",
        ),
        (
            "with_land: (one_in: 5), where: (height: (9, 1))",
            "`where.height`",
        ),
        (
            "with_land: (one_in: 5), where: (lit: (3, 16))",
            "`where.lit`",
        ),
        (
            "with_land: (one_in: 5), where: (on: [\"nothing\"])",
            "no pack has the block",
        ),
        (
            "with_land: (one_in: 5), where: (biomes: [\"Plains\"])",
            "`where.biomes`",
        ),
    ] {
        let text = format!(r#"(creature: "statue", {says})"#);
        let error = load_with(&[statue], &[("a.ron", &text)]).unwrap_err();
        assert!(error.contains(said), "{says}: {error}");
        assert!(
            error.contains("content/mymod/world/spawns/a.ron"),
            "{error}"
        );
    }
    let error = load_with(
        &[statue],
        &[("a.ron", r#"(creature: "ghost", with_land: (one_in: 5))"#)],
    );
    assert!(
        error
            .unwrap_err()
            .contains("no pack has the creature `mymod:ghost`")
    );
}

/// Every shipped creature comes from somewhere, in biomes the land has.
#[test]
fn the_shipped_creatures_come_from_the_land() {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let source = CreatureSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_CREATURE_FILES[..],
        changes: &[],
        tags: &GAME_CREATURE_TAG_FILES[..],
        spawns: &GAME_SPAWN_FILES[..],
    };
    let creatures = load_creatures(&[source], &loaded, &shipped_item_tags(&loaded)).unwrap();
    for (name, _) in creatures.iter() {
        let comes = creatures.spawns().any(|(_, spawn)| {
            spawn.creature == name || spawn.with.iter().any(|beside| beside.creature == name)
        });
        // Or another has it come.
        let called = creatures.iter().any(|(_, other)| {
            let steps = (other.does.iter()).flat_map(|deed| deed.then.iter().chain([&deed.step]));
            steps
                .into_iter()
                .any(|step| matches!(step, Step::Brings { creature, .. } if *creature == name))
        });
        assert!(comes || called, "{name}");
    }
    let land = load_worldgen(SHIPPED_WORLDGEN, &loaded.registry).unwrap();
    assert_eq!(
        unknown_biomes(&creatures, &[&land], &PackRealms::default()),
        []
    );
}

/// Where creatures come from may be a group of biomes; one that no biome is in is refused.
#[test]
fn creatures_come_from_a_group_of_biomes() {
    let creatures = load_with(
        &[("statue.ron", r#"(body: "walker")"#)],
        &[(
            "a.ron",
            r##"(creature: "statue", with_land: (one_in: 5), where: (biomes: ["#ns:high"]))"##,
        )],
    )
    .unwrap();
    let mut land = load_worldgen(SHIPPED_WORLDGEN, &shipped().registry).unwrap();
    let errors = unknown_biomes(&creatures, &[&land], &PackRealms::default());
    let [error] = &errors[..] else {
        panic!("{errors:?}");
    };
    let error = error.to_string();
    assert!(
        error.contains("biome `#ns:high`: the land has none of this name"),
        "{error}"
    );
    land.biomes[3].tags = vec!["ns:high".to_owned()];
    assert_eq!(
        unknown_biomes(&creatures, &[&land], &PackRealms::default()),
        []
    );
}

/// A biome of another land is none of the land they come in: a file that forgets its realm would have nothing ever come.
#[test]
fn creatures_come_from_the_biomes_of_their_own_realms() {
    let land = load_worldgen(SHIPPED_WORLDGEN, &shipped().registry).unwrap();
    let own = SHIPPED_WORLDGEN.replace(&format!("\"{}\"", land.biomes[3].name), "\"mymod:own\"");
    let (loaded, manifest) = (shipped(), parse_manifest(MANIFEST).unwrap());
    let source = crate::realms::RealmSource {
        dir: "content/mymod",
        manifest: &manifest,
        files: &[
            ("deep.ron", r#"(generation: land("own"))"#),
            ("void.ron", "(generation: empty, arrival: (0, 0, 0))"),
        ],
        lands: &[("own.ron", own.as_str())],
        plans: &[],
        changes: &[],
    };
    let names = crate::realms::RealmNames {
        registry: &loaded.registry,
        skies: &loaded.skies,
        dangers: &crate::dangers::PackDangers::default(),
        modes: &loaded.modes,
        statuses: &loaded.rules.statuses,
        scripts: &crate::realms::RealmScripts::default(),
    };
    let realms = crate::realms::load_realms(&[source], names).unwrap();
    for (says, unknown) in [
        ("", 1),
        (r#", realms: ["deep"]"#, 0),
        (r#", realms: ["main", "deep"]"#, 0),
        (r#", realms: ["void"]"#, 1),
    ] {
        let text = format!(
            r#"(creature: "statue", with_land: (one_in: 5), where: (biomes: ["mymod:own"]){says})"#
        );
        let statue = [("statue.ron", r#"(body: "walker")"#)];
        let creatures = load_with(&statue, &[("a.ron", text.as_str())]).unwrap();
        let errors = unknown_biomes(&creatures, &[&land], &realms);
        assert_eq!(errors.len(), unknown, "{says}: {errors:?}");
    }
}

/// Those of a file that says nothing of realms come in the land every world has, and nowhere else.
#[test]
fn creatures_come_in_the_realms_their_file_names() {
    let spawn = |realms: &str| {
        let text = format!(r#"(creature: "statue", with_land: (one_in: 5){realms})"#);
        let files = [("statue.ron", r#"(body: "walker")"#)];
        load_with(&files, &[("a.ron", text.as_str())])
    };
    let comes_in = |realms: &str| {
        let creatures = spawn(realms).unwrap();
        let (_, says) = creatures.spawns().next().unwrap();
        ["main", "mymod:deep", "mymod:void"].map(|realm| says.comes_in(realm))
    };
    assert_eq!(comes_in(""), [true, false, false]);
    assert_eq!(comes_in(r#", realms: ["deep"]"#), [false, true, false]);
    let both = r#", realms: ["main", "mymod:void"]"#;
    assert_eq!(comes_in(both), [true, false, true]);

    let none = PackRealms::default();
    let errors = unknown_realms(&spawn(both).unwrap(), &none);
    let [error] = &errors[..] else {
        panic!("{errors:?}");
    };
    let error = error.to_string();
    assert!(
        error.contains("no pack has the realm `mymod:void`"),
        "{error}"
    );
    assert!(spawn(r#", realms: ["a:b:c"]"#).is_err());
}
