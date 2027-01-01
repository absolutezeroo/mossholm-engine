//! The content report plays the statuses that gauges give by a copy of the rules (`game_content::statuses`), since it may not
//! use `game_sim`: here both play the same files, and say the same.

use super::*;

/// A gauge that gives a status, and what its player does without it and with it.
struct Case {
    name: &'static str,
    gauge: &'static str,
    status: &'static str,
    /// What it has of the gauge at first, in thousandths.
    from: i32,
    does: [Doing; 2],
    swings: bool,
}

/// How many times the status is given in a minute of the game.
fn given(game: &mut Game, case: &Case) -> u32 {
    let (mut has, mut times) = (false, 0);
    for tick in 0..60 * SECOND {
        game.clock += 1;
        game.app
            .insert_resource(WorldClock::at(game.clock))
            .insert_resource(Tick(u32::try_from(game.clock).unwrap()));
        let now_has = game.act(|on| {
            let now = on.at.clock();
            if tick == 0 {
                on.rules.set(&mut on.gauges.held, 0, case.from, now);
            }
            on.step(None);
            let [free, kept] = case.does;
            let doing = if has { kept } else { free };
            on.gauges.go(on.bodies, on.rules, doing, now);
            on.follow_gauges();
            on.statuses.iter().any(|held| held.name.as_str() == "m:s")
        });
        times += u32::from(now_has && !has);
        has = now_has;
    }
    times
}

#[test]
fn the_report_and_the_game_say_the_same_of_what_goes_on_and_off() {
    let still = Doing::STILL;
    let walks = Doing::WALKING;
    let sprints = walks.with(Doing::SPRINTING, true);
    let in_fluid = Doing::IN_FLUID;
    let swims = in_fluid.with(Doing::SWIMMING, true);
    let falls = r#"(max: 20, changes: [(each_s: -1)],
        gives: [(status: "m:s", when: gauge(name: "m:g", under: 6))])"#;
    let cases = [
        Case {
            name: "it feeds its own gauge",
            gauge: falls,
            status: r#"(gauges: [(gauge: "m:g", each_s: 2)])"#,
            from: 6_000,
            does: [still; 2],
            swings: true,
        },
        Case {
            name: "the same, until far from there",
            gauge: r#"(max: 20, changes: [(each_s: -1)], gives: [(status: "m:s",
                when: gauge(name: "m:g", under: 6), until: gauge(name: "m:g", at_least: 18))])"#,
            status: r#"(gauges: [(gauge: "m:g", each_s: 2)])"#,
            from: 6_000,
            does: [still; 2],
            swings: false,
        },
        Case {
            name: "it slows, and the gauge goes on down",
            gauge: falls,
            status: "(body: (walk: -10))",
            from: 6_000,
            does: [still; 2],
            swings: false,
        },
        Case {
            name: "who sprints walks too",
            gauge: r#"(max: 10, changes: [(each_s: 1.5), (each_s: -1, when: walking), (each_s: -1, when: sprinting)],
                gives: [(status: "m:s", when: gauge(name: "m:g", under: 1))])"#,
            status: "(cannot: [sprint])",
            from: 1_000,
            does: [sprints, walks],
            swings: true,
        },
        Case {
            name: "who swims is in a fluid too",
            gauge: r#"(max: 10, changes: [(each_s: 1.5), (each_s: -1, when: in_fluid), (each_s: -1, when: swimming)],
                gives: [(status: "m:s", when: gauge(name: "m:g", under: 1))])"#,
            status: "(cannot: [swim])",
            from: 1_000,
            does: [swims, in_fluid],
            swings: true,
        },
        Case {
            name: "what resists a harm resists its kinds",
            gauge: r#"(max: 20, changes: [(each_s: 1), (each_s: -2, harm: "m:lava")],
                gives: [(status: "m:s", when: gauge(name: "m:g", under: 6))])"#,
            status: r#"(resists: {"m:burn": 100})"#,
            from: 6_000,
            does: [still; 2],
            swings: true,
        },
    ];
    let harms = [
        ("burn.ron", r#"(takes_from: "m:g")"#),
        ("lava.ron", r#"(takes_from: "m:g", kind_of: "m:burn")"#),
    ];
    for case in cases {
        let gauges = [("g.ron", case.gauge)];
        let (mut game, notes) = Game::of((&gauges, &[]), &harms, &[("s.ron", case.status)]);
        let times = given(&mut game, &case);
        // As many as the report lets pass.
        assert_eq!(times > 3, case.swings, "{}: {times} times", case.name);
        assert_eq!(!notes.is_empty(), case.swings, "{}: {notes:?}", case.name);
    }
}
