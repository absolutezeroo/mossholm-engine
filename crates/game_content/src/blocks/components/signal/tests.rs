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
    assert_eq!(one.gives[0].level, [0, 15, 0, 15]);
    assert!(one.gives[0].sides.is_empty() && one.gives[0].through.is_empty());
    assert_eq!(one.gives[1].level, [3; 4]);
    assert_eq!(one.gives[1].sides, [LocalFace::Up]);
    assert_eq!(one.turns.len(), 4);
    assert!(one.carries.is_none() && one.reads.is_empty());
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
        assert_eq!(carries.shown.level.len(), 32);
        for (state, shows) in carries.shown.shows.iter().enumerate() {
            let other = state / others % 2 * others;
            let expected: Vec<usize> = (0..16).map(|level| other + level * step).collect();
            assert_eq!(shows[..], expected, "{properties} {state}");
            assert_eq!(shows[usize::from(carries.shown.level[state])], state);
        }
    }
    let least = rule(
        r#""power": int(0, 15)"#,
        r#"signal(carries: (shows: "power"))"#,
    );
    let carries = least.carries.unwrap();
    assert_eq!(
        (carries.loss, carries.climbs, carries.points),
        (1, false, false)
    );
    assert!(carries.sides.is_empty());
}

/// A reader remembers what it answered, and makes the changes of its coming or of its going.
#[test]
fn a_reader_becomes_what_it_says() {
    // By state: `open` first, `powered` the fastest.
    let one = rule(
        r#""open": bool, "powered": bool"#,
        r#"signal(reads: [(remembers: "powered", at_least: 7, after_ms: 100,
            rises: [change(property: "open", action: set(value: "true"))],
            falls: [change(property: "open", action: toggle)])])"#,
    );
    let [reads] = &one.reads[..] else {
        panic!("one answer");
    };
    assert_eq!((reads.at_least, reads.after_ms[0]), (7, 100));
    assert_eq!(reads.remembers, [false, true, false, true]);
    // Closed and not told: opens. Closed and told: toggles. Open and not told: stays open. Open and
    // told: closes.
    assert_eq!(reads.turns_to, [3, 2, 3, 0]);

    // Nothing but what it remembers.
    let one = rule(
        r#""on": bool"#,
        r#"signal(gives: [(when: { "on": true }, level: 15, sides: [back])],
            reads: [(remembers: "on", sides: [front], after_ms: 100)]), orientable(family: horizontal)"#,
    );
    let [reads] = &one.reads[..] else {
        panic!("one answer");
    };
    assert_eq!(reads.at_least, 1);
    for (state, &to) in reads.turns_to.iter().enumerate() {
        assert_ne!(reads.remembers[state], reads.remembers[to]);
        assert_eq!(reads.turns_to[to], state);
        assert_eq!(one.turns[state], one.turns[to], "it stays turned as it is");
    }
}

/// It answers in the states it says, after the time of each.
#[test]
fn a_reader_waits_and_answers_by_its_state() {
    // By name: `held` first, `on`, then `wait` the fastest.
    let one = rule(
        r#""on": bool, "held": bool, "wait": int(1, 2)"#,
        r#"signal(reads: [
            (remembers: "on", when: { "held": false }, after_ms: 100, stretches: true,
                delays: [(when: { "wait": 2, "on": true }, after_ms: 300)]),
            (remembers: "held", hears: through)])"#,
    );
    let [on, held] = &one.reads[..] else {
        panic!("two answers");
    };
    let not_held = [true, true, true, true, false, false, false, false];
    assert_eq!(on.answers, not_held);
    assert_eq!(on.after_ms, [100, 100, 100, 300, 100, 100, 100, 300]);
    assert_eq!((on.hears, on.stretches), (Hears::Any, true));
    assert_eq!((held.hears, held.stretches), (Hears::Through, false));
    assert_eq!(
        (&held.answers, &held.after_ms),
        (&vec![true; 8], &vec![0; 8])
    );
}

