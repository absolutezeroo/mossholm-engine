//! How a block moves bodies: `surface`, `climbable`, `drag`, `carries`, `lift` and
//! `field`, for each state.

use super::fluids::{MOTION, SPREAD, fluid_file};
use super::*;

/// ADR 0051: a `surface` moves bodies per state. A field left out keeps ordinary ground's
/// value, a permutation's `surface` replaces the root's for its states, a state without one
/// is ordinary ground, and a type all of whose states are ordinary ground keeps no list.
#[test]
fn a_surface_moves_bodies_per_state_through_its_permutation() {
    use game_voxel::surface::Surface;
    let registry = load(&[
        block(
            "floor",
            r#"(color: (1, 1, 1), properties: { "wet": bool }, components: [surface(slip: 980)], permutations: [(when: { "wet": true }, components: [surface(speed: 400, jump: 0, bounce: 50, sneak_bounce: 25, bounce_max: 1.5, sprint: false)])])"#,
        ),
        block("plain", "(color: (1, 1, 1))"),
        block("neutral", "(color: (1, 1, 1), components: [surface()])"),
    ])
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.surface(id("mossholm:floor[wet=false]")),
        Surface {
            slip: 980,
            ..Surface::DEFAULT
        }
    );
    // The permutation's surface replaces the root's whole: its slip is ordinary again.
    assert_eq!(
        registry.surface(id("mossholm:floor[wet=true]")),
        Surface {
            slip: 600,
            speed: 400,
            jump: 0,
            bounce: 50,
            sneak_bounce: 25,
            bounce_max: 1500,
            sprint: false,
        }
    );
    assert_eq!(registry.surface(id("mossholm:plain")), Surface::DEFAULT);
    for name in ["mossholm:plain", "mossholm:neutral"] {
        let block = registry.block_type(id(name)).unwrap();
        assert!(registry.type_surface(block).is_empty(), "{name}");
    }
}

/// ADR 0051: a body climbs the states holding `climbable`, a permutation's replacing the root's
/// whole; a field left out is the ordinary climb's; each speed out of range is refused at the
/// component's line; never a fluid.
#[test]
fn a_block_is_climbed_as_its_state_says() {
    use game_voxel::surface::Climb;
    let registry = load(&[
        block(
            "rope",
            r#"(color: (1, 1, 1), solid: false, properties: { "wet": bool }, components: [climbable(up: 1.5, push: false)], permutations: [(when: { "wet": true }, components: [climbable(up: 0.75, down: 8, sideways: 1, sneak_down: 2, jump: false)])])"#,
        ),
        block("vine", "(color: (1, 1, 1), solid: false, components: [climbable()])"),
    ])
    .unwrap();
    let climb = |key: &str| registry.climb(registry.id_of(key).unwrap());
    assert_eq!(
        climb("mossholm:rope[wet=false]"),
        Some(Climb {
            up: 1500,
            push: false,
            ..Climb::DEFAULT
        })
    );
    assert_eq!(
        climb("mossholm:rope[wet=true]"),
        Some(Climb {
            up: 750,
            down: 8000,
            sideways: 1000,
            sneak_down: 2000,
            push: true,
            jump: false,
        })
    );
    assert_eq!(climb("mossholm:vine"), Some(Climb::DEFAULT));
    assert_eq!(climb("mossholm:air"), None);
    for field in ["up", "down", "sideways", "sneak_down"] {
        for value in ["20.1", "-0.5", "NaN", "inf"] {
            let found = errors(&[block(
                "vine",
                &format!("(color: (1, 1, 1),\n components: [climbable({field}: {value})])"),
            )]);
            assert_has(&found, "vine.ron:2:");
            assert_has(
                &found,
                &format!("`{field}: {value}` is not a speed from 0 to 20"),
            );
        }
    }
    let fluid =
        fluid_file(SPREAD, MOTION).replacen("components: [", "components: [climbable(), ", 1);
    let found = errors(&[block("flow", &fluid)]);
    assert_has(&found, "`climbable` and `fluid` on one block");
}

