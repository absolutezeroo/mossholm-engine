use game_voxel::{BlockId, Face};

use super::*;
use crate::blocks::load_engine_pack;
use crate::pack::parse_manifest;
use crate::test_support::ENGINE_DIR;
use crate::{ContentError, LoadError};

const ENGINE: &str = r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#;
const A: &str = r#"(id: "a", version: "0.1.0", api_version: 1)"#;
const B: &str =
    r#"(id: "b", version: "0.1.0", api_version: 1, depends: [(id: "a", version: "*")])"#;
const PLAIN: &str = "(emitters: [()])";

type Files<'a> = &'a [(&'a str, &'a str)];

fn load(packs: &[(&str, Files<'_>, Files<'_>)]) -> Result<Particles, LoadError> {
    let manifests: Vec<_> = packs
        .iter()
        .map(|(manifest, ..)| parse_manifest(manifest).unwrap())
        .collect();
    let packs: Vec<_> = packs
        .iter()
        .zip(&manifests)
        .map(|(&(_, effects, block_looks), manifest)| ParticlePack {
            dir: &manifest.id,
            manifest,
            effects,
            block_looks,
        })
        .collect();
    load_particles(&packs)
}

fn one(effect: &str) -> Arc<Effect> {
    load(&[(A, &[("one.ron", effect)], &[])]).unwrap().effects["a:one"].clone()
}

/// What is wrong with the effect `effect`, one line a problem.
fn wrong(effect: &str) -> String {
    said(load(&[(A, &[("one.ron", effect)], &[])]))
}

fn said(read: Result<Particles, LoadError>) -> String {
    let Err(LoadError::Invalid(errors)) = read else {
        panic!("expected errors, got {read:?}");
    };
    let lines: Vec<String> = errors.iter().map(ContentError::to_string).collect();
    lines.join("\n")
}

#[test]
fn what_a_file_leaves_out_is_a_plain_square_for_a_second() {
    let effect = one(PLAIN);
    let [emitter] = effect.emitters.as_slice() else {
        panic!("{effect:?}");
    };
    assert_eq!(emitter.look, ParticleLook::Square);
    assert_eq!(
        (emitter.count, emitter.life_s, emitter.size),
        (Between::one(1.0), Between::one(1.0), Between::one(0.1))
    );
    assert_eq!((effect.seen_from, effect.appears.len()), (32.0, 0));
    assert_eq!(effect.matters, Matters::Event);
}

#[test]
fn an_effect_may_keep_apart_from_itself() {
    let of = |apart: &str| format!("({apart} emitters: [()])");
    assert_eq!(one(&of("")).apart, None);
    let read = one(&of("apart: (blocks: 4, seconds: 0.25),"));
    let expected = Apart {
        blocks: 4.0,
        seconds: 0.25,
    };
    assert_eq!(read.apart, Some(expected));
    let told = wrong(&of("apart: (blocks: 0, seconds: 11),"));
    assert!(told.contains("`apart.blocks` is 0"), "{told}");
    assert!(told.contains("`apart.seconds` is 11"), "{told}");
}

#[test]
fn a_number_or_two_and_values_over_a_life() {
    let effect = one(r#"(emitters: [(
            count: (2, 4),
            life_s: 3,
            speed: (0.5, 1.5),
            toward: (0, 10, 0),
            size_over_life: [(0.0, 1.0), (0.5, 2.0), (1.0, 0.0)],
            drawn: soft,
            opacity_over_life: [(0.25, 1.0), (1.0, 0.0)],
        )])"#);
    let emitter = &effect.emitters[0];
    assert_eq!(emitter.count, Between::new(2.0, 4.0));
    assert_eq!(emitter.life_s, Between::one(3.0));
    assert_eq!(emitter.speed.at(0.5), 1.0);
    assert_eq!(emitter.toward, Some([0.0, 1.0, 0.0]));
    let size = emitter.size_over_life.as_ref().unwrap();
    assert_eq!(
        [0.0, 0.25, 0.5, 0.75, 1.0].map(|life| size.at(life)),
        [1.0, 1.5, 2.0, 1.0, 0.0]
    );
    let opacity = emitter.opacity_over_life.as_ref().unwrap();
    assert_eq!(
        [0.0, 0.25, 1.0].map(|life| opacity.at(life)),
        [1.0, 1.0, 0.0]
    );
}

