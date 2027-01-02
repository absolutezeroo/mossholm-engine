//! `bots.ron`: defaults, layering, every check, the profiles' draw and the example file.

use game_voxel::BlockFlags;

use super::*;
use crate::behaviour::Step;

fn load(text: Option<&str>, line: &CommandLine) -> Result<BotsConfig, ConfigErrors> {
    BotsConfig::load(text.map(|text| ("bots.ron", text)), line)
}

fn fields(errors: &ConfigErrors) -> Vec<String> {
    errors.as_slice().iter().map(|e| e.field.clone()).collect()
}

#[test]
fn the_defaults_are_valid_and_from_the_code() {
    let config = load(None, &CommandLine::default()).expect("valid defaults");
    assert_eq!(config.bots.value, DEFAULT_BOTS);
    assert_eq!(config.server.origin, ConfigOrigin::Default);
    assert_eq!(config.id_of(3), DEFAULT_FIRST_ID + 3);
}

#[test]
fn the_command_line_overrides_the_file() {
    let line = CommandLine::parse(
        [
            "--bots",
            "200",
            "--seconds",
            "30",
            "--server",
            "192.168.1.5:5000",
        ]
        .into_iter()
        .map(String::from),
    )
    .expect("valid flags");
    let config = load(Some("(bots: 50, duration_secs: 120, threads: 8)"), &line).expect("valid");
    assert_eq!(config.bots.value, 200);
    assert_eq!(config.bots.origin, ConfigOrigin::Cli { flag: "--bots" });
    assert_eq!(config.duration_secs.value, 30);
    assert_eq!(config.threads.value, 8);
    assert_eq!(config.threads.origin, ConfigOrigin::file("bots.ron"));
    assert!(CommandLine::parse(["--bots"].into_iter().map(String::from)).is_err());
    assert!(CommandLine::parse(["--what", "1"].into_iter().map(String::from)).is_err());
}

#[test]
fn every_check_reports_its_field_at_once() {
    let errors = load(
        Some(
            "(version: 2, server: \"8.8.8.8:5000\", bots: 0, threads: 65, \
             edit_interval_ticks: 1, joins_per_second: 0, duration_secs: 0, \
             first_id: 0, mix: (idle: 0, crowd: 0, spread: 0, builder: 0))",
        ),
        &CommandLine::default(),
    )
    .expect_err("all invalid");
    assert_eq!(
        fields(&errors),
        [
            "version",
            "server",
            "first_id",
            "mix",
            "bots",
            "threads",
            "behaviours.builder.interval_ticks",
            "joins_per_second",
            "duration_secs"
        ]
    );
    let unknown = load(Some("(bot: 3)"), &CommandLine::default()).expect_err("unknown key");
    assert!(unknown.to_string().contains("bots.ron:1:"), "{unknown}");
    let heavy = load(
        Some("(mix: (idle: 1001, crowd: 0, spread: 0, builder: 0))"),
        &CommandLine::default(),
    )
    .expect_err("weight past the maximum");
    assert_eq!(fields(&heavy), ["mix"]);
}

#[test]
fn profiles_follow_the_mix_and_the_seed() {
    let config = load(
        Some("(bots: 1000, mix: (idle: 0, crowd: 3, spread: 1, builder: 0))"),
        &CommandLine::default(),
    )
    .expect("valid");
    let profiles: Vec<Profile> = (0..1000).map(|i| config.bot(i).1).collect();
    let crowd = profiles.iter().filter(|p| **p == Profile::Crowd).count();
    let spread = profiles.iter().filter(|p| **p == Profile::Spread).count();
    assert_eq!(crowd + spread, 1000, "no profile of weight 0");
    // 750 expected; 6 standard deviations is about ±82.
    assert!((668..=832).contains(&crowd), "{crowd}");
    let again: Vec<Profile> = (0..1000).map(|i| config.bot(i).1).collect();
    assert_eq!(profiles, again);
}

#[test]
fn the_example_file_is_the_template_and_reads_back_as_the_defaults() {
    let template = BotsConfig::template().expect("the template builds");
    let example = include_str!("../../../../config/bots.ron.example");
    assert_eq!(
        example.replace("\r\n", "\n"),
        template,
        "config/bots.ron.example is stale: write BotsConfig::template() to it"
    );
    let read = load(Some(&template), &CommandLine::default()).expect("the template reads back");
    let defaults = load(None, &CommandLine::default()).expect("valid defaults");
    assert_eq!(read.bots.value, defaults.bots.value);
    assert_eq!(read.mix.value, defaults.mix.value);
    assert_eq!(read.behaviours.value, defaults.behaviours.value);
    assert_eq!(read.server.value, defaults.server.value);
    assert_eq!(read.stats_file.value, defaults.stats_file.value);
}

