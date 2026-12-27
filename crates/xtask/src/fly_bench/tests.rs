//! The command line read into options, and the game's status read as ready or not.

use super::ready::{Settling, Status};
use super::*;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn options_have_defaults_and_bounds() {
    let Mode::Fly(options) = parse_args(&args(&["target/release/game.exe"])).unwrap() else {
        panic!("a flight");
    };
    assert_eq!(options.exe, PathBuf::from("target/release/game.exe"));
    assert_eq!(
        (options.seconds, options.rise_ms, options.port),
        (60, 8_000, 15742)
    );
    assert_eq!(options.fly_speed, Some(2));
    let Mode::Fly(options) = parse_args(&args(&[
        "--seconds",
        "30",
        "game.exe",
        "--yaw",
        "-90",
        "--label",
        "after-p1",
        "--seed",
        "7",
    ]))
    .unwrap() else {
        panic!("a flight");
    };
    assert_eq!(options.seconds, 30);
    assert_eq!(options.yaw, -90.0);
    assert_eq!(options.label, "after-p1");
    assert_eq!(options.seed, Some(7));
    assert!(!options.fresh && !options.capture);
    assert_eq!(bench_world(&options), (7, "bench-7".to_owned()));
    let Mode::Fly(options) = parse_args(&args(&["game.exe", "--fresh", "--capture"])).unwrap()
    else {
        panic!("a flight");
    };
    assert!(options.fresh && options.capture);
    assert_eq!(bench_world(&options), (42, "bench-42".to_owned()));
    let Mode::Fly(options) = parse_args(&args(&[
        "game.exe",
        "--noclip",
        "--fly-speed",
        "6",
        "--descend-ms",
        "3000",
    ]))
    .unwrap() else {
        panic!("a flight");
    };
    assert!(options.noclip);
    assert_eq!((options.fly_speed, options.descend_ms), (Some(6), 3_000));
    assert_eq!(options.rise_ms, 4_000, "down again: as low as it was");
    let Mode::Fly(options) =
        parse_args(&args(&["game.exe", "--world", "machines", "--still"])).unwrap()
    else {
        panic!("a flight");
    };
    assert!(options.still);
    assert_eq!((options.fly_speed, options.rise_ms), (None, 8_000));
    assert_eq!(bench_world(&options).1, "bench-machines");
    let Mode::Fly(options) = parse_args(&args(&["game.exe", "--view-distance", "32"])).unwrap()
    else {
        panic!("a flight");
    };
    assert_eq!(options.view_distance, Some(32));
    assert!(parse_args(&args(&["game.exe", "--view-distance", "33"])).is_err());
    assert!(parse_args(&args(&["game.exe", "--fly-speed", "7"])).is_err());
    let rise = |more: &[&str]| {
        let line = [&["game.exe"], more].concat();
        let Ok(Mode::Fly(options)) = parse_args(&args(&line)) else {
            panic!("a flight");
        };
        options.rise_ms
    };
    // As high at every speed, within what a key can be held.
    assert_eq!(rise(&["--fly-speed", "6"]), 2_000);
    assert_eq!(rise(&["--fly-speed", "-4"]), 60_000);
    assert_eq!(rise(&["--rise-ms", "500", "--fly-speed", "6"]), 500);
    for bad in [
        &["game.exe", "--seconds", "61"][..],
        &["game.exe", "--seconds", "0"],
        &["game.exe", "--seconds"],
        &["game.exe", "--pitch", "90"],
        &["game.exe", "--label", "a b"],
        &["game.exe", "--interval-ms", "5"],
        &["game.exe", "--wat", "1"],
        &["game.exe", "--world", "../up"],
        &["game.exe", "--world", "a", "--seed", "1"],
        &["game.exe", "--world", "a", "--fresh"],
        &["a.exe", "b.exe"],
        &[],
        &["--compare"],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?}");
    }
    assert_eq!(
        parse_args(&args(&["--compare", "a.jsonl", "b.jsonl"])).unwrap(),
        Mode::Compare(vec![PathBuf::from("a.jsonl"), PathBuf::from("b.jsonl")])
    );
}