/// What compares shows a strength as a carrier does, and gives it as strong.
#[test]
fn a_block_gives_as_much_as_it_shows() {
    let power_alone = r#""power": int(0, 15)"#;
    let one = rule(
        r#""power": int(0, 15), "whole": bool"#,
        r#"orientable(family: horizontal), signal(
            gives: [(shows: "power", sides: [back], through: [back])],
            compares: (shows: "power", sides: [front], against: [left, right],
                subtracts: { "whole": false }))"#,
    );
    // By name: `facing`, `power`, then `whole` the fastest.
    let by_state: Vec<u8> = (0..4)
        .flat_map(|_| (0..16).flat_map(|level| [level; 2]))
        .collect();
    assert_eq!(one.gives[0].level, by_state);
    let compares = one.compares.unwrap();
    let less: Vec<bool> = (0..128).map(|state| state % 2 == 0).collect();
    assert_eq!(compares.subtracts, less);
    assert_eq!(compares.shown.level, by_state);
    assert_eq!(compares.shown.shows[41][3], 39);
    let never = rule(
        power_alone,
        r#"signal(compares: (shows: "power", sides: [front], against: [left]))"#,
    );
    assert_eq!(never.compares.unwrap().subtracts, [false; 16]);
}

/// How strong a signal is stays the server's: what clients get is where a wire is drawn, for each way a
/// block is turned.
#[test]
fn clients_get_where_wires_go() {
    let sides =
        |faces: &[game_voxel::Face]| faces.iter().fold(0, |all, &face| all | 1 << face as u8);
    let shape = |properties: &str, components: &str| {
        let loaded = load(&block(properties, components)).unwrap_or_else(|error| panic!("{error}"));
        let registry = loaded.registry;
        let own = registry.type_of("mossholm_survival:one").unwrap();
        registry.type_signal(own).cloned()
    };
    use game_voxel::Face::{NegX, NegZ, PosX, PosZ};
    let on = r#""on": bool"#;
    assert_eq!(shape(on, "dampens(level: 1)"), None);
    // One that only reads is drawn no wire to; one that also gives is by all its sides, but those where it
    // only hears what is given through.
    let reads = r#"signal(reads: [(remembers: "on")])"#;
    assert_eq!(shape(on, reads).unwrap().joins, [0; 2]);
    let both = r#"orientable(family: horizontal), signal(gives: [(level: 1, sides: [back])],
        reads: [(remembers: "on", sides: [front])])"#;
    let (along_z, along_x) = (sides(&[NegZ, PosZ]), sides(&[NegX, PosX]));
    // North, south, east, west, each off and on.
    let joins = shape(on, both).unwrap().joins;
    assert_eq!(joins.len(), 8);
    assert_eq!((joins[0], joins[1]), (along_z, along_z));
    assert_eq!(joins.iter().filter(|&&one| one == along_x).count(), 4);
    let held = both.replace("front])", "front], hears: through)");
    assert_eq!(shape(on, &held).unwrap().joins[0], sides(&[PosZ]));
    let wire = r#"signal(carries: (shows: "power", climbs: true, points: true))"#;
    let wire = shape(r#""power": int(0, 15)"#, wire).unwrap();
    assert_eq!(wire.joins, [game_voxel::shape::ALL_FACES; 16]);
    assert!(wire.points && wire.climbs && !wire.conducts);
    assert!(wire.lies.is_empty(), "on the ground, however it is turned");
    let leaning = r#"orientable(family: horizontal),
        signal(carries: (shows: "power", lies: back, climbs: true, points: true))"#;
    let leaning = shape(r#""power": int(0, 15)"#, leaning).unwrap();
    let lies: Vec<_> = [PosZ, NegX, NegZ, PosX].map(|side| [side; 16]).concat();
    assert_eq!(leaning.lies, lies, "facing north, east, south, west");
    assert!(shape(on, "signal(conducts: true)").unwrap().conducts);
}

/// What the shipped game has of it.
#[test]
fn the_shipped_blocks_give_carry_and_read() {
    let signals = shipped().rules.signals;
    let of = |name: &str| &signals.types[&format!("mossholm_survival:{name}")];
    for name in [
        "lever",
        "stone_button",
        "stone_pressure_plate",
        "signal_torch",
    ] {
        let gives = &of(name).gives;
        assert!(gives.iter().any(|one| !one.through.is_empty()), "{name}");
    }
    for name in [
        "oak_door",
        "piston",
        "sticky_piston",
        "signal_lamp",
        "signal_torch",
    ] {
        assert_eq!(of(name).reads.len(), 1, "{name}");
    }
    let wire = of("copper_wire").carries.as_ref().unwrap();
    assert!(wire.climbs && wire.points);
    let repeater = of("signal_repeater");
    assert!(!repeater.gives.is_empty() && repeater.reads.len() == 2);
    let compares = of("signal_comparator").compares.as_ref().unwrap();
    let less = compares.subtracts.iter().filter(|&&less| less);
    assert_eq!((compares.subtracts.len(), less.count()), (128, 64));
}

#[test]
fn what_no_signal_may_be_is_told() {
    let on = r#""on": bool"#;
    let power = r#""power": int(0, 15)"#;
    let both = r#""on": bool, "powered": bool, "power": int(0, 15)"#;
    let sixteen = format!("signal(gives: [{}])", "(level: 1),".repeat(17));
    for (properties, components, expected) in [
        (on, "signal()", "`signal` does nothing"),
        (on, "signal(gives: [()])", "either `level` or `shows`"),
        (
            power,
            r#"signal(gives: [(level: 1, shows: "power")])"#,
            "either `level` or `shows`",
        ),
        (
            on,
            r#"signal(gives: [(shows: "on")])"#,
            "`gives` 1: `shows` names `on`, which is not an `int(0, 15)`",
        ),
        (
            on,
            "signal(gives: [(level: 1, sides: [up], through: [down])])",
            "`through` names `down`, which is not one of its `sides`",
        ),
        (
            power,
            r#"signal(carries: (shows: "power", sides: [up, down], points: true))"#,
            "`points` without a side to point to",
        ),
        (
            power,
            r#"signal(carries: (shows: "power", lies: back, sides: [front, back], climbs: true))"#,
            "`climbs` without a side to climb by",
        ),
        (
            power,
            r#"signal(compares: (shows: "power", sides: [front], against: [left],
                subtracts: { "power": 3 }))"#,
            "`subtracts` names `power`, which says what came of it",
        ),
        (
            power,
            r#"signal(compares: (shows: "power", sides: [front], against: [left],
                subtracts: { "gone": true }))"#,
            "`subtracts`",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on", when: { "on": false })])"#,
            "`when` names `on`, which it writes",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on", stretches: true)])"#,
            "`stretches` without a time",
        ),
        (
            both,
            r#"signal(reads: [(remembers: "on", delays: [(when: { "powered": true }, after_ms: 1)])])"#,
            "`delays` 1: `after_ms: 1`",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on"), (remembers: "on", sides: [up])])"#,
            "`on` is written by two of its answers",
        ),
        (
            both,
            r#"signal(reads: [(remembers: "on"), (remembers: "powered",
                rises: [change(property: "on", action: toggle)])])"#,
            "`reads` 2 changes `on`, which another",
        ),
        (
            power,
            r#"signal(compares: (shows: "power", sides: [], against: [left]))"#,
            "`sides` names no side",
        ),
        (
            power,
            r#"signal(compares: (shows: "power", sides: [front], against: [left, front]))"#,
            "`front` is among `sides` and `against`",
        ),
        (
            both,
            r#"signal(gives: [(level: 1)], carries: (shows: "power"))"#,
            "`carries` beside `gives`, `reads` or `compares`",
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
            r#"signal(reads: [(remembers: "powered")])"#,
            "which is not a `bool` declared in `properties`",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on", at_least: 16)])"#,
            "`at_least: 16` is not from 1 to 15",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on", after_ms: 1)])"#,
            "`after_ms: 1` is not 0 nor from",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on", after_ms: 60001)])"#,
            "`after_ms: 60001` is not 0 nor from",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on",
                rises: [change(property: "on", action: toggle)])])"#,
            "`rises` changes `on`, which `reads` writes",
        ),
        (
            both,
            r#"signal(reads: [(remembers: "powered", falls: [
                change(property: "on", action: toggle), change(property: "on", action: toggle)])])"#,
            "`falls` changes `on` twice",
        ),
        (
            on,
            r#"signal(reads: [(remembers: "on", rises: [tell(word: "ns:a")])])"#,
            "`rises` only `change`s the block",
        ),
        (
            both,
            r#"signal(reads: [(remembers: "powered",
                rises: [change(property: "gone", action: toggle)])])"#,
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