/// It ends up in a file `cargo xtask load-test` writes: a name, and nothing else.
#[test]
fn a_mode_is_a_full_name_or_nothing() {
    for (text, right) in [
        ("(mode: \"ns:free\")", true),
        ("(mode: \"\")", true),
        ("(mode: \"free\")", false),
        ("(mode: \"ns:free\\\", seed: 1\")", false),
    ] {
        match load(Some(text), &CommandLine::default()) {
            Ok(_) => assert!(right, "{text}"),
            Err(errors) => assert_eq!((right, fields(&errors)), (false, vec!["mode".to_owned()])),
        }
    }
}

/// The bots of the realms go and dig, each in a land of its own, and those of their control do the same in the main one.
#[test]
fn the_realms_and_their_control_are_the_same_bots() {
    let read = |text| load(Some(text), &CommandLine::default()).unwrap();
    let apart = read(include_str!("../../../../config/load-test/realms.ron"));
    let control = read(include_str!(
        "../../../../config/load-test/realms-control.ron"
    ));
    assert_eq!(apart.mix.value, control.mix.value);
    assert_eq!(apart.packs.value, control.packs.value);
    assert_eq!(apart.session.value, control.session.value);
    let (mut apart, control) = (
        apart.behaviours.value.traveller,
        control.behaviours.value.traveller,
    );
    assert_ne!(apart.goes, control.goes);
    (apart.goes, apart.comes_back) = (control.goes.clone(), control.comes_back.clone());
    assert_eq!(apart, control);
}

/// With its `/` it would never be listed, and the bot would only walk.
#[test]
fn a_traveller_is_given_commands_without_their_slash() {
    for (says, field) in [
        ("goes: \"/trial\"", "goes"),
        ("comes_back: \" \"", "comes_back"),
        ("needs: [\"a b\"]", "needs"),
    ] {
        let text = format!("(behaviours: (traveller: ({says})))");
        let errors = load(Some(&text), &CommandLine::default()).unwrap_err();
        assert_eq!(fields(&errors), [format!("behaviours.traveller.{field}")]);
    }
}

/// So do these.
#[test]
fn the_packs_and_the_settings_of_a_run_are_names_and_numbers() {
    for (text, wrong) in [
        ("(packs: [\"ns\"], settings: {\"some_most\": 3})", None),
        ("(packs: [\"ns\\\", seed: 1\"])", Some("packs")),
        ("(settings: {\"some_most: 1, seed\": 3})", Some("settings")),
        ("(settings: {\"\": 3})", Some("settings")),
        ("(settings: {\"max_players\": 3})", Some("settings")),
    ] {
        let found = load(Some(text), &CommandLine::default()).err();
        let found = found.map(|errors| fields(&errors));
        assert_eq!(found, wrong.map(|field| vec![field.to_owned()]), "{text}");
    }
}

/// A file written before a behaviour existed does not name it: it keeps its bots.
#[test]
fn a_profile_the_mix_does_not_name_is_not_played() {
    let config = load(
        Some("(bots: 200, mix: (crowd: 1))"),
        &CommandLine::default(),
    )
    .unwrap();
    assert!((0..200).all(|i| config.bot(i).1 == Profile::Crowd));
    let nobody = load(Some("(mix: ())"), &CommandLine::default()).unwrap_err();
    assert_eq!(fields(&nobody), ["mix"]);
    let unknown = load(Some("(mix: (dancer: 1))"), &CommandLine::default());
    assert!(unknown.is_err());
}

/// A file written before the behaviours had sections keeps its builders.
#[test]
fn the_builders_interval_is_read_under_both_names() {
    let interval = |text| {
        let config = load(Some(text), &CommandLine::default()).unwrap();
        config.behaviours.value.builder.interval_ticks
    };
    assert_eq!(interval("()"), 30);
    assert_eq!(interval("(edit_interval_ticks: 50)"), 50);
    let new = "(behaviours: (builder: (interval_ticks: 50)))";
    assert_eq!(interval(new), 50);
    let both = "(edit_interval_ticks: 50, behaviours: (builder: (interval_ticks: 50)))";
    let errors = load(Some(both), &CommandLine::default()).unwrap_err();
    assert_eq!(fields(&errors), ["edit_interval_ticks"]);
}

#[test]
fn a_behaviours_parameters_are_checked_though_nobody_plays_it() {
    let slow = "(mix: (crowd: 1), behaviours: (builder: (interval_ticks: 3601)))";
    let errors = load(Some(slow), &CommandLine::default()).unwrap_err();
    assert_eq!(fields(&errors), ["behaviours.builder.interval_ticks"]);
    for unknown in [
        "(behaviours: (builder: (intervals: 30)))",
        "(behaviours: (dancer: ()))",
        "(behaviours: (idle: (interval_ticks: 30)))",
    ] {
        assert!(
            load(Some(unknown), &CommandLine::default()).is_err(),
            "{unknown}"
        );
    }
}

#[test]
fn describe_takes_no_value() {
    let line = CommandLine::parse(["--describe", "--bots", "3"].map(String::from).into_iter());
    let line = line.unwrap();
    assert_eq!((line.describe, line.bots), (true, Some(3)));
}

