//! What a `signal` is read as, and what a pack is told of one that could not be.

use super::*;
use crate::test_support::{GAME_BLOCK_FILES, shipped, shipped_with};

/// A block with these properties and components.
fn block(properties: &str, components: &str) -> String {
    format!("(color: (1, 1, 1), properties: {{ {properties} }}, components: [\n  {components},\n])")
}

fn load(source: &str) -> Result<crate::blocks::LoadedPacks, crate::LoadError> {
    let mut files = GAME_BLOCK_FILES.to_vec();
    files.push(("one.ron", source));
    files.sort_unstable();
    shipped_with(&files)
}

/// What `mossholm_survival:one` does of a signal.
fn rule(properties: &str, components: &str) -> SignalRule {
    let loaded = load(&block(properties, components)).unwrap_or_else(|error| panic!("{error}"));
    let mut signals = loaded.rules.signals;
    signals.types.remove("mossholm_survival:one").unwrap()
}

fn refused(source: &str) -> String {
    match load(source) {
        Ok(_) => panic!("taken: {source}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_block_gives_in_the_states_it_says() {
    let one = rule(
        r#""on": bool, "hot": bool"#,
        r#"signal(gives: [(when: { "on": true }, level: 15), (level: 3, sides: [up])])"#,
    );
    // By name: `hot` is the first property, `on` the fastest.
    assert_eq!(one.gives[0].states, [false, true, false, true]);
    assert_eq!((one.gives[0].level, one.gives[0].sides.len()), (15, 0));
    assert_eq!(one.gives[1].states, [true; 4]);
    assert_eq!(one.gives[1].sides, [LocalFace::Up]);
    assert_eq!(one.turns.len(), 4);
    assert!(one.carries.is_none() && one.reads.is_none());
}

/// Each state is the one it is with another strength, its other properties kept: whether what it shows
/// is its first property or its last.
#[test]
fn a_carrier_shows_each_strength_in_the_state_it_is_in() {
    for (properties, step, others) in [
        (r#""hot": bool, "power": int(0, 15)"#, 1, 16),
        (r#""power": int(0, 15), "zone": bool"#, 2, 1),
    ] {
        let one = rule(
            properties,
            r#"signal(carries: (shows: "power", loss: 2, sides: [left, right], climbs: true))"#,
        );
        let carries = one.carries.unwrap();
        assert_eq!((carries.loss, carries.climbs), (2, true));
        assert_eq!(carries.sides, [LocalFace::Left, LocalFace::Right]);
        assert_eq!(carries.level.len(), 32);
        for (state, shows) in carries.shows.iter().enumerate() {
            let other = state / others % 2 * others;
            let expected: Vec<usize> = (0..16).map(|level| other + level * step).collect();
            assert_eq!(shows[..], expected, "{properties} {state}");
            assert_eq!(shows[usize::from(carries.level[state])], state);
        }
    }
    let least = rule(
        r#""power": int(0, 15)"#,
        r#"signal(carries: (shows: "power"))"#,
    );
    let carries = least.carries.unwrap();
    assert_eq!((carries.loss, carries.climbs), (1, false));
    assert!(carries.sides.is_empty());
}

/// A reader remembers what it answered, and makes the changes of its coming or of its going.
#[test]
fn a_reader_becomes_what_it_says() {
    // By state: `open` first, `powered` the fastest.
    let one = rule(
        r#""open": bool, "powered": bool"#,
        r#"signal(reads: (remembers: "powered", at_least: 7, after_ms: 100,
            rises: [change(property: "open", action: set(value: "true"))],
            falls: [change(property: "open", action: toggle)]))"#,
    );
    let reads = one.reads.unwrap();
    assert_eq!((reads.at_least, reads.after_ms), (7, 100));
    assert_eq!(reads.remembers, [false, true, false, true]);
    // Closed and not told: opens. Closed and told: toggles. Open and not told: stays open. Open and
    // told: closes.
    assert_eq!(reads.turns_to, [3, 2, 3, 0]);

    // Nothing but what it remembers.
    let one = rule(
        r#""on": bool"#,
        r#"signal(gives: [(when: { "on": true }, level: 15, sides: [back])],
            reads: (remembers: "on", sides: [front], after_ms: 100)), orientable(family: horizontal)"#,
    );
    let reads = one.reads.unwrap();
    assert_eq!(reads.at_least, 1);
    for (state, &to) in reads.turns_to.iter().enumerate() {
        assert_ne!(reads.remembers[state], reads.remembers[to]);
        assert_eq!(reads.turns_to[to], state);
        assert_eq!(one.turns[state], one.turns[to], "it stays turned as it is");
    }
}

/// The signal is the server's alone: a block that has one is the same to a client as without it.
#[test]
fn a_signal_is_no_part_of_what_clients_get() {
    let with = block(
        r#""on": bool"#,
        r#"signal(gives: [(when: { "on": true }, level: 15)]), dampens(level: 1)"#,
    );
    let without = block(r#""on": bool"#, "dampens(level: 1)");
    let [with, without] =
        [with, without].map(|source| load(&source).unwrap_or_else(|error| panic!("{error}")));
    assert_eq!(with.registry, without.registry);
    let bytes = |loaded: &crate::blocks::LoadedPacks| {
        crate::snapshot::build_snapshot(
            &loaded.registry,
            &loaded.items,
            &loaded.bodies,
            &loaded.screens,
            &loaded.skies,
        )
        .unwrap()
    };
    assert_eq!(bytes(&with), bytes(&without));
}

/// What the shipped game has of it.
#[test]
fn the_shipped_blocks_give_carry_and_read() {
    let signals = shipped().rules.signals;
    let of = |name: &str| &signals.types[&format!("mossholm_survival:{name}")];
    for name in ["lever", "stone_button", "stone_pressure_plate"] {
        assert!(!of(name).gives.is_empty(), "{name}");
    }
    for name in ["oak_door", "piston", "sticky_piston"] {
        assert!(of(name).reads.is_some(), "{name}");
    }
    assert!(of("copper_wire").carries.as_ref().unwrap().climbs);
    let repeater = of("signal_repeater");
    assert!(!repeater.gives.is_empty() && repeater.reads.is_some());
}

#[test]
fn what_no_signal_may_be_is_told() {
    let on = r#""on": bool"#;
    let power = r#""power": int(0, 15)"#;
    let both = r#""on": bool, "powered": bool, "power": int(0, 15)"#;
    let sixteen = format!("signal(gives: [{}])", "(level: 1),".repeat(17));
    for (properties, components, expected) in [
        (on, "signal()", "`signal` does nothing"),
        (
            both,
            r#"signal(gives: [(level: 1)], carries: (shows: "power"))"#,
            "`carries` beside `gives` or `reads`",
        ),
        (
            on,
            "signal(gives: [(level: 0)])",
            "`level: 0` is not from 1 to 15",
        ),
        (
            on,
            "signal(gives: [(level: 16)])",
            "`level: 16` is not from 1 to 15",
        ),
        (on, &sixteen, "17 `gives`: a block has 16 at most"),
        (
            on,
            r#"signal(gives: [(level: 1, when: { "off": true })])"#,
            "`gives` 1: ",
        ),
        (
            on,
            "signal(gives: [(level: 1, sides: [up, up])])",
            "`gives` 1: ",
        ),
        (
            on,
            r#"signal(carries: (shows: "on"))"#,
            "which is not an `int(0, 15)` declared in `properties`",
        ),
        (
            r#""power": int(0, 7)"#,
            r#"signal(carries: (shows: "power"))"#,
            "which is not an `int(0, 15)` declared in `properties`",
        ),
        (
            power,
            r#"signal(carries: (shows: "power", loss: 0))"#,
            "`loss: 0` is not from 1 to 15",
        ),
        (
            power,
            r#"signal(carries: (shows: "power", sides: [up, down], climbs: true))"#,
            "`climbs` without a side to climb by",
        ),
        (
            power,
            r#"signal(carries: (shows: "power")), interact(property: "power", action: toggle)"#,
            "`power` is the signal's: `interact` never writes it",
        ),
        (
            power,
            r#"signal(carries: (shows: "power")), multi_cell(cells: [(0, 1, 0)])"#,
            "a block of several cells carries none",
        ),
        (
            on,
            r#"signal(reads: (remembers: "powered"))"#,
            "which is not a `bool` declared in `properties`",
        ),
        (
            on,
            r#"signal(reads: (remembers: "on", at_least: 16))"#,
            "`at_least: 16` is not from 1 to 15",
        ),
        (
            on,
            r#"signal(reads: (remembers: "on", after_ms: 1))"#,
            "`after_ms: 1` is not 0 nor from",
        ),
        (
            on,
            r#"signal(reads: (remembers: "on", after_ms: 60001))"#,
            "`after_ms: 60001` is not 0 nor from",
        ),
        (
            on,
            r#"signal(reads: (remembers: "on",
                rises: [change(property: "on", action: toggle)]))"#,
            "`rises` changes `on`, which `reads` writes",
        ),
        (
            both,
            r#"signal(reads: (remembers: "powered", falls: [
                change(property: "on", action: toggle), change(property: "on", action: toggle)]))"#,
            "`falls` changes `on` twice",
        ),
        (
            on,
            r#"signal(reads: (remembers: "on", rises: [tell(word: "ns:a")]))"#,
            "`rises` only `change`s the block",
        ),
        (
            both,
            r#"signal(reads: (remembers: "powered",
                rises: [change(property: "gone", action: toggle)]))"#,
            "`rises`: ",
        ),
        (
            on,
            r#"signal(gives: [(level: 1)]), collapse(structure: "ns:tree", cap: 12)"#,
            "it goes from a whole block to the one beside it",
        ),
        (on, "signal(channel: 3)", "channel"),
    ] {
        let told = refused(&block(properties, components));
        assert!(told.contains(expected), "{components}: {told}");
    }
}

/// A strength changes the look and the light of its block, never its shape.
#[test]
fn a_strength_changes_no_shape() {
    let with = |component: &str| {
        format!(
            r#"(color: (1, 1, 1), opaque: false, properties: {{ "power": int(0, 15) }},
                components: [signal(carries: (shows: "power"))],
                permutations: [(when: {{ "power": 15 }}, components: [{component}])])"#
        )
    };
    let told = refused(&with("shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))"));
    assert!(
        told.contains("a permutation on `power` sets `shape`"),
        "{told}"
    );
    let lit = load(&with("light(level: 7)"));
    if let Err(error) = lit {
        panic!("{error}");
    }
}