#[test]
fn a_suite_stays_over_each_scene() {
    let line = ["game.exe", "--suite", "--view-distance", "12", "--capture"];
    let Ok(Mode::Suite(options)) = parse_args(&args(&line)) else {
        panic!("a suite");
    };
    assert!(options.still && options.capture);
    assert_eq!((options.seconds, options.rise_ms), (30, 8_000));
    let longer = parse_args(&args(&["game.exe", "--suite", "--seconds", "45"]));
    assert!(matches!(longer, Ok(Mode::Suite(options)) if options.seconds == 45));
    for own in [&["--world", "water"][..], &["--seed", "1"], &["--fresh"]] {
        let line = [&["game.exe", "--suite"], own].concat();
        assert!(parse_args(&args(&line)).is_err(), "{own:?}");
    }
}

/// A run that stays over a scene does so from the scenes' place, unless the command line says where.
#[test]
fn a_scene_is_watched_from_the_scenes_place() {
    let placed = |more: &[&str]| match parse_args(&args(&[&["game.exe"], more].concat())) {
        Ok(Mode::Fly(options) | Mode::Suite(options)) => options.placed,
        _ => panic!("a flight"),
    };
    assert!(placed(&["--suite"]) && placed(&["--world", "water", "--still"]));
    assert!(!placed(&["--world", "water"]) && !placed(&["--still"]));
    assert!(!placed(&["--world", "land", "--still"]), "no machines");
    for own in ["--rise-ms", "--descend-ms", "--yaw", "--pitch"] {
        assert!(!placed(&["--suite", own, "10"]), "{own}");
    }
}

/// The whole of a scene is seen, and all its items work and are drawn, unless the command line says so.
#[test]
fn a_scene_has_the_settings_it_needs() {
    let of = |line: &[&str]| match parse_args(&args(line)) {
        Ok(Mode::Fly(options)) => with_its_settings(&options),
        _ => panic!("a flight"),
    };
    let items = of(&["game.exe", "--world", "items", "--still"]);
    assert_eq!(items.view_distance, Some(12));
    assert!(items.server.unwrap().contains("lying_told_radius"));
    assert!(items.client.unwrap().contains("distance"));
    let own = of(&[
        "game.exe",
        "--world",
        "items",
        "--still",
        "--client",
        "",
        "--view-distance",
        "8",
    ]);
    assert_eq!(
        (own.client.as_deref(), own.view_distance),
        (Some(""), Some(8))
    );
    let water = of(&["game.exe", "--world", "water", "--still"]);
    assert_eq!((water.server, water.client), (None, None));
}

/// Every limit of the server at its default, but for those a flight is about.
#[test]
fn a_flight_has_its_own_server_settings() {
    assert_eq!(game::server_ron(None), "()\n");
    let fields = "fluid_updates_per_tick: 2048";
    let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--server", fields])) else {
        panic!("a flight");
    };
    let settings = game::server_ron(options.server.as_deref());
    assert_eq!(settings, format!("({fields})\n"));
}

/// A flight measures the game, not the screen, and not the player's own settings.
#[test]
fn a_flight_has_its_own_client_settings_without_a_limit() {
    let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--offscreen"])) else {
        panic!("a flight");
    };
    assert!(options.offscreen);
    let settings = game::client_ron(true, None, None);
    for part in [
        "vsync: false",
        "frame_cap: \"off\"",
        "offscreen: true",
        "offscreen_fps: 1000",
    ] {
        assert!(settings.contains(part), "{settings}");
    }
    assert!(game::client_ron(false, None, None).contains("offscreen: false"));

    let more = "meshing: (mesh_threads: 4)";
    let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--client", more])) else {
        panic!("a flight");
    };
    let settings = game::client_ron(false, None, options.client.as_deref());
    assert!(settings.ends_with(&format!(", {more})\n")), "{settings}");

    let fields = "skip_covered: false";
    let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--video", fields])) else {
        panic!("a flight");
    };
    let settings = game::client_ron(false, options.video.as_deref(), None);
    let video = format!("video: (vsync: false, frame_cap: \"off\", {fields}), ");
    assert!(settings.contains(&video), "{settings}");
}