#[test]
fn a_requirement_names_a_counter_that_the_bots_can_raise() {
    let refused = |requires: &str| {
        let text = format!("(mix: (crowd: 1, builder: 1), requires: {{{requires}}})");
        match load(Some(&text), &CommandLine::default()) {
            Ok(_) => Vec::new(),
            Err(errors) => fields(&errors),
        }
    };
    assert!(refused("\"server.fluid_steps\": 9, \"builder.edit_request.accepted\": 1").is_empty());
    for wrong in [
        "fluid_steps",
        "server.",
        "server.a.b",
        "builder.edit_request",
        "builder.edit_request.accepted.x",
        "builder.edit_request.held_back",
        "builder.dance.sent",
        "dancer.edit_request.sent",
        // Known, but nobody plays it here.
        "spread.edit_request.sent",
    ] {
        assert_eq!(
            refused(&format!("\"{wrong}\": 1")),
            [format!("requires.{wrong}")]
        );
    }
    assert_eq!(
        refused("\"server.fluid_steps\": 0"),
        ["requires.server.fluid_steps"]
    );
}

#[test]
fn a_commanders_line_and_needs_are_checked() {
    let refused = |params: &str| {
        let text = format!("(behaviours: (commander: ({params})))");
        match load(Some(&text), &CommandLine::default()) {
            Ok(_) => Vec::new(),
            Err(errors) => fields(&errors),
        }
    };
    assert!(refused("line: \"dance twice\", needs: [\"ns.dance\"]").is_empty());
    let long = format!("line: \"{}\"", "a".repeat(600));
    for line in ["line: \"\"", "line: \"  \"", "line: \"/dance\"", &long] {
        assert_eq!(refused(line), ["behaviours.commander.line"], "{line}");
    }
    assert_eq!(
        refused("interval_ticks: 9"),
        ["behaviours.commander.interval_ticks"]
    );
    // One more word would be another argument on the server's console.
    for needs in ["[\"\"]", "[\"a b\"]", "[\"a\\nstop\"]"] {
        assert_eq!(
            refused(&format!("needs: {needs}")),
            ["behaviours.commander.needs"],
            "{needs}"
        );
    }
}

#[test]
fn what_the_bots_ask_for_when_they_join_is_checked() {
    let refused = |session: &str| match load(
        Some(&format!("(session: ({session}))")),
        &CommandLine::default(),
    ) {
        Ok(_) => Vec::new(),
        Err(errors) => fields(&errors),
    };
    let look = "(shape: \"slim\", layers: {\"hair\": \"hair/long\"})";
    assert!(
        refused(&format!(
            "view_distance: 32, far_view: 128, looks: [{look}]"
        ))
        .is_empty()
    );
    assert_eq!(
        refused("view_distance: 1, far_view: 129, looks: [(shape: \"Slim\")]"),
        ["session.view_distance", "session.far_view", "session.looks"]
    );
    // A shape is not left out by mistake.
    assert_eq!(refused("looks: [()]").len(), 1);
}

#[test]
fn a_scripts_steps_are_checked() {
    let refused = |params: &str| {
        let text = format!("(behaviours: (script: ({params})))");
        fields(&load(Some(&text), &CommandLine::default()).expect_err("refused"))
    };
    for steps in [
        "place(block: \"loose\", at: (1, 0, 0))",
        "place(block: \"ns:loose\", at: (1, 0, 0), turn: 4)",
        "place(block: \"ns:loose\", at: (7, 0, 0))",
        "break((0, -7, 0))",
        "wait(0)",
    ] {
        let first = format!("first: [break((0, -1, 0)), {steps}]");
        assert_eq!(refused(&first), ["behaviours.script.first"], "{steps}");
        let then = format!("then: [{steps}]");
        assert_eq!(refused(&then), ["behaviours.script.then"], "{steps}");
    }
    assert_eq!(
        refused("interval_ticks: 5"),
        ["behaviours.script.interval_ticks"]
    );
}

/// A block renamed in the pack would leave the scenario running without it: the run would fail
/// on what it requires, minutes later and without saying why.
#[test]
fn the_shipped_script_names_blocks_a_player_may_place() {
    let text = include_str!("../../../../config/load-test/mechanics.ron");
    let config = load(Some(text), &CommandLine::default()).expect("valid");
    let registry = game_content::test_support::shipped_registry();
    let script = &config.behaviours.value.script;
    let mut placed = 0;
    for step in script.first.iter().chain(&script.then) {
        let Step::Place { block, .. } = step else {
            continue;
        };
        let state = registry
            .type_of(block)
            .and_then(|block| registry.default_state(block));
        let state = state.unwrap_or_else(|| panic!("no block {block}"));
        assert!(registry.is(state, BlockFlags::PLACEABLE), "{block}");
        placed += 1;
    }
    assert!(placed > 0);
}
