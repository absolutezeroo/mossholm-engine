use game_voxel::SUB_BLOCK_UNITS as U;

use super::*;
use crate::pack::parse_manifest;

mod changes;

fn manifest(id: &str, rest: &str) -> PackManifest {
    parse_manifest(&format!(
        r#"(id: "{id}", version: "1.0.0", api_version: 1, {rest})"#
    ))
    .unwrap()
}

/// The bodies of packs given as `(id, the rest of the manifest, files)`.
fn load(packs: &[(&str, &str, &[(&str, &str)])]) -> Result<PackBodies, LoadError> {
    load_all(packs).map(|loaded| loaded.bodies)
}

/// The same, with their noises.
fn load_all(packs: &[(&str, &str, &[(&str, &str)])]) -> Result<LoadedBodies, LoadError> {
    let manifests: Vec<PackManifest> = packs
        .iter()
        .map(|(id, rest, _)| manifest(id, rest))
        .collect();
    let sources: Vec<BodySource<'_, &str>> = manifests
        .iter()
        .zip(packs)
        .map(|(manifest, (id, _, files))| BodySource {
            dir: id,
            manifest,
            files,
            changes: &[],
        })
        .collect();
    load_bodies(&sources)
}

fn one(files: &[(&str, &str)]) -> Result<PackBodies, LoadError> {
    load(&[("game", "game: true", files)])
}

fn body(bodies: &PackBodies, name: &str) -> Body {
    *bodies.iter().find(|(one, _)| *one == name).unwrap().1
}

fn faults(result: Result<PackBodies, LoadError>) -> Vec<String> {
    let Err(LoadError::Invalid(errors)) = result else {
        panic!("{result:?}");
    };
    errors.iter().map(ToString::to_string).collect()
}

#[test]
fn an_empty_file_is_the_engines_body() {
    let bodies = one(&[("plain.ron", "()")]).unwrap();
    assert_eq!(body(&bodies, "game:plain"), Body::default());
    assert_eq!(bodies.players(), None);
    assert_eq!(one(&[]).unwrap(), PackBodies::default());
}

/// What an author writes, in the units of the engine.
#[test]
fn a_file_is_read_in_its_authors_units() {
    let bodies = one(&[(
        "tall.ron",
        r#"(
            width: 0.75, height: 2.5, eyes: 2.25, reach: 6,
            postures: (sneaking: (height: 1.5, eyes: 1.25), swimming: (width: 0.5)),
            walk: (speed: 4.31, sneak: 0.3, half_life_ms: 60, step_up: 1, edge_guard: sneaking),
            jump: (height: 1.25, min_height: 0.5),
            fall: (gravity: 27.7, falling: 1.5),
            swim: (sink: -0.25),
            feels: (slip: 0),
            can: (fly: false, cling: true),
            cling: (speed: 2.5, sprint: 1.6),
        )"#,
    )])
    .unwrap();
    let expected = Body {
        half_width: Some(3 * U / 8),
        height: Some(5 * U / 2),
        eyes: Some(9 * U / 4),
        reach: Some(6 * U),
        postures: BodyPostures {
            sneaking: Some(BodyPosture {
                height: Some(3 * U / 2),
                eyes: Some(5 * U / 4),
                ..BodyPosture::default()
            }),
            swimming: Some(BodyPosture {
                half_width: Some(U / 4),
                ..BodyPosture::default()
            }),
            flying: None,
        },
        walk: BodyWalk {
            speed: Some(4310),
            sneak: Some(300),
            half_life_ms: Some(60),
            step_up: Some(U),
            edge_guard: Some(crate::bodies::EdgeGuard::Sneaking),
            ..BodyWalk::default()
        },
        jump: BodyJump {
            height: Some(5 * U / 4),
            min_height: Some(U / 2),
            ..BodyJump::default()
        },
        fall: BodyFall {
            gravity: Some(27_700),
            falling: Some(1500),
            ..BodyFall::default()
        },
        swim: BodySwim {
            sink: Some(-250),
            ..BodySwim::default()
        },
        feels: BodyFeels {
            slip: Some(0),
            ..BodyFeels::default()
        },
        can: BodyCan {
            fly: Some(false),
            cling: Some(true),
            ..BodyCan::default()
        },
        cling: BodyCling {
            speed: Some(2500),
            sprint: Some(1600),
        },
        ..Body::default()
    };
    assert_eq!(body(&bodies, "game:tall"), expected);
}

