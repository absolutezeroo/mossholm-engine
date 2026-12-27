use super::*;
use crate::test_support::shipped_with;

const PLAIN: &str = "(color: (1, 1, 1))";

/// A block of `components` that also has the property `on`.
fn switched(components: &str) -> String {
    format!("(color: (1, 1, 1), properties: {{ \"on\": bool }}, components: [\n  {components},\n])")
}

fn load(files: &[(&str, &str)]) -> crate::blocks::LoadedPacks {
    shipped_with(files).unwrap_or_else(|error| panic!("{error}"))
}

/// Each state wants to be out or back and knows its side, and what a file leaves out takes its
/// ordinary value.
#[test]
fn a_mover_is_read_state_by_state() {
    let ram = switched(
        r#"orientable(family: horizontal),
           pushes(when: { "on": true }, direction: right, reach: 3, strength: 20, pulls: true,
                  head: "mossholm_survival:plate", shaft: "mossholm_survival:rod",
                  delay_ms: 50, step_ms: 200)"#,
    );
    let press = switched(r#"pushes(when: { "on": [true] })"#);
    let loaded = load(&[
        ("ram.ron", &ram),
        ("press.ron", &press),
        ("plate.ron", PLAIN),
        ("rod.ron", PLAIN),
    ]);
    let rule = |name: &str| &loaded.rules.pushes.pushers[&format!("mossholm_survival:{name}")];
    let state = |name: &str, key: &str| {
        let full = format!("mossholm_survival:{name}[{key}]");
        let id = loaded.registry.id_of(&full).expect("a state");
        rule(name).states[usize::from(loaded.registry.state_index(id).expect("its index"))]
    };
    // North turns nothing: its right is east; facing east, south.
    assert_eq!(
        state("ram", "extended=0,facing=north,on=true"),
        PusherState {
            extended: 0,
            wanted: 3,
            toward: Face::PosX,
        }
    );
    assert_eq!(
        state("ram", "extended=2,facing=east,on=false"),
        PusherState {
            extended: 2,
            wanted: 0,
            toward: Face::PosZ,
        }
    );
    let ram = rule("ram");
    assert_eq!((ram.strength, ram.pulls), (20, true));
    assert_eq!(ram.head.as_deref(), Some("mossholm_survival:plate"));
    assert_eq!(ram.shaft.as_deref(), Some("mossholm_survival:rod"));
    assert_eq!((ram.delay_ms, ram.step_ms), (50, 200));

    assert_eq!(
        state("press", "extended=1,on=true"),
        PusherState {
            extended: 1,
            wanted: 1,
            toward: Face::NegZ,
        }
    );
    let press = rule("press");
    assert_eq!((press.strength, press.pulls), (12, false));
    assert_eq!((&press.head, &press.shaft), (&None, &None));
    assert_eq!((press.delay_ms, press.step_ms), (0, 100));
}

/// A state takes a push as its own permutation says; a tag stands for its members, in either
/// list; a member of a structure stays.
#[test]
fn how_a_block_takes_a_push_is_read_state_by_state() {
    let press = switched(r#"pushes(when: { "on": true })"#);
    let glue = r##"(color: (1, 1, 1), properties: { "wet": bool },
        components: [push(weight: 3, sticks: but(["#mossholm_survival:wood", "mossholm_survival:press"]))],
        permutations: [(when: { "wet": true }, components: [push(reaction: breaks)])])"##;
    let plank = r#"(color: (1, 1, 1), tags: ["mossholm_survival:wood"])"#;
    let beam = r#"(color: (1, 1, 1), components: [collapse(structure: "mossholm_survival:frames", cap: 12)])"#;
    let files = [
        ("press.ron", press.as_str()),
        ("glue.ron", glue),
        ("plank.ron", plank),
        ("beam.ron", beam),
    ];
    let loaded = load(&files);
    let pushed = |name: &str| {
        loaded
            .rules
            .pushes
            .pushed
            .get(&format!("mossholm_survival:{name}"))
    };
    let glue = pushed("glue").expect("it says");
    assert_eq!(
        glue[0],
        Some(Pushed {
            reaction: PushReaction::Moves,
            weight: 3,
            sticks: Sticks::But(vec![
                "#mossholm_survival:wood".to_owned(),
                "mossholm_survival:press".to_owned(),
            ]),
        })
    );
    let tags = &loaded.rules.pushes.tags;
    assert!(tags.names().eq(["mossholm_survival:wood"]));
    let wood = tags.blocks("#mossholm_survival:wood");
    assert!(wood.eq(["mossholm_survival:plank"]));
    let wet = glue[1].as_ref().expect("it says");
    assert_eq!(
        (wet.reaction, wet.weight, &wet.sticks),
        (PushReaction::Breaks, 1, &Sticks::None)
    );
    let beam = pushed("beam").expect("a member stays");
    assert_eq!(
        beam[0].as_ref().map(|one| one.reaction),
        Some(PushReaction::Stays)
    );
    assert_eq!(pushed("plank"), None);

    // Without a block that pushes there is nothing to know.
    let without = load(
        &files[1..]
            .iter()
            .map(|&(name, src)| (name, if name == "glue.ron" { PLAIN } else { src }))
            .collect::<Vec<_>>(),
    );
    assert_eq!(without.rules.pushes, Pushes::default());
}

/// How blocks take a push stays on the server: clients receive the same blocks.
#[test]
fn a_push_component_changes_nothing_clients_receive() {
    let press = switched(r#"pushes(when: { "on": true })"#);
    let with = |heap: &str| load(&[("press.ron", &press), ("heap.ron", heap)]);
    let heavy = with("(color: (1, 1, 1), components: [push(weight: 9, sticks: all)])");
    assert_eq!(
        crate::content_hash(
            &heavy.registry,
            &heavy.items,
            &heavy.bodies,
            &heavy.screens,
            &heavy.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        ),
        crate::content_hash(
            &with(PLAIN).registry,
            &heavy.items,
            &heavy.bodies,
            &heavy.screens,
            &heavy.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
    );
}

/// Every mistake is refused at its line, with what is wrong.
#[test]
fn what_cannot_push_or_be_pushed_is_refused() {
    let press = switched(r#"pushes(when: { "on": true })"#);
    let tall = "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)])])";
    let loose = "(color: (1, 1, 1), components: [falls()])";
    let refused = |component: &str, expected: &str| {
        let bad = switched(component);
        let files = [
            ("bad.ron", bad.as_str()),
            ("press.ron", &press),
            ("tall.ron", tall),
            ("loose.ron", loose),
        ];
        let Err(error) = shipped_with(&files) else {
            panic!("{component} loads");
        };
        let text = error.to_string();
        assert!(
            text.contains("bad.ron:2:3") && text.contains(expected),
            "no `{expected}` in {text}"
        );
    };
    for (fields, expected) in [
        ("when: {}", "`when` is empty"),
        (
            r#"when: { "off": true }"#,
            "the block has no property `off`",
        ),
        (r#"when: { "on": 3 }"#, "`3` is not a value of `on`"),
        (r#"when: { "on": [] }"#, "`on` lists no value"),
        (r#"when: { "extended": 0 }"#, "says where it is"),
        (
            r#"when: { "on": true }, reach: 0"#,
            "`reach: 0` is not from 1 to 8",
        ),
        (
            r#"when: { "on": true }, reach: 9"#,
            "`reach: 9` is not from 1 to 8",
        ),
        (
            r#"when: { "on": true }, strength: 0"#,
            "`strength: 0` is not from 1 to 64",
        ),
        (
            r#"when: { "on": true }, strength: 65"#,
            "`strength: 65` is not from 1 to 64",
        ),
        (
            r#"when: { "on": true }, delay_ms: 60001"#,
            "`delay_ms: 60001` is not from 0",
        ),
        (
            r#"when: { "on": true }, step_ms: 10001"#,
            "`step_ms: 10001` is not from 0",
        ),
        (
            r#"when: { "on": true }, shaft: "mossholm_survival:press""#,
            "goes out by one cell",
        ),
        (
            r#"when: { "on": true }, head: "mossholm_survival:gone""#,
            "`head` names `mossholm_survival:gone`, which is no block of the packs",
        ),
        (
            r#"when: { "on": true }, head: "mossholm:air""#,
            "which is nothing",
        ),
        (
            r#"when: { "on": true }, head: "mossholm_survival:bad""#,
            "the block itself",
        ),
        (
            r#"when: { "on": true }, reach: 2, shaft: "mossholm_survival:tall""#,
            "a block of several cells",
        ),
        (
            r#"when: { "on": true }, head: "mossholm_survival:loose""#,
            "a block that moves by itself",
        ),
        (
            r#"when: { "on": true }, head: "mossholm_survival:press""#,
            "a block that moves by itself",
        ),
    ] {
        refused(&format!("pushes({fields})"), expected);
    }
    for (fields, expected) in [
        ("weight: 0", "`weight: 0` is not from 1 to 64"),
        ("weight: 65", "`weight: 65` is not from 1 to 64"),
        ("sticks: only([])", "`sticks` lists nothing"),
        (
            r#"sticks: only(["mossholm_survival:tall", "mossholm_survival:tall"])"#,
            "`sticks` lists `mossholm_survival:tall` twice",
        ),
        (
            r#"sticks: but(["mossholm_survival:gone"])"#,
            "`sticks` names `mossholm_survival:gone`, which is no block of the packs",
        ),
        (
            "reaction: stays, sticks: all",
            "`sticks` on a block that never moves",
        ),
    ] {
        refused(&format!("push({fields})"), expected);
    }
    // A tag is looked for wherever a `push` is written.
    let tag = r##"(color: (1, 1, 1), properties: { "wet": bool }, permutations: [
        (when: { "wet": true }, components: [push(sticks: only(["#mossholm_survival:gone"]))])])"##;
    let error = shipped_with(&[("bad.ron", tag)]).map(|_| ()).unwrap_err();
    assert!(
        error.to_string().contains("mossholm_survival:gone"),
        "{error}"
    );
}

/// `extended` is the trait's, and counts from rest to the reach.
#[test]
fn how_far_out_is_a_property_of_the_block() {
    let ram = switched(r#"pushes(when: { "on": true }, reach: 2)"#);
    let loaded = load(&[("ram.ron", &ram)]);
    for extended in 0..=2 {
        let key = format!("mossholm_survival:ram[extended={extended},on=false]");
        assert!(loaded.registry.id_of(&key).is_some(), "no {key}");
    }
    let own = r#"(color: (1, 1, 1), properties: { "extended": bool })"#;
    let error = shipped_with(&[("own.ron", own)]).map(|_| ()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("the `pushes` trait generates it"),
        "{error}"
    );
}

/// `extended` counts in the states a block may have. One cell
/// more is refused with what makes the count.
#[test]
fn the_states_of_a_block_bound_its_reach() {
    let mover = |family: &str, memory: &str, reach: u8| {
        let ram = format!(
            "(color: (1, 1, 1), properties: {{ \"on\": bool{memory} }}, components: [\n  \
             {family}pushes(when: {{ \"on\": true }}, reach: {reach}),\n])"
        );
        shipped_with(&[("ram.ron", ram.as_str())]).map(|_| ())
    };
    let (six, four) = (
        "orientable(family: facing), ",
        "orientable(family: horizontal), ",
    );
    let powered = ", \"powered\": bool";
    let much = ", \"powered\": bool, \"step\": int(1, 4)";
    for (family, memory, reach, refused) in [
        (
            six,
            much,
            1,
            "288 states (extended 3 × facing 6 × on 2 × powered 2 × step 4)",
        ),
        (
            four,
            much,
            3,
            "320 states (extended 5 × facing 4 × on 2 × powered 2 × step 4)",
        ),
    ] {
        mover(family, memory, reach).unwrap_or_else(|error| panic!("{error}"));
        let error = mover(family, memory, reach + 1).unwrap_err().to_string();
        assert!(error.contains(refused), "no `{refused}` in {error}");
    }
    mover(six, powered, MAX_PUSH_REACH).unwrap_or_else(|error| panic!("{error}"));
}