/// ADR 0051: `drag`, `carries` and `lift` give each state its motion, a field left out its
/// ordinary value, the directions turned as the state is.
#[test]
fn a_block_moves_bodies_as_its_state_says() {
    use game_voxel::{
        Face,
        motion::{Carry, Drag, Lift, Motion},
    };
    let registry = load(&[
        block(
            "belt",
            r#"(color: (1, 1, 1), properties: { "on": bool }, components: [orientable(family: horizontal)], permutations: [(when: { "on": true }, components: [carries(speed: 1.5, direction: right, walking: false)])])"#,
        ),
        block(
            "fan",
            "(color: (1, 1, 1), components: [orientable(family: facing), carries(), lift(direction: front, reach: 4, floats: true)])",
        ),
        block(
            "web",
            "(color: (1, 1, 1), solid: false, components: [drag(speed: 250, fall: 1.5, jump: 0, sprint: false)])",
        ),
        block("stream", "(color: (1, 1, 1), solid: false, components: [lift(), drag()])"),
    ])
    .unwrap();
    let motion = |key: &str| registry.motion(registry.id_of(key).unwrap());
    assert_eq!(motion("mossholm:belt[facing=north,on=false]"), Motion::NONE);
    let carried = |facing: &str| motion(&format!("mossholm:belt[facing={facing},on=true]")).carry;
    let carry = Carry {
        toward: Face::PosX,
        speed: 1500,
        walking: false,
        sneaking: true,
    };
    assert_eq!(carried("north"), Some(carry));
    assert_eq!(
        carried("east"),
        Some(Carry {
            toward: Face::PosZ,
            ..carry
        })
    );
    let fan = motion("mossholm:fan[facing=west]");
    assert_eq!(fan.carry.map(|carry| carry.toward), Some(Face::NegX));
    let lift = Lift {
        toward: Face::NegX,
        speed: 5000,
        time_ms: 500,
        reach: 4,
        fades: false,
        floats: true,
        sneaking: true,
    };
    assert_eq!(fan.lift, Some(lift));
    let up = motion("mossholm:fan[facing=up]");
    assert_eq!(up.carry, None, "no side to carry to");
    assert_eq!(up.lift.map(|lift| lift.toward), Some(Face::PosY));
    assert_eq!(
        motion("mossholm:web").drag,
        Some(Drag {
            speed: 250,
            fall: 1500,
            jump: 0,
            sprint: false,
            ..Drag::NONE
        })
    );
    let stream = motion("mossholm:stream");
    assert_eq!(stream.drag, Some(Drag::NONE));
    assert_eq!(stream.lift.map(|lift| lift.toward), Some(Face::PosY));
    assert_eq!(registry.motion_reach(), Some([4; 6]));
}

/// ADR 0093: a field is its state's, a field left out taking its ordinary value; its values out of range, one
/// that repels as much everywhere and one on a fluid or a half are refused at the component's line.
#[test]
fn a_block_draws_or_pushes_away_as_its_state_says() {
    use game_voxel::motion::{Field, Motion};
    let registry = load(&[block(
        "core",
        r#"(color: (1, 1, 1), properties: { "mode": enum(["off", "in", "out"]) }, permutations: [
            (when: { "mode": "in" }, components: [field(mode: attract, reach: 6, strength: 8)]),
            (when: { "mode": "out" }, components: [field(mode: repel, reach: 3, strength: 40.5, max_speed: 0.1)]),
        ])"#,
    )])
    .unwrap();
    let motion = |mode: &str| {
        let key = format!("mossholm:core[mode={mode}]");
        registry.motion(registry.id_of(&key).unwrap())
    };
    assert_eq!(motion("off"), Motion::NONE);
    let draws = Field {
        repels: false,
        reach: 6,
        strength: 8000,
        fades: true,
        max_speed: 4000,
    };
    assert_eq!(motion("in").field, Some(draws));
    let away = Field {
        repels: true,
        reach: 3,
        strength: 40_500,
        fades: true,
        max_speed: 100,
    };
    assert_eq!(motion("out").field, Some(away));
    assert_eq!(registry.motion_reach(), None, "it moves no player");

    for (component, message) in [
        (
            "mode: attract, reach: 0, strength: 8",
            "`reach: 0` is not from 1 to 16",
        ),
        (
            "mode: attract, reach: 17, strength: 8",
            "`reach: 17` is not from 1 to 16",
        ),
        (
            "mode: attract, reach: 1, strength: 1",
            "`strength: 1` is not from 2 to 60",
        ),
        (
            "mode: attract, reach: 1, strength: NaN",
            "`strength: NaN` is not from 2 to 60",
        ),
        (
            "mode: attract, reach: 1, strength: 8, max_speed: 0",
            "`max_speed: 0` is not from 0.1 to 20",
        ),
        (
            "mode: repel, reach: 1, strength: 8, falloff: none",
            "`falloff: none` beside `mode: repel`",
        ),
        ("reach: 1, strength: 8", "mode"),
    ] {
        let src = format!("(color: (1, 1, 1),\n components: [field({component})])");
        let found = errors(&[block("bad", &src)]);
        assert_has(&found, "bad.ron:2:");
        assert_has(&found, message);
    }
    let with = "components: [field(mode: attract, reach: 1, strength: 8), ";
    let fluid = fluid_file(SPREAD, MOTION).replacen("components: [", with, 1);
    assert_has(
        &errors(&[block("flow", &fluid)]),
        "`field` and `fluid` on one block",
    );
}