/// Every problem of a file is told at once, each where it is.
#[test]
fn every_problem_is_told() {
    let told = wrong(
        r##"(
            seen_from: 1000,
            emitters: [(
                count: (4, 2),
                life_s: 0,
                color: ["red"],
                opacity_over_life: [(0.0, 1.0)],
                at_blocks: through,
                at_contact: ["other"],
                size_over_life: [(0.5, 1.0), (0.5, 2.0)],
                toward: (0, 0, 0),
            ), (per_s: 5)],
            appears: [(per_s: 0, light: (9, 3), over: ["no pack"])],
        )"##,
    );
    for part in [
        "`seen_from` is 1000",
        "`count` is (4, 2)",
        "`life_s` is 0",
        "`color` is `red`",
        "`opacity_over_life` is for",
        "`at_contact`: with `at_blocks: through`",
        "0.5 is not after 0.5",
        "`toward` goes nowhere",
        "emitters[1]: `per_s` needs `lasts_s`",
        "appears[0]: `per_s` is 0",
        "`light` is (9, 3)",
        "`over`: `no pack`",
    ] {
        assert!(told.contains(part), "no `{part}` in:\n{told}");
    }
}

#[test]
fn an_unknown_effect_or_one_without_end_is_refused() {
    let told = wrong(r#"(emitters: [(at_end: ["nowhere"])])"#);
    assert!(
        told.contains("no loaded pack has the effect `a:nowhere`"),
        "{told}"
    );
    let told = said(load(&[(
        A,
        &[
            ("one.ron", r#"(emitters: [(at_end: ["two"])])"#),
            ("two.ron", r#"(emitters: [(at_contact: ["one"])])"#),
            ("three.ron", r#"(emitters: [(at_end: ["one"])])"#),
        ],
        &[],
    )]));
    assert!(told.contains("start each other without end"), "{told}");
    // A pack names those of the packs it needs alone.
    let told = said(load(&[
        (
            A,
            &[("one.ron", r#"(emitters: [(at_end: ["b:two"])])"#)],
            &[],
        ),
        (B, &[("two.ron", PLAIN)], &[]),
    ]));
    assert!(told.contains("does not depend on `b`"), "{told}");
}

/// A pack changes another's effect wherever it is named; two of them cannot.
#[test]
fn an_effect_takes_the_place_of_another() {
    let own = r#"(replaces: "a:one", seen_from: 64, emitters: [()])"#;
    let read = load(&[
        (A, &[("one.ron", PLAIN)], &[]),
        (B, &[("mine.ron", own)], &[]),
    ])
    .unwrap();
    assert_eq!(read.effects["a:one"].seen_from, 64.0);
    assert_eq!(read.effects["a:one"].name, "b:mine");
    assert_eq!(read.effects["b:mine"].seen_from, 64.0);
    let told = said(load(&[
        (A, &[("one.ron", PLAIN)], &[]),
        (B, &[("mine.ron", own), ("other.ron", own)], &[]),
    ]));
    assert!(told.contains("only one may"), "{told}");
}

/// A block that says nothing has the engine pack's, one that says `[]` has none.
#[test]
fn a_block_has_its_own_or_the_usual() {
    let looks: Files<'_> = &[
        (
            "own.ron",
            r#"(textures: all("x"), particles: (broken: ["one"], struck: []))"#,
        ),
        ("plain.ron", r#"(textures: all("x"))"#),
    ];
    let usual: Files<'_> = &[
        ("broken.ron", "(seen_from: 8, emitters: [()])"),
        ("struck.ron", PLAIN),
    ];
    let read = load(&[(ENGINE, usual, &[]), (A, &[("one.ron", PLAIN)], looks)]).unwrap();
    let seen = |block: &str, event| {
        let started = read.at(block, event);
        started
            .iter()
            .map(|effect| effect.seen_from)
            .collect::<Vec<_>>()
    };
    assert_eq!(seen("a:own", BlockEvent::Broken), [32.0]);
    assert_eq!(seen("a:plain", BlockEvent::Broken), [8.0]);
    assert!(seen("a:own", BlockEvent::Struck).is_empty());
    assert_eq!(seen("a:plain", BlockEvent::Struck), [32.0]);
    // No effect of that name at all: nothing.
    assert!(seen("a:plain", BlockEvent::Placed).is_empty());
}

#[test]
fn what_a_block_says_wrong_is_told_with_its_line() {
    let look = "(\n    textures: all(\"x\"),\n    particles: (given_off: [(effect: \"gone\", per_s: 0, \
                needs: [(side: inside, of: [], within: 9)])]),\n)";
    let told = said(load(&[(A, &[], &[("own.ron", look)])]));
    for part in [
        "a/assets/blocks/own.ron:3: particles.given_off[0]",
        "`per_s` is 0",
        "`side` is a side, not `inside`",
        "`within` is 9",
        "`of`: expected the names of blocks",
        "no loaded pack has the effect `a:gone`",
    ] {
        assert!(told.contains(part), "no `{part}` in:\n{told}");
    }
}

/// The entries of the states they are for, with the point turned as the block is and the blocks they
/// need as this registry numbers them.
#[test]
fn what_is_given_off_follows_the_state() {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "lamp.ron",
            r#"(
                color: (1, 2, 3),
                properties: { "lit": bool },
                components: [orientable(family: horizontal)],
            )"#,
        ),
        ("wet.ron", "(color: (1, 2, 3))"),
    ];
    let registry = load_engine_pack(ENGINE_DIR, ENGINE, &files).unwrap();
    let look = r#"(textures: all("x"), particles: (given_off: [(
        effect: "one", per_s: 2, from: bottom, point: (8, 12, 2), when: { "lit": true },
        needs: [(side: top, of: ["mossholm:wet", "elsewhere:gone"], within: 2)],
    )]))"#;
    let read = load(&[(ENGINE, &[("one.ron", PLAIN)], &[("lamp.ron", look)])]).unwrap();
    let given = read.given_off(&registry);
    let lit: Vec<BlockId> = given.keys().copied().collect();
    assert_eq!(lit.len(), 4, "the lit states alone: {lit:?}");
    let mut points = Vec::new();
    for (id, given) in &given {
        assert!(registry.state_key(*id).unwrap().contains("lit=true"));
        let [one] = given.as_slice() else {
            panic!("{given:?}");
        };
        assert_eq!(
            (one.per_s, one.open, one.faces),
            (2.0, true, [Face::NegY].as_slice())
        );
        let wet = registry.id_of("mossholm:wet").unwrap();
        assert_eq!(one.needs[0].of.iter().copied().collect::<Vec<_>>(), [wet]);
        assert_eq!(one.needs[0].within, 2);
        points.push(one.point.unwrap());
    }
    // Two sixteenths from a side, each way the block faces.
    for expected in [
        [0.5, 0.75, 0.125],
        [0.5, 0.75, 0.875],
        [0.125, 0.75, 0.5],
        [0.875, 0.75, 0.5],
    ] {
        assert!(points.contains(&expected), "{expected:?} not in {points:?}");
    }
}