/// The nearest file wins, field by field, inside a posture too.
#[test]
fn a_body_says_only_what_differs_from_the_one_it_is_based_on() {
    let bodies = load(&[
        (
            "game",
            "game: true",
            &[
                (
                    "base.ron",
                    "(height: 2, walk: (speed: 5, sprint: 2), postures: (sneaking: (height: 1, \
                     eyes: 0.75)))",
                ),
                (
                    "child.ron",
                    r#"(based_on: "game:base", walk: (speed: 3), postures: (sneaking: (eyes: 0.5)))"#,
                ),
            ],
        ),
        (
            "addon",
            r#"depends: [(id: "game", version: "^1")]"#,
            &[("grandchild.ron", r#"(based_on: "game:child", height: 3)"#)],
        ),
    ])
    .unwrap();
    // Sorted by name, whatever the packs' order.
    let names: Vec<&str> = bodies.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["addon:grandchild", "game:base", "game:child"]);
    let last = body(&bodies, "addon:grandchild");
    assert_eq!(last.height, Some(3 * U));
    assert_eq!(
        (last.walk.speed, last.walk.sprint),
        (Some(3000), Some(2000))
    );
    let sneaking = last.postures.sneaking.unwrap();
    assert_eq!((sneaking.height, sneaking.eyes), (Some(U), Some(U / 2)));
}

/// How far it is heard goes from one body to those based on it, a field at a time, and is no part of what clients are
/// given.
#[test]
fn the_noise_of_a_body_is_read_beside_it() {
    let files: &[(&str, &str)] = &[
        ("quiet.ron", "(noise: (step: 0, run: 4.5))"),
        ("loud.ron", r#"(based_on: "game:quiet", noise: (run: 48))"#),
        ("plain.ron", "()"),
    ];
    let loaded = load_all(&[("game", "game: true", files)]).unwrap();
    let noise = |step, run| BodyNoise {
        step: Some(step),
        run: Some(run),
        work: None,
    };
    let expected = [
        ("game:loud".to_owned(), noise(0, 48 * U)),
        ("game:quiet".to_owned(), noise(0, 4 * U + U / 2)),
    ];
    assert_eq!(loaded.noises, BodyNoises::from(expected));
    assert_eq!(body(&loaded.bodies, "game:quiet"), Body::default());
    let found = faults(one(&[("deafening.ron", "(noise: (step: -1, work: 48.1))")]));
    let file = "game/bodies/deafening.ron";
    assert_eq!(
        found,
        [
            format!("{file}: `noise.step` is -1, outside 0 to 48"),
            format!("{file}: `noise.work` is 48.1, outside 0 to 48"),
        ]
    );
}

#[test]
fn the_game_pack_names_the_players_body() {
    let files: &[(&str, &str)] = &[("a.ron", "()"), ("player.ron", "(height: 2)")];
    let named = |name: &str| {
        let rest = format!(r#"game: true, player_body: "{name}""#);
        load(&[("game", &rest, files)])
    };
    assert_eq!(named("player").unwrap().players(), Some(1));
    assert_eq!(
        faults(named("ghost")),
        ["game/pack.ron: `player_body: \"ghost\"`: the pack has no `bodies/ghost.ron`"]
    );
}

/// Every fault of every file at once, each at its file.
#[test]
fn what_is_wrong_is_told_where_it_is() {
    let faults = faults(one(&[
        ("Bad Name.ron", "()"),
        ("far.ron", r#"(based_on: "other:thing")"#),
        ("fast.ron", "(walk: (speed: 40), jump: (height: 9))"),
        ("ghost.ron", r#"(based_on: "game:nobody")"#),
        ("infinite.ron", "(height: inf)"),
        ("nameless.ron", r#"(based_on: "nobody")"#),
        ("typo.ron", "(\n    walk: (sped: 4),\n)"),
        // Not at fault: the file it names is there.
        ("child.ron", r#"(based_on: "game:typo")"#),
    ]));
    let at = |file: &str| {
        faults
            .iter()
            .filter(|fault| fault.contains(&format!("game/bodies/{file}")))
            .count()
    };
    assert_eq!(at("Bad Name.ron"), 1, "{faults:#?}");
    assert_eq!(at("fast.ron"), 2, "{faults:#?}");
    assert_eq!(at("infinite.ron"), 1, "{faults:#?}");
    assert_eq!(at("typo.ron:2"), 1, "{faults:#?}");
    assert_eq!(at("child.ron"), 0, "{faults:#?}");
    // Out of reach, or no name: and then not there either.
    for file in ["far.ron", "ghost.ron", "nameless.ron"] {
        assert!(at(file) >= 1, "{file}: {faults:#?}");
    }
}

/// Told once, at the first of them; a body based on one that goes round is not at fault.
#[test]
fn bodies_based_on_each_other_are_refused_once() {
    let round = faults(one(&[
        ("a.ron", r#"(based_on: "game:b")"#),
        ("b.ron", r#"(based_on: "game:c")"#),
        ("c.ron", r#"(based_on: "game:b")"#),
        ("self.ron", r#"(based_on: "game:self")"#),
    ]));
    assert_eq!(
        round,
        [
            "game/bodies/b.ron: bodies based on each other: game:b > game:c > game:b",
            "game/bodies/self.ron: bodies based on each other: game:self > game:self",
        ]
    );
}

#[test]
fn a_name_too_long_is_told_at_its_file() {
    let file = format!(
        "{}.ron",
        "a".repeat(game_voxel::registry::MAX_BLOCK_NAME_LEN)
    );
    let faults = faults(one(&[(&file, "()")]));
    assert_eq!(faults.len(), 1, "{faults:#?}");
    assert!(
        faults[0].starts_with(&format!("game/bodies/{file}: the body's name")),
        "{faults:#?}"
    );
}

#[test]
fn a_file_too_long_is_not_parsed() {
    let long = format!("(){}", " ".repeat(MAX_BODY_FILE_BYTES));
    assert_eq!(faults(one(&[("long.ron", &long)])).len(), 1);
}

/// What a snapshot may bring: only what `load_bodies` could have made.
#[test]
fn a_list_of_bodies_is_checked_whoever_made_it() {
    let list = |names: &[&str]| {
        names
            .iter()
            .map(|name| ((*name).to_owned(), Body::default()))
            .collect::<Vec<_>>()
    };
    assert!(PackBodies::new(list(&["a:a", "a:b"]), Some(1)).is_ok());
    assert_eq!(
        PackBodies::new(list(&["a:a", "a:b"]), Some(2)),
        Err(PackBodiesError::Players(2))
    );
    for twice in [["a:b", "a:a"], ["a:a", "a:a"]] {
        assert_eq!(
            PackBodies::new(list(&twice), None),
            Err(PackBodiesError::Order("a:a".to_owned()))
        );
    }
    for name in ["", "a", "A:b", "a:b:c"] {
        assert_eq!(
            PackBodies::new(list(&[name]), None),
            Err(PackBodiesError::Name(name.to_owned()))
        );
    }
    let many = vec![("a:a".to_owned(), Body::default()); MAX_BODIES + 1];
    assert_eq!(
        PackBodies::new(many, None),
        Err(PackBodiesError::TooMany(MAX_BODIES + 1))
    );
    let wild = Body {
        height: Some(i32::MAX),
        ..Body::default()
    };
    assert!(matches!(
        PackBodies::new(vec![("a:a".to_owned(), wild)], None),
        Err(PackBodiesError::Range { .. })
    ));
}
