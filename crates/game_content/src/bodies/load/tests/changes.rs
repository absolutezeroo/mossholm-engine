//! What packs change of the bodies of others: what it comes to, and every way it is refused.

use super::*;

/// A pack of a test: what it depends on, the rest of its manifest, and its files.
#[derive(Clone, Copy, Default)]
struct Mod<'a> {
    id: &'a str,
    needs: &'a [&'a str],
    rest: &'a str,
    bodies: &'a [(&'a str, &'a str)],
    changes: &'a [(&'a str, &'a str)],
}

/// The pack whose bodies the others change: the one players get, one that is based on another, and that one.
const GAME: Mod<'static> = Mod {
    id: "game",
    needs: &[],
    rest: r#"game: true, player_body: "player""#,
    bodies: &[
        (
            "foal.ron",
            r#"(based_on: "game:horse", height: 1, eyes: 0.9, walk: (speed: 2))"#,
        ),
        (
            "horse.ron",
            "(height: 2, eyes: 1.9, walk: (speed: 3, sprint: 2), postures: (sneaking: (height: 1.5, eyes: 1.25)))",
        ),
        ("player.ron", "()"),
    ],
    changes: &[],
};

/// A pack `id` that depends on the game and changes its bodies as `changes` says.
fn changing<'a>(id: &'a str, changes: &'a [(&'a str, &'a str)]) -> Mod<'a> {
    Mod {
        id,
        needs: &["game"],
        changes,
        ..Mod::default()
    }
}