#[test]
fn an_hour_past_midnight() {
    let appears = |hours| Appears {
        per_s: 1.0,
        within: 16.0,
        biomes: Vec::new(),
        weathers: Vec::new(),
        hours,
        sky: SkyOver::Any,
        light: (0, 15),
        over: Vec::new(),
        under: Vec::new(),
        in_fluid: None,
    };
    let night = appears(Some((20.0, 5.0)));
    assert_eq!(
        [19.0, 20.0, 0.0, 4.9, 5.0].map(|hour| night.at_hour(hour)),
        [false, true, true, true, false]
    );
    let day = appears(Some((8.0, 18.0)));
    assert_eq!(
        [7.0, 8.0, 18.0].map(|hour| day.at_hour(hour)),
        [false, true, false]
    );
    assert!(appears(None).at_hour(3.0));
}

#[test]
fn a_picture_holds_its_images_side_by_side() {
    assert_eq!(picture_problem(32, 8, 4), None);
    assert!(picture_problem(32, 16, 4).is_some());
    assert!(picture_problem(65, 65, 1).is_some());
    assert!(picture_problem(0, 0, 1).is_some());
}

/// What the content report says once `new`, of another pack, takes the place of `old`.
fn replaced_notes(old: &str, new: &str) -> Vec<String> {
    let new = new.replacen('(', r#"(replaces: "a:one", "#, 1);
    load(&[
        (A, &[("one.ron", old)], &[]),
        (B, &[("own.ron", &new)], &[]),
    ])
    .unwrap()
    .notes()
}

/// A pulse at once replaced by smoke that comes late is told, however few particles it gives; another warning as good,
/// drawn otherwise, is not.
#[test]
fn a_warning_seen_later_or_less_is_told() {
    let pulse = "(matters: warning, emitters: [(count: 20, life_s: 0.5)])";
    let ring = "(matters: warning, emitters: [(count: 1, life_s: 0.4, size: 2.0)])";
    assert!(replaced_notes(pulse, ring).is_empty());
    let late = "(matters: warning, emitters: [(count: 30, delay_s: 0.8, life_s: 1.0)])";
    assert_eq!(
        replaced_notes(pulse, late),
        [
            "effect `b:own` takes the place of the warning `a:one`, and is seen after 0.80 s, not 0.00"
        ]
    );
    // It is there at once, but shows nothing before half its life.
    let fades = "(matters: warning, emitters: [(drawn: soft, life_s: 2.0, opacity_over_life: [(0, 0), (1, 0.5)])])";
    assert!(replaced_notes(pulse, fades)[0].ends_with("is seen after 1.00 s, not 0.00"));
    let less = "(seen_from: 8, emitters: [(count: (0, 1), life_s: 0.1)])";
    assert_eq!(
        replaced_notes(pulse, less),
        [
            "effect `b:own` takes the place of the warning `a:one`, and is no `warning`: it gives way when there are too many particles, is never seen, lasts 0.10 s, not 0.50, is seen from 8 blocks, not 32"
        ]
    );
    // What is no warning may become anything.
    assert!(replaced_notes("(emitters: [(count: 9)])", less).is_empty());
}