#[test]
fn profiling_options_are_read() {
    let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--profile"])) else {
        panic!("a flight");
    };
    assert!(options.profile);
    assert_eq!(
        parse_args(&args(&["--compare-profile", "a.json", "b.json"])),
        Ok(Mode::CompareProfile("a.json".into(), "b.json".into()))
    );
    assert!(parse_args(&args(&["--compare-profile", "a.json"])).is_err());
}

#[test]
fn status_reads_readiness_from_game_status() {
    let json = Json::parse(
        r#"{"connection":"connected","player":{"position":[1.5,80.0,-2.0],"flying":false,"can_fly":true,"fly_speed_requested":-2},
                "chunks":{"loaded":900,"meshed":400},"mesh_queue":{"pending":0,"in_flight":0,"finished":0}}"#,
    )
    .unwrap();
    let status = Status::of(&json);
    assert!(status.playing());
    assert_eq!(status.mesh_queue, 0.0);
    assert_eq!(status.position, Some([1.5, 80.0, -2.0]));
    assert!(!status.flying);
    assert_eq!(status.fly_speed, Some(-2.0));

    let busy = Json::parse(
        r#"{"connection":"connected","player":{"position":[0,0,0],"can_fly":true},
                "chunks":{"meshed":400},"mesh_queue":{"pending":3,"in_flight":1,"finished":0}}"#,
    )
    .unwrap();
    assert_eq!(Status::of(&busy).mesh_queue, 4.0);
    let connecting = Json::parse(r#"{"connection":"connecting","player":null}"#).unwrap();
    assert!(!Status::of(&connecting).playing());
}

/// The game reads its worlds in a task: New world shows first, and a made world taken for a missing
/// one was refused, or made a second time beside itself.
#[test]
fn a_made_world_is_waited_for_in_the_list() {
    let view = |buttons: &str| {
        let text = format!(r#"{{"state":"title","screen":"solo","buttons":[{buttons}]}}"#);
        crate::menu_check::MenuView::of(&Json::parse(&text).unwrap())
    };
    let new_world = r#"{"name":"new-world","disabled":false}"#;
    let row =
        |disabled: bool| format!(r#"{{"name":"play:bench-a","disabled":{disabled}}},{new_world}"#);
    let read = |view, made| ready::list_is_read(&view, "play:bench-a", made);
    assert!(!read(view(new_world), true), "still being read");
    assert!(!read(view(&row(true)), true), "read again");
    assert!(read(view(&row(false)), true));
    assert!(read(view(new_world), false), "to be made");
    assert!(!read(view(""), false));
}

/// A flight begins over a terrain that is all there, even where machines have chunks meshed for ever.
#[test]
fn the_terrain_settles_when_the_queue_empties_or_no_chunk_comes() {
    let status = |meshed: f64, queue: f64| Status {
        connected: true,
        position: Some([0.0; 3]),
        flying: false,
        can_fly: true,
        fly_speed: None,
        chunks_meshed: meshed,
        mesh_queue: queue,
    };
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    // Empty for an instant, then more chunks, then empty for good.
    let mut land = Settling::default();
    assert!(!land.settled(&status(10.0, 0.0), at(0)));
    assert!(!land.settled(&status(20.0, 5.0), at(3)));
    assert!(!land.settled(&status(30.0, 0.0), at(4)));
    assert!(land.settled(&status(30.0, 0.0), at(6)));
    // Never empty: as long as chunks come, then not.
    let mut machines = Settling::default();
    for second in 0..10 {
        let meshed = 100.0 + f64::from(u32::try_from(second).unwrap());
        assert!(!machines.settled(&status(meshed, 9.0), at(second)));
    }
    assert!(!machines.settled(&status(109.0, 3.0), at(13)));
    assert!(machines.settled(&status(109.0, 7.0), at(14)));
    // A player that is no longer there begins again.
    let gone = Status {
        connected: false,
        ..status(109.0, 7.0)
    };
    assert!(!machines.settled(&gone, at(15)));
    assert!(!machines.settled(&status(109.0, 7.0), at(16)));
}