fn load_mods(mods: &[Mod<'_>]) -> Result<LoadedBodies, LoadError> {
    let manifests: Vec<PackManifest> = (mods.iter())
        .map(|one| {
            let needs: Vec<String> = (one.needs.iter())
                .map(|id| format!(r#"(id: "{id}", version: "*")"#))
                .collect();
            manifest(
                one.id,
                &format!("depends: [{}], {}", needs.join(", "), one.rest),
            )
        })
        .collect();
    let sources: Vec<BodySource<'_, &str>> = (manifests.iter().zip(mods))
        .map(|(manifest, one)| BodySource {
            dir: one.id,
            manifest,
            files: one.bodies,
            changes: one.changes,
        })
        .collect();
    load_bodies(&sources)
}

fn told(mods: &[Mod<'_>]) -> Vec<String> {
    faults(load_mods(mods).map(|loaded| loaded.bodies))
}

/// Only what a change says is changed, inside a part and inside a posture too, and what a body leaves to the engine may be
/// said by it.
#[test]
fn a_change_says_some_fields_and_leaves_the_others() {
    const CHANGE: &str = "(bodies: [\"game:horse\"], changes: (reach: 2, walk: (speed: 5), postures: (sneaking: (eyes: 1))))";
    let plain = load_mods(&[GAME]).unwrap();
    let mods = [GAME, changing("fast", &[("horse.ron", CHANGE)])];
    let loaded = load_mods(&mods).unwrap();
    let mut expected = body(&plain.bodies, "game:horse");
    expected.reach = Some(2 * U);
    expected.walk.speed = Some(5000);
    expected.postures.sneaking = Some(BodyPosture {
        half_width: None,
        height: Some(3 * U / 2),
        eyes: Some(U),
    });
    assert_eq!(body(&loaded.bodies, "game:horse"), expected);
    // The others are as they were, in the same places.
    assert_eq!(
        body(&loaded.bodies, "game:player"),
        body(&plain.bodies, "game:player")
    );
    let names = |loaded: &LoadedBodies| -> Vec<String> {
        let bodies = loaded.bodies.iter();
        bodies.map(|(name, _)| name.to_owned()).collect()
    };
    assert_eq!(names(&loaded), names(&plain));
}

/// A body has the change of the one it is based on, but for what its own file says.
#[test]
fn what_is_based_on_a_changed_body_has_the_change_unless_it_says_otherwise() {
    const CHANGE: &str = r#"(bodies: ["game:horse"], changes: (walk: (speed: 5, sprint: 3)))"#;
    const OF_FOAL: &str = r#"(bodies: ["game:foal"], changes: (walk: (sprint: 1.5)))"#;
    let own = Mod {
        bodies: &[(
            "mule.ron",
            r#"(based_on: "game:horse", walk: (sprint: 1.25))"#,
        )],
        ..changing("fast", &[("horse.ron", CHANGE)])
    };
    let loaded = load_mods(&[GAME, own]).unwrap();
    let walk = |loaded: &LoadedBodies, name: &str| {
        let walk = body(&loaded.bodies, name).walk;
        (walk.speed, walk.sprint)
    };
    assert_eq!(walk(&loaded, "game:horse"), (Some(5000), Some(3000)));
    assert_eq!(walk(&loaded, "game:foal"), (Some(2000), Some(3000)));
    assert_eq!(walk(&loaded, "fast:mule"), (Some(5000), Some(1250)));
    // Who changed each is kept, for whoever says what is wrong of it.
    let by = vec!["fast/body_changes/horse.ron".to_owned()];
    let changed =
        ["fast:mule", "game:foal", "game:horse"].map(|name| (name.to_owned(), by.clone()));
    assert_eq!(loaded.changed_by, BTreeMap::from(changed));

    // One of its own goes before that of the body it is based on, and the two are no clash.
    let foals = changing("young", &[("foal.ron", OF_FOAL)]);
    let loaded = load_mods(&[GAME, own, foals]).unwrap();
    assert_eq!(walk(&loaded, "game:foal"), (Some(2000), Some(1500)));
    assert_eq!(walk(&loaded, "game:horse"), (Some(5000), Some(3000)));
    assert_eq!(
        loaded.changed_by["game:foal"],
        ["young/body_changes/foal.ron", "fast/body_changes/horse.ron"]
    );
}

/// How far a body is heard is changed as its other fields are, one at a time, by a file that says nothing else too; what
/// both sides hold of it is not moved by it. Two files that say it otherwise clash.
#[test]
fn the_noise_of_a_body_is_changed_as_the_rest_of_it() {
    let horse = r#"(bodies: ["game:horse"], changes: (noise: (step: 2, run: 30)))"#;
    let foal = r#"(bodies: ["game:foal"], changes: (noise: (run: 4.5)))"#;
    let its = [("foal.ron", foal), ("horse.ron", horse)];
    let loud = changing("loud", &its);
    let loaded = load_mods(&[GAME, loud]).unwrap();
    let noise = |step, run| BodyNoise {
        step: Some(step),
        run: Some(run),
        work: None,
    };
    let expected = [
        ("game:foal".to_owned(), noise(2 * U, 4 * U + U / 2)),
        ("game:horse".to_owned(), noise(2 * U, 30 * U)),
    ];
    assert_eq!(loaded.noises, BodyNoises::from(expected));
    assert_eq!(loaded.bodies, load_mods(&[GAME]).unwrap().bodies);

    let quiet =
        r#"(bodies: ["game:horse"], changes: (noise: (step: 1, run: 30), walk: (speed: 5)))"#;
    let its = [("horse.ron", quiet)];
    let quiet = changing("quiet", &its);
    let faults = told(&[GAME, loud, quiet]);
    assert_eq!(faults.len(), 1, "{faults:#?}");
    assert!(
        faults[0].contains("`noise.step` of `game:horse`"),
        "{faults:#?}"
    );
    let far = r#"(bodies: ["game:horse"], changes: (noise: (work: 49)))"#;
    let faults = told(&[GAME, changing("far", &[("horse.ron", far)])]);
    assert_eq!(
        faults,
        ["far/body_changes/horse.ron: `changes`: `noise.work` is 49, outside 0 to 48"]
    );
}

/// The body that the game gives players is one like the others: it is changed, and they still have it.
#[test]
fn the_players_body_is_changed_too() {
    let change = r#"(bodies: ["game:player"], changes: (jump: (height: 2)))"#;
    let loaded = load_mods(&[GAME, changing("light", &[("player.ron", change)])]).unwrap();
    let players = usize::from(loaded.bodies.players().unwrap());
    let (name, body) = loaded.bodies.iter().nth(players).unwrap();
    assert_eq!(name, "game:player");
    let expected = Body {
        jump: BodyJump {
            height: Some(2 * U),
            ..BodyJump::default()
        },
        ..Body::default()
    };
    assert_eq!(*body, expected);
}

/// Two packs change one body: what each says holds, one field that both say alike is no clash, whatever the order.
#[test]
fn two_packs_change_one_body() {
    let fast = changing(
        "fast",
        &[(
            "a.ron",
            r#"(bodies: ["game:horse"], changes: (walk: (speed: 5), feels: (slip: 0.5)))"#,
        )],
    );
    let high = changing(
        "high",
        &[(
            "a.ron",
            r#"(bodies: ["game:horse", "game:player"], changes: (jump: (height: 3), feels: (slip: 0.500)))"#,
        )],
    );
    let loaded = load_mods(&[GAME, fast, high]).unwrap();
    let horse = body(&loaded.bodies, "game:horse");
    assert_eq!(horse.walk.speed, Some(5000));
    assert_eq!(horse.jump.height, Some(3 * U));
    assert_eq!(horse.feels.slip, Some(500));
    assert_eq!(load_mods(&[high, GAME, fast]).unwrap(), loaded);
    assert_eq!(load_mods(&[fast, high, GAME]).unwrap(), loaded);
}

/// One field that two say otherwise is refused with both files, in every order; of two files of one pack too.
#[test]
fn two_changes_of_one_field_are_refused_with_both_files() {
    let speed = |speed: &str| {
        format!(r#"(bodies: ["game:horse"], changes: (walk: (speed: {speed}, sneak: 0.5)))"#)
    };
    let (five, six) = (speed("5"), speed("6"));
    let (fast, faster) = ([("a.ron", five.as_str())], [("b.ron", six.as_str())]);
    let (fast, faster) = (changing("fast", &fast), changing("faster", &faster));
    let refused = [
        "faster/body_changes/b.ron: `walk.speed` of `game:horse` is changed by fast/body_changes/a.ron too, otherwise: one must leave it, or its pack depend on the other's",
    ];
    assert_eq!(told(&[GAME, fast, faster]), refused);
    assert_eq!(told(&[faster, GAME, fast]), refused);

    let both = [("a.ron", five.as_str()), ("b.ron", six.as_str())];
    let faults = told(&[GAME, changing("fast", &both)]);
    assert_eq!(faults.len(), 1, "{faults:#?}");
    assert!(
        faults[0].contains("fast/body_changes/a.ron")
            && faults[0].contains("fast/body_changes/b.ron"),
        "{faults:#?}"
    );

    // All that the two disagree on is told at once, a value that no number holds too.
    let guard = |guard: &str| {
        format!(
            r#"(bodies: ["game:horse"], changes: (can: (swim: {}), walk: (edge_guard: {guard})))"#,
            guard == "never"
        )
    };
    let (never, always) = (guard("never"), guard("always"));
    let faults = told(&[
        GAME,
        changing("fast", &[("a.ron", never.as_str())]),
        changing("high", &[("a.ron", always.as_str())]),
    ]);
    assert_eq!(faults.len(), 1, "{faults:#?}");
    assert!(
        faults[0].contains("`can.swim`, `walk.edge_guard` of `game:horse`"),
        "{faults:#?}"
    );
}

/// The pack that depends on the other has the last word, by the pack between them too, whatever its name and the order.
#[test]
fn a_pack_that_depends_on_the_other_has_the_last_word() {
    let speed =
        |speed: u32| format!(r#"(bodies: ["game:horse"], changes: (walk: (speed: {speed})))"#);
    let (five, six) = (speed(5), speed(6));
    let (first, last) = ([("a.ron", five.as_str())], [("a.ron", six.as_str())]);
    let first = changing("zebra", &first);
    let between = Mod {
        id: "middle",
        needs: &["zebra"],
        ..Mod::default()
    };
    let last = Mod {
        needs: &["game", "middle"],
        ..changing("ant", &last)
    };
    for mods in [
        [GAME, first, between, last],
        [last, between, first, GAME],
        [between, last, GAME, first],
    ] {
        let loaded = load_mods(&mods).unwrap();
        assert_eq!(body(&loaded.bodies, "game:horse").walk.speed, Some(6000));
    }
}

/// Every fault of every file at once, each at its file.
#[test]
fn what_is_wrong_of_a_change_is_told_where_it_is() {
    let broken = Mod {
        id: "broken",
        bodies: &[("typo.ron", "(heigth: 1)")],
        ..Mod::default()
    };
    let faults = told(&[
        GAME,
        broken,
        Mod {
            needs: &["game", "broken"],
            bodies: &[("own.ron", "()")],
            ..changing(
                "odd",
                &[
                    ("Bad Name.ron", "()"),
                    (
                        "based.ron",
                        r#"(bodies: ["game:horse"], changes: (based_on: "game:player"))"#,
                    ),
                    ("empty.ron", r#"(bodies: ["game:horse"], changes: ())"#),
                    (
                        "fast.ron",
                        r#"(bodies: ["game:horse"], changes: (walk: (speed: 40), jump: (height: 9)))"#,
                    ),
                    (
                        "ghost.ron",
                        r#"(bodies: ["game:nobody"], changes: (height: 2))"#,
                    ),
                    ("nobody.ron", "(bodies: [], changes: (reach: 2))"),
                    (
                        "own.ron",
                        r#"(bodies: ["own", "odd:own"], changes: (height: 2))"#,
                    ),
                    (
                        "stranger.ron",
                        r#"(bodies: ["other:thing"], changes: (height: 2))"#,
                    ),
                    (
                        "typo.ron",
                        "(\n    bodies: [\"game:horse\"],\n    change: (),\n)",
                    ),
                    // Not at fault: the file of that body is there.
                    (
                        "unread.ron",
                        r#"(bodies: ["broken:typo"], changes: (height: 2))"#,
                    ),
                ],
            )
        },
    ]);
    let at = |file: &str| -> Vec<&str> {
        let place = format!("odd/body_changes/{file}");
        let faults = faults.iter().map(String::as_str);
        faults.filter(|fault| fault.contains(&place)).collect()
    };
    assert_eq!(at("Bad Name.ron").len(), 1, "{faults:#?}");
    for (file, count, says) in [
        ("based.ron", 1, "`changes.based_on`"),
        ("empty.ron", 1, "it says nothing"),
        ("fast.ron", 2, "`changes`: `"),
        ("ghost.ron", 1, "no pack has the body `game:nobody`"),
        ("nobody.ron", 1, "`bodies`: 0 entries, expected 1 to 64"),
        ("own.ron", 2, "`odd:own` is of this pack itself"),
        ("stranger.ron", 1, "does not depend on `other`"),
        ("typo.ron:3", 1, "change"),
        ("unread.ron", 0, ""),
    ] {
        let faults = at(file);
        assert_eq!(faults.len(), count, "{file}: {faults:#?}");
        assert!(
            faults.iter().all(|fault| fault.contains(says)),
            "{file}: {faults:#?}"
        );
    }
}

/// Past its bounds, nothing of it is read: neither too many files nor one that is too long.
#[test]
fn what_a_pack_may_change_is_bounded() {
    let change = r#"(bodies: ["game:horse"], changes: (reach: 2))"#;
    let names: Vec<String> = (0..=256).map(|at| format!("c{at}.ron")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), change)).collect();
    assert!(load_mods(&[GAME, changing("many", &files[..256])]).is_ok());
    assert_eq!(
        told(&[GAME, changing("many", &files)]),
        ["body_changes: 257 files, at most 256"]
    );
    let long = format!("{change}{}", " ".repeat(MAX_BODY_FILE_BYTES));
    let faults = told(&[GAME, changing("long", &[("a.ron", long.as_str())])]);
    assert_eq!(faults.len(), 1, "{faults:#?}");
    let whom = vec![r#""game:horse""#; 65].join(", ");
    let crowd = format!("(bodies: [{whom}], changes: (reach: 2))");
    let faults = told(&[GAME, changing("crowd", &[("a.ron", crowd.as_str())])]);
    assert_eq!(faults.len(), 1, "{faults:#?}");
}

/// The snapshot carries the bodies as they are once changed, and nothing of who changed them: without changes, the very
/// same bytes, and with some, those of a pack that says the same of its own.
#[test]
fn a_snapshot_carries_the_changed_bodies_and_nothing_more() {
    let bytes = |mods: &[Mod<'_>]| {
        let mut out = Vec::new();
        crate::content_hash::encode_bodies(&load_mods(mods).unwrap().bodies, &mut out);
        out
    };
    let plain = bytes(&[GAME]);
    // A pack that changes nothing.
    assert_eq!(bytes(&[GAME, changing("idle", &[])]), plain);
    let change = r#"(bodies: ["game:player"], changes: (height: 2, eyes: 1.75))"#;
    let changed = bytes(&[GAME, changing("tall", &[("player.ron", change)])]);
    assert_ne!(changed, plain);
    let [foal, horse, _] = GAME.bodies else {
        panic!("three bodies");
    };
    let own = [*foal, *horse, ("player.ron", "(height: 2, eyes: 1.75)")];
    let own = Mod {
        bodies: &own,
        ..GAME
    };
    assert_eq!(bytes(&[own]), changed);
}
