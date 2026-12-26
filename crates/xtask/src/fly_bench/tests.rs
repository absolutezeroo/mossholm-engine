//! The command line read into options, and the game's status read as ready or not.

use super::ready::Status;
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
        (60, 4_000, 15742)
    );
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
    let Mode::Fly(options) =
        parse_args(&args(&["game.exe", "--world", "machines", "--still"])).unwrap()
    else {
        panic!("a flight");
    };
    assert!(options.still);
    assert_eq!(bench_world(&options).1, "bench-machines");
    let Mode::Fly(options) = parse_args(&args(&["game.exe", "--view-distance", "32"])).unwrap()
    else {
        panic!("a flight");
    };
    assert_eq!(options.view_distance, Some(32));
    assert!(parse_args(&args(&["game.exe", "--view-distance", "33"])).is_err());
    assert!(parse_args(&args(&["game.exe", "--fly-speed", "7"])).is_err());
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

/// A flight measures the game, not the screen, and not the player's own settings.
#[test]
fn a_flight_has_its_own_client_settings_without_a_limit() {
    let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--offscreen"])) else {
        panic!("a flight");
    };
    assert!(options.offscreen);
    let settings = game::client_ron(true, None);
    for part in [
        "vsync: false",
        "frame_cap: \"off\"",
        "offscreen: true",
        "offscreen_fps: 1000",
    ] {
        assert!(settings.contains(part), "{settings}");
    }
    assert!(game::client_ron(false, None).contains("offscreen: false"));

    let more = "meshing: (mesh_threads: 4)";
    let Ok(Mode::Fly(options)) = parse_args(&args(&["game.exe", "--client", more])) else {
        panic!("a flight");
    };
    let settings = game::client_ron(false, options.client.as_deref());
    assert!(settings.ends_with(&format!(", {more})\n")), "{settings}");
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
        r#"{"connection":"connected","player":{"position":[1.5,80.0,-2.0],"flying":false,"can_fly":true},
                "chunks":{"loaded":900,"meshed":400},"mesh_queue":{"pending":0,"in_flight":0,"finished":0}}"#,
    )
    .unwrap();
    let status = Status::of(&json);
    assert!(status.ready());
    assert_eq!(status.position, Some([1.5, 80.0, -2.0]));
    assert!(!status.flying);

    let busy = Json::parse(
        r#"{"connection":"connected","player":{"position":[0,0,0],"can_fly":true},
                "chunks":{"meshed":400},"mesh_queue":{"pending":3,"in_flight":1,"finished":0}}"#,
    )
    .unwrap();
    assert_eq!(Status::of(&busy).mesh_queue, 4.0);
    assert!(!Status::of(&busy).ready());
    let connecting = Json::parse(r#"{"connection":"connecting","player":null}"#).unwrap();
    assert!(!Status::of(&connecting).ready());
}