/// ADR 0051: each value of `drag`, `carries` and `lift` out of its range is refused at the
/// component's line; never on a fluid.
#[test]
fn hostile_motions_are_refused_where_they_are() {
    for (component, message) in [
        ("drag(speed: 1001)", "`speed: 1001` is past 1000"),
        ("drag(jump: 1001)", "`jump: 1001` is past 1000"),
        ("drag(fall: -1)", "`fall: -1` is not a speed from 0 to 60"),
        ("drag(rise: NaN)", "`rise: NaN` is not a speed from 0 to 60"),
        (
            "carries(speed: 20.1)",
            "`speed: 20.1` is not a speed from 0 to 20",
        ),
        ("carries(direction: up)", "`direction: up` is not a side"),
        (
            "lift(speed: inf)",
            "`speed: inf` is not a speed from 0 to 20",
        ),
        ("lift(time_ms: 10001)", "`time_ms: 10001` is past 10000"),
        ("lift(reach: 17)", "`reach: 17` is past 16 cells"),
    ] {
        let found = errors(&[block(
            "bad",
            &format!("(color: (1, 1, 1),\n components: [{component}])"),
        )]);
        assert_has(&found, "bad.ron:2:");
        assert_has(&found, message);
    }
    for name in ["drag", "carries", "lift"] {
        let with = format!("components: [{name}(), ");
        let fluid = fluid_file(SPREAD, MOTION).replacen("components: [", &with, 1);
        let found = errors(&[block("flow", &fluid)]);
        assert_has(&found, &format!("`{name}` and `fluid` on one block"));
    }
}

/// ADR 0051: each value out of its range is refused at the component's line, in the root list
/// or a permutation; a surface on a fluid is refused by the combination rules.
#[test]
fn a_surface_out_of_range_is_refused_at_its_line() {
    for (field, expected) in [
        ("slip: 599", "`slip: 599` is not a slipperiness"),
        ("slip: 991", "`slip: 991` is not a slipperiness"),
        ("speed: 2001", "`speed: 2001` is past 2000"),
        ("jump: 2001", "`jump: 2001` is past 2000"),
        ("bounce: 101", "`bounce: 101` is past 100"),
        ("sneak_bounce: 101", "`sneak_bounce: 101` is past 100"),
        (
            "bounce_max: 64.5",
            "`bounce_max: 64.5` is not a height from 0 to 64",
        ),
        ("bounce_max: NaN", "`bounce_max: NaN` is not a height"),
    ] {
        for src in [
            format!("(color: (1, 1, 1),\n components: [surface({field})])"),
            format!(
                "(color: (1, 1, 1), properties: {{ \"wet\": bool }},\n permutations: [(when: {{ \"wet\": true }}, components: [surface({field})])])"
            ),
        ] {
            let found = errors(&[block("floor", &src)]);
            assert_has(&found, "floor.ron:2:");
            assert_has(&found, expected);
        }
    }
    let found = errors(&[block(
        "pool",
        "(color: (1, 1, 1), solid: false, opaque: false, components: [surface(slip: 900), fluid(spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4), motion: (half_life_ms: 300, sprint_half_life_ms: 400, swim: 2.0, sprint: 4.0, rise: 2.0, sink: 1.0, current: 1.0), contact: (breathable: false, damage: 0, resets_fall: true))])",
    )]);
    assert_has(&found, "`surface` and `fluid` on one block");
}
