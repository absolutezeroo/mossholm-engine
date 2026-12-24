//! `ServerConfig` loading: precedence, every error at once with its source, the deprecated
//! alias, the exposure barrier on merged values, ceilings, the secret key, the template.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use game_content::config::{ConfigErrors, ConfigOrigin, Sourced, parse_layer};
use game_net::DEV_PRIVATE_KEY;

use super::settings::{
    CONFIG_VERSION, DEFAULT_SEED, INTEGRATED_BURST_BYTES, INTEGRATED_BYTES_PER_TICK,
    INTEGRATED_WINDOW, ServerConfigLayer, file_setting_bounds,
};
use super::*;
use crate::streaming::{
    DEFAULT_BURST_BYTES, DEFAULT_BYTES_PER_TICK, DEFAULT_VIEW_BONUS, DEFAULT_WINDOW, Interest,
    MAX_STREAMING_RADIUS,
};
use crate::world::{
    DEFAULT_SPAWN_PREGEN_RADIUS, DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR, MAX_GENERATION_THREADS,
    MAX_MODIFIED_CHUNKS, MAX_SPAWN_PREGEN_RADIUS, WorldLimits, integrated_generation_threads,
};

const PATH: &str = "server.ron";

fn lookup<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

fn no_secret_file(_: &Path) -> io::Result<String> {
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "no file in this test",
    ))
}

fn load(file: Option<&str>, vars: &[(&str, &str)]) -> Result<LoadedConfig, ConfigErrors> {
    ServerConfig::load(&Sources {
        file: file.map(|text| (PATH, text)),
        env: &lookup(vars),
        read_secret_file: &no_secret_file,
    })
}

fn config(file: Option<&str>, vars: &[(&str, &str)]) -> ServerConfig {
    match load(file, vars) {
        Ok(loaded) => loaded.config,
        Err(errors) => panic!("{errors}"),
    }
}

/// `(field, origin)` of each error, in order.
fn errors(file: Option<&str>, vars: &[(&str, &str)]) -> Vec<(String, String)> {
    load(file, vars)
        .unwrap_err()
        .as_slice()
        .iter()
        .map(|e| (e.field.clone(), e.origin.to_string()))
        .collect()
}

fn addr(s: &str) -> SocketAddr {
    s.parse().unwrap()
}

#[test]
fn defaults_without_any_source() {
    let config = config(None, &[]);
    assert_eq!(config.bind_addr.value, addr("127.0.0.1:5000"));
    assert_eq!(config.bind_addr.origin, ConfigOrigin::Default);
    assert_eq!(config.exposure(), Exposure::Loopback);
    assert_eq!(config.seed.value, DEFAULT_SEED);
    assert_eq!(
        config.spawn_pregen_radius.value,
        DEFAULT_SPAWN_PREGEN_RADIUS
    );
    assert_eq!(config.world_limits(), WorldLimits::default());
    assert_eq!(config.netcode_key(), DEV_PRIVATE_KEY);
    assert_eq!(config.interest(), Interest::DEFAULT);
    assert_eq!(config.edit_limits(), crate::edit::EditLimits::default());
    assert_eq!(config.input_limits(), game_net::InputLimits::default());
    assert_eq!(
        config.default_role_flight(),
        crate::roles::DefaultRoleFlight::default()
    );
    assert_eq!(
        config.slow_tick_settings(),
        crate::metrics::SlowTickSettings::default()
    );
}

/// The slow-tick log (step D4 of `reports/Debug tooling.md`): both settings from the file
/// only, in milliseconds, bounded; 0 is a valid interval (every slow tick logged), never a
/// valid threshold.
#[test]
fn slow_tick_settings_are_read_from_the_file_and_bounded() {
    use std::time::Duration;

    let loaded = config(
        Some("(slow_tick_ms: 40, slow_tick_log_interval_ms: 0)"),
        &[],
    );
    assert_eq!(loaded.slow_tick_ms.origin, ConfigOrigin::file(PATH));
    assert_eq!(
        loaded.slow_tick_settings(),
        crate::metrics::SlowTickSettings {
            threshold: Duration::from_millis(40),
            log_interval: Duration::ZERO,
        }
    );
    for (text, field) in [
        ("(slow_tick_ms: 0)", "slow_tick_ms"),
        ("(slow_tick_ms: 60001)", "slow_tick_ms"),
        (
            "(slow_tick_log_interval_ms: 3600001)",
            "slow_tick_log_interval_ms",
        ),
    ] {
        let found = errors(Some(text), &[]);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert_eq!(found[0].0, field, "{text}");
    }
    // Not a `u32`: a parse error, never a wrapped value.
    assert_eq!(errors(Some("(slow_tick_ms: -1)"), &[]).len(), 1);
    // In the start-up summary.
    let summary = loaded.to_string();
    assert!(summary.contains("slow_tick_ms = 40"), "{summary}");
    assert!(
        summary.contains("slow_tick_log_interval_ms = 0"),
        "{summary}"
    );
}

/// The final save's budget (`shutdown::run`): file only, bounded, and the close reserve is
/// always less than the whole timeout.
#[test]
fn shutdown_settings_are_read_from_the_file_and_the_reserve_fits_the_timeout() {
    use std::time::Duration;

    let loaded = config(
        Some("(shutdown_save_timeout_ms: 2500, shutdown_close_reserve_ms: 300)"),
        &[],
    );
    assert_eq!(
        loaded.shutdown_settings(),
        crate::shutdown::ShutdownSettings {
            save_timeout: Duration::from_millis(2500),
            close_reserve: Duration::from_millis(300),
        }
    );
    assert_eq!(
        config(None, &[]).shutdown_settings(),
        crate::shutdown::ShutdownSettings::default()
    );
    for (text, field) in [
        ("(shutdown_save_timeout_ms: 99)", "shutdown_save_timeout_ms"),
        (
            "(shutdown_save_timeout_ms: 60001)",
            "shutdown_save_timeout_ms",
        ),
        (
            "(shutdown_close_reserve_ms: 10001)",
            "shutdown_close_reserve_ms",
        ),
        (
            "(shutdown_save_timeout_ms: 400, shutdown_close_reserve_ms: 400)",
            "shutdown_close_reserve_ms",
        ),
        (
            "(shutdown_save_timeout_ms: 400, shutdown_close_reserve_ms: 301)",
            "shutdown_close_reserve_ms",
        ),
    ] {
        let found = errors(Some(text), &[]);
        assert!(found.iter().any(|e| e.0 == field), "{text}: {found:?}");
    }
}

/// A world chosen in the menu opens with its own seed: a configured seed is dropped, or it
/// would refuse every world made with another (step M0-6).
#[test]
fn a_chosen_world_drops_a_configured_seed() {
    let mut config = load(Some("(seed: 99)"), &[]).unwrap().config;
    config.choose_world("viking-bay".to_owned());
    assert_eq!(config.world_name.value, "viking-bay");
    assert_eq!(config.seed.origin, ConfigOrigin::Default);
    // Its cheats too: a chosen world opens with its own (step D5-5a).
    let mut config = load(Some("(allow_cheats: true)"), &[]).unwrap().config;
    config.choose_world("viking-bay".to_owned());
    assert_eq!(config.allow_cheats.origin, ConfigOrigin::Default);
}

/// `game_pack` (ADR 0039 step E2c) is read from the file only, empty by default (the only
/// game pack), checked as a pack id, never written in the template, and dropped for a chosen
/// world (it opens with its own game).
#[test]
fn game_pack_is_a_file_setting_dropped_for_a_chosen_world() {
    let unset = load(Some("()"), &[]).unwrap().config;
    assert_eq!(unset.requested_game_pack(), None);
    let mut set = load(Some(r#"(game_pack: "stone_age")"#), &[])
        .unwrap()
        .config;
    assert_eq!(set.requested_game_pack(), Some("stone_age"));
    assert_eq!(set.game_pack.origin, ConfigOrigin::file(PATH));
    set.choose_world("viking-bay".to_owned());
    assert_eq!(set.requested_game_pack(), None);
    let errors = load(Some(r#"(game_pack: "Stone Age")"#), &[]).unwrap_err();
    assert!(errors.to_string().contains("game_pack"), "{errors}");
    let template = ServerConfig::template().unwrap();
    assert!(!template.contains("\n    game_pack:"), "{template}");
    assert!(template.contains("game_pack: \"id\""), "{template}");
}

/// `allow_cheats` (step D5-5a) is read from the file only, defaults to `false`, and is never
/// written in the template (a written one would be a request every world must match).
#[test]
fn allow_cheats_is_read_from_the_file_only_and_not_written_in_the_template() {
    let unset = load(Some("()"), &[]).unwrap().config;
    assert!(!unset.allow_cheats.value);
    assert_eq!(unset.allow_cheats.origin, ConfigOrigin::Default);
    let set = load(Some("(allow_cheats: true)"), &[]).unwrap().config;
    assert!(set.allow_cheats.value);
    assert_eq!(set.allow_cheats.origin, ConfigOrigin::file(PATH));
    let template = ServerConfig::template().unwrap();
    assert!(!template.contains("\n    allow_cheats:"), "{template}");
    assert!(template.contains("allow_cheats: true (default: false)"));
}

/// The integrated server makes room for its host and `max_lan_guests`, never past
/// `max_players`, which sizes the load queue (step M0-3a).
#[test]
fn the_integrated_capacity_is_the_host_and_its_guests_within_max_players() {
    let config = |file: &str| load(Some(file), &[]).unwrap().config;
    assert_eq!(config("()").integrated_max_clients(), 5);
    assert_eq!(config("(max_lan_guests: 0)").integrated_max_clients(), 1);
    assert_eq!(
        config("(max_players: 2, max_lan_guests: 4)").integrated_max_clients(),
        2
    );
}

/// Every acquire in flight may queue a load: the queue holds at least `generation_max_tasks`.
#[test]
fn the_database_queue_holds_every_acquire_and_join_in_flight() {
    // Step S4c-5c: the chunk acquires and one player load per player share the queue, and the
    // far view's builds and stored row reads (ADR 0046: 2 x `far_max_build_tasks`, 32).
    let found = errors(
        Some("(generation_max_tasks: 200, max_players: 8, db_queue_capacity: 271)"),
        &[],
    );
    assert!(
        found.iter().any(|e| e.0 == "db_queue_capacity"),
        "{found:?}"
    );
    assert!(
        load(
            Some("(generation_max_tasks: 200, max_players: 8, db_queue_capacity: 272)"),
            &[]
        )
        .is_ok()
    );
}

#[test]
fn allow_flight_is_read_from_the_file_only() {
    let config = config(Some("(allow_flight: true)"), &[]);
    assert_eq!(config.allow_flight.origin, ConfigOrigin::file(PATH));
    let flight = config.default_role_flight();
    assert!(flight.fly, "the default role holds mossholm.fly");
    assert_eq!(flight.max_fly_speed, crate::roles::DEFAULT_MAX_FLY_SPEED);
    // A non-boolean is a parse error at its position, never a silent "no".
    let found = errors(Some("(allow_flight: 1)"), &[]);
    assert_eq!(found, [(String::new(), format!("{PATH}:1:15"))]);
}

#[test]
fn max_fly_speed_is_read_from_the_file_and_bounded_by_the_level_table() {
    use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};
    let fast = config(Some("(allow_flight: true, max_fly_speed: 6)"), &[]);
    assert_eq!(fast.max_fly_speed.origin, ConfigOrigin::file(PATH));
    assert_eq!(fast.default_role_flight().max_fly_speed, FLY_SPEED_MAX);
    let slow = config(Some(&format!("(max_fly_speed: {FLY_SPEED_MIN})")), &[]);
    assert_eq!(slow.default_role_flight().max_fly_speed, FLY_SPEED_MIN);
    assert!(!slow.default_role_flight().fly, "allow_flight unset");
    // Outside the table: refused, never clamped silently.
    for level in [FLY_SPEED_MAX + 1, FLY_SPEED_MIN - 1, i8::MAX] {
        let text = format!("(max_fly_speed: {level})");
        let found = errors(Some(&text), &[]);
        assert_eq!(found.len(), 1, "{level}: {found:?}");
        assert_eq!(found[0].0, "max_fly_speed");
    }
    // Not an `i8`: a parse error, not a wrapped value.
    assert_eq!(errors(Some("(max_fly_speed: 300)"), &[]).len(), 1);
}

#[test]
fn environment_overrides_the_file() {
    let file = "(seed: 1, spawn_pregen_radius: 2, bind_addr: \"127.0.0.2:6000\", edit_burst: 3)";
    let config = config(Some(file), &[(env::SEED, "5")]);
    assert_eq!(config.seed.value, 5);
    assert_eq!(config.seed.origin, ConfigOrigin::Env { name: env::SEED });
    assert_eq!(config.spawn_pregen_radius.value, 2);
    assert_eq!(config.spawn_pregen_radius.origin, ConfigOrigin::file(PATH));
    assert_eq!(config.bind_addr.value, addr("127.0.0.2:6000"));
    assert_eq!(config.edit_limits().burst, 3);
    // Not in the file: the default.
    assert_eq!(config.max_players.origin, ConfigOrigin::Default);
}

#[test]
fn world_name_and_folder_from_each_source() {
    let defaults = config(None, &[]);
    assert_eq!(defaults.world_name.value, DEFAULT_WORLD_NAME);
    assert_eq!(defaults.worlds_dir.value, Path::new(DEFAULT_WORLDS_DIR));
    let file = "(world_name: \"from_file\", worlds_dir: \"saves/worlds\")";
    let from_file = config(Some(file), &[]);
    assert_eq!(from_file.world_name.value, "from_file");
    assert_eq!(from_file.worlds_dir.value, Path::new("saves/worlds"));
    let from_env = config(
        Some(file),
        &[(env::WORLD, "from-env"), (env::WORLDS_DIR, "/srv/worlds")],
    );
    assert_eq!(from_env.world_name.value, "from-env");
    assert_eq!(
        from_env.world_name.origin,
        ConfigOrigin::Env { name: env::WORLD }
    );
    assert_eq!(from_env.worlds_dir.value, Path::new("/srv/worlds"));
}

#[test]
fn invalid_world_names_and_an_empty_folder_are_refused() {
    let too_long = "a".repeat(33);
    for name in ["", "My World", "../up", "con", too_long.as_str()] {
        let found = errors(None, &[(env::WORLD, name)]);
        assert_eq!(
            found,
            [("world_name".to_owned(), "env VOXEL_WORLD".to_owned())],
            "{name:?}"
        );
    }
    assert_eq!(
        errors(Some("(worlds_dir: \"\")"), &[]),
        [("worlds_dir".to_owned(), PATH.to_owned())]
    );
}

#[test]
fn the_caller_default_worlds_folder_never_beats_a_set_one() {
    let mut solo = config(None, &[]);
    solo.default_worlds_dir(PathBuf::from("user/data/worlds"));
    assert_eq!(solo.worlds_dir.value, Path::new("user/data/worlds"));
    assert_eq!(solo.worlds_dir.origin, ConfigOrigin::Default);
    let mut set = config(None, &[(env::WORLDS_DIR, "mine")]);
    set.default_worlds_dir(PathBuf::from("user/data/worlds"));
    assert_eq!(set.worlds_dir.value, Path::new("mine"));
}

#[test]
fn unknown_key_is_refused_with_its_position() {
    // The netcode key in particular: a secret never goes in the file.
    let file = "(\n    version: 1,\n    netcode_key: \"00\",\n)";
    let errors = load(Some(file), &[]).unwrap_err();
    let [error] = errors.as_slice() else {
        panic!("expected one error: {errors}");
    };
    assert!(error.message.contains("netcode_key"), "{error}");
    assert!(error.to_string().starts_with("server.ron:3:"), "{error}");
}

#[test]
fn every_error_is_reported_at_once() {
    let file = "(streaming_radius: 99, max_players: 0, log_filter: \"info,[[\")";
    let found = errors(Some(file), &[(env::SEED, "abc"), (env::ALLOW_LAN, "true")]);
    let fields: Vec<_> = found.iter().map(|(field, _)| field.as_str()).collect();
    assert_eq!(
        fields,
        [
            "allow_lan",
            "seed",
            "max_players",
            "streaming_radius",
            "log_filter"
        ],
        "{found:?}"
    );
    assert_eq!(found[1].1, "env VOXEL_SEED");
    assert_eq!(found[2].1, PATH);
}

#[test]
fn another_file_version_is_refused() {
    assert_eq!(
        errors(Some("(version: 2)"), &[]),
        [("version".to_owned(), PATH.to_owned())]
    );
}

#[test]
fn deprecated_address_variable_is_read_with_a_warning() {
    let loaded = load(None, &[(env::SERVER_ADDR, "127.0.0.3:5000")]).unwrap();
    assert_eq!(loaded.config.bind_addr.value, addr("127.0.0.3:5000"));
    assert_eq!(
        loaded.config.bind_addr.origin,
        ConfigOrigin::Env {
            name: env::SERVER_ADDR
        }
    );
    let [warning] = loaded.warnings.as_slice() else {
        panic!("expected one warning: {:?}", loaded.warnings);
    };
    assert!(
        warning.contains("deprecated") && warning.contains(env::BIND_ADDR),
        "{warning}"
    );

    // Both set: the new name wins, the warning says the old one is ignored.
    let loaded = load(
        None,
        &[
            (env::SERVER_ADDR, "127.0.0.3:5000"),
            (env::BIND_ADDR, "127.0.0.4:5000"),
        ],
    )
    .unwrap();
    assert_eq!(loaded.config.bind_addr.value, addr("127.0.0.4:5000"));
    assert!(
        loaded.warnings[0].contains("ignored"),
        "{:?}",
        loaded.warnings
    );
    assert!(load(None, &[]).unwrap().warnings.is_empty());
}

/// `world_radius` (file) and `VOXEL_WORLD_RADIUS` were the finite world's radius before step
/// S3: an old `server.ron` still loads, the value now sizes the spawn area, with a warning;
/// the new names win.
#[test]
fn deprecated_world_radius_is_read_as_the_spawn_area_with_a_warning() {
    let loaded = load(Some("(world_radius: 4)"), &[]).unwrap();
    assert_eq!(loaded.config.spawn_pregen_radius.value, 4);
    assert_eq!(
        loaded.config.spawn_pregen_radius.origin,
        ConfigOrigin::file(PATH)
    );
    let [warning] = loaded.warnings.as_slice() else {
        panic!("expected one warning: {:?}", loaded.warnings);
    };
    assert!(
        warning.contains("world_radius is deprecated") && warning.contains("spawn_pregen_radius"),
        "{warning}"
    );

    let loaded = load(
        Some("(world_radius: 4, spawn_pregen_radius: 1)"),
        &[(env::WORLD_RADIUS, "2")],
    )
    .unwrap();
    // The variable overrides the file; its old name still counts.
    assert_eq!(loaded.config.spawn_pregen_radius.value, 2);
    assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
    assert!(
        loaded.warnings[0].contains("ignored"),
        "{:?}",
        loaded.warnings
    );
    assert!(loaded.warnings[1].contains(env::SPAWN_PREGEN_RADIUS));

    let loaded = load(
        Some("(world_radius: 4)"),
        &[(env::WORLD_RADIUS, "2"), (env::SPAWN_PREGEN_RADIUS, "0")],
    )
    .unwrap();
    assert_eq!(loaded.config.spawn_pregen_radius.value, 0);
    assert_eq!(
        loaded.config.spawn_pregen_radius.origin,
        ConfigOrigin::Env {
            name: env::SPAWN_PREGEN_RADIUS
        }
    );
    assert!(
        loaded.warnings[1].contains("ignored"),
        "{:?}",
        loaded.warnings
    );
    // An old radius above the new ceiling is an error, not a silent clamp, naming the key
    // actually written.
    let errors = load(Some("(world_radius: 16)"), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    assert!(errors.to_string().contains("world_radius"), "{errors}");
    let errors = load(None, &[(env::WORLD_RADIUS, "16")]).unwrap_err();
    assert!(errors.to_string().contains("world_radius"), "{errors}");
    let errors = load(Some("(spawn_pregen_radius: 16)"), &[]).unwrap_err();
    assert!(!errors.to_string().contains("world_radius"), "{errors}");
}

#[test]
fn solo_ignores_the_client_meaning_of_the_old_address_variable() {
    let vars = [(env::SERVER_ADDR, "192.168.1.10:5000")];
    let loaded = load_integrated(&lookup(&vars)).unwrap();
    assert_eq!(loaded.config.bind_addr.value, DEFAULT_BIND_ADDR);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    // The dedicated server reads it, and refuses this LAN address without the flag.
    assert!(load(None, &vars).is_err());
}

/// Failed before: the default was the folder of the machine that compiled the server, so a built
/// one did not start anywhere else. (The order and the refusal: `game_content`'s `content_dir`.)
#[test]
fn the_content_is_looked_for_beside_the_executable_too() {
    let beside = std::env::current_exe().unwrap().with_file_name("content");
    let nowhere = Sourced::new(beside.clone(), ConfigOrigin::Default);
    let error = disk::default_content_dirs()
        .check(&nowhere, |_| false)
        .unwrap_err()
        .to_string();
    let first = error.find(&format!("- {}", beside.display()));
    let repository = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let second = error.find(&format!("- {}", repository.display()));
    assert!(first.is_some() && first < second, "{error}");
}

#[test]
fn a_named_config_file_must_exist() {
    let vars = [(env::SERVER_CONFIG, "does/not/exist/server.ron")];
    for result in [
        load_dedicated(&lookup(&vars)),
        load_integrated(&lookup(&vars)),
    ] {
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("does/not/exist/server.ron"), "{error}");
    }
    assert!(!Path::new("does/not/exist/server.ron").exists());
}

#[test]
fn exposure_is_checked_on_the_merged_values() {
    let lan = "(bind_addr: \"192.168.1.10:5000\")";
    // LAN address from the file, no flag anywhere.
    assert_eq!(
        errors(Some(lan), &[]),
        [("bind_addr".to_owned(), PATH.to_owned())]
    );
    // The flag from the environment allows it.
    let config = config(Some(lan), &[(env::ALLOW_LAN, "1")]);
    assert_eq!(config.exposure(), Exposure::Lan);
    // The file allows LAN, the environment takes it back.
    let both = "(bind_addr: \"192.168.1.10:5000\", allow_lan: true)";
    assert_eq!(config_exposure(Some(both), &[]), Some(Exposure::Lan));
    assert_eq!(config_exposure(Some(both), &[(env::ALLOW_LAN, "0")]), None);
    // A loopback file with every-interface or public addresses from the environment: always
    // refused, LAN flag or not.
    for bad in ["0.0.0.0:5000", "[::]:5000", "8.8.8.8:5000"] {
        let vars = [(env::BIND_ADDR, bad), (env::ALLOW_LAN, "1")];
        assert_eq!(
            errors(Some("(allow_lan: true)"), &vars),
            [("bind_addr".to_owned(), "env VOXEL_BIND_ADDR".to_owned())],
            "{bad}"
        );
        // Through the deprecated name too.
        assert!(load(None, &[(env::SERVER_ADDR, bad), (env::ALLOW_LAN, "1")]).is_err());
    }
}

fn config_exposure(file: Option<&str>, vars: &[(&str, &str)]) -> Option<Exposure> {
    load(file, vars).ok().map(|loaded| loaded.config.exposure())
}

/// Every bounded file-only setting, driven by the settings table: its minimum and its maximum
/// load, and one past either is refused, naming the setting (past a code ceiling: "never
/// raise it"). One below a minimum of 0 is negative, which an unsigned setting does not even
/// read (a parse error).
#[test]
fn every_bounded_file_setting_accepts_its_range_and_refuses_one_past_it() {
    let bounds = file_setting_bounds();
    assert!(
        bounds.len() >= 30,
        "the table lost its bounds: {}",
        bounds.len()
    );
    let bound = |field: &str| {
        bounds
            .iter()
            .find(|b| b.field == field)
            .unwrap_or_else(|| panic!("{field} is not a bounded setting"))
    };
    // The settings checked against one another, set so that only the bounds of the setting
    // under test can fail, wherever it is in its range.
    let context = [
        (
            "streaming_bytes_per_tick",
            bound("streaming_bytes_per_tick").min,
        ),
        ("streaming_burst_bytes", bound("streaming_burst_bytes").max),
        ("max_modified_chunks", bound("max_modified_chunks").max),
        (
            "max_modified_chunks_per_client",
            bound("max_modified_chunks_per_client").min,
        ),
        (
            "shutdown_save_timeout_ms",
            bound("shutdown_save_timeout_ms").max,
        ),
        (
            "shutdown_close_reserve_ms",
            bound("shutdown_close_reserve_ms").min,
        ),
        ("generation_max_tasks", bound("generation_max_tasks").min),
        // With the queue's floor (`generation_max_tasks + max_players`, step S4c-5c, plus two
        // far view loads per far build task, ADR 0046).
        ("max_players", 1),
        ("far_max_build_tasks", bound("far_max_build_tasks").min),
        ("db_queue_capacity", bound("db_queue_capacity").max),
    ];
    let file = |field: &str, value: i64| {
        let mut text = format!("({field}: {value}");
        for (other, other_value) in context {
            if other != field {
                text.push_str(&format!(", {other}: {other_value}"));
            }
        }
        text.push(')');
        text
    };
    let refused = |text: &str| -> Vec<game_content::config::ConfigError> {
        load(Some(text), &[]).unwrap_err().as_slice().to_vec()
    };
    for b in &bounds {
        for value in [b.min, b.max] {
            let text = file(b.field, value);
            if let Err(errors) = load(Some(&text), &[]) {
                panic!("{text}: {errors}");
            }
        }
        let above = file(b.field, b.max + 1);
        let expected = if b.ceiling {
            "never raise it"
        } else {
            "out of range"
        };
        let found = refused(&above);
        assert!(
            found
                .iter()
                .any(|e| e.field == b.field && e.message.contains(expected)),
            "{above}: {found:?}"
        );
        let below = file(b.field, b.min - 1);
        let found = refused(&below);
        if b.min > 0 {
            assert!(
                found
                    .iter()
                    .any(|e| e.field == b.field && e.message.contains("out of range")),
                "{below}: {found:?}"
            );
        } else {
            assert!(!found.is_empty(), "{below}");
        }
    }
}

/// The ceilings written by hand (fields an environment variable may set, or outside the
/// table): the code constant may be lowered, never raised.
#[test]
fn a_setting_may_lower_a_ceiling_never_raise_it() {
    let at = |field: &str, value: i64| format!("({field}: {value})");
    let ceiling = MAX_PLAYERS as i64;
    // The database queue holds a request per player (a `load_test` build's ceiling needs more
    // than the default).
    let at_ceiling = format!("(max_players: {ceiling}, db_queue_capacity: 65536)");
    assert!(load(Some(&at_ceiling), &[]).is_ok());
    assert!(load(Some(&at("max_players", 2)), &[]).is_ok());
    let errors = load(Some(&at("max_players", ceiling + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    let errors = load(Some(&at("max_players", 0)), &[]).unwrap_err();
    assert!(errors.to_string().contains("out of range"), "{errors}");
    // The spawn area may be a single chunk, not more than the ceiling.
    let at_zero = config(Some("(spawn_pregen_radius: 0)"), &[]);
    assert_eq!(at_zero.spawn_pregen_radius.value, 0);
    assert!(
        load(
            Some(&at(
                "spawn_pregen_radius",
                i64::from(MAX_SPAWN_PREGEN_RADIUS)
            )),
            &[]
        )
        .is_ok()
    );
    let errors = load(
        Some(&at(
            "spawn_pregen_radius",
            i64::from(MAX_SPAWN_PREGEN_RADIUS) + 1,
        )),
        &[],
    )
    .unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    assert!(load(Some("(spawn_pregen_radius: -1)"), &[]).is_err());
}

/// The generation pool: 0 is automatic (the default), any count up to the ceiling.
#[test]
fn generation_threads_are_automatic_at_zero_and_capped() {
    let ceiling = MAX_GENERATION_THREADS;
    for threads in [0, 1, ceiling] {
        let loaded = config(Some(&format!("(generation_threads: {threads})")), &[]);
        assert_eq!(loaded.world_limits().generation_threads, threads);
        let integrated = loaded.integrated_world_limits().generation_threads;
        if threads == 0 {
            let cores = bevy::tasks::available_parallelism();
            assert_eq!(integrated, integrated_generation_threads(cores));
        } else {
            assert_eq!(integrated, threads, "what the file says");
        }
    }
    let errors = load(Some(&format!("(generation_threads: {})", ceiling + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    assert!(load(Some("(generation_threads: -1)"), &[]).is_err());
}

/// A lowered cylinder and byte budget reach the streaming limits; the burst is at least the
/// per-tick budget.
#[test]
fn lowered_streaming_settings_reach_the_streaming_limits() {
    // The cylinder of a lowered setting.
    let lowered = config(
        Some("(streaming_radius: 4, streaming_half_height: 2, streaming_window: 9)"),
        &[],
    );
    assert_eq!(lowered.interest(), Interest::new(4, 2).unwrap());
    let limits = lowered.streaming_limits();
    assert_eq!(
        (limits.interest, limits.window),
        (Interest::new(4, 2).unwrap(), 9)
    );
    // Dedicated: a view distance request is capped by `streaming_radius` (no explicit cap).
    assert_eq!(limits.max_view_radius, None);
    // The byte budget and the abuse threshold, with their bounds.
    let budget = config(
        Some(
            "(streaming_bytes_per_tick: 1000, streaming_burst_bytes: 5000, \
             streaming_ack_abuse_threshold: 3)",
        ),
        &[],
    );
    let limits = budget.streaming_limits();
    assert_eq!(
        (
            limits.bytes_per_tick,
            limits.burst_bytes,
            limits.ack_abuse_threshold
        ),
        (1000, 5000, 3)
    );
    for (file, expected) in [
        ("(streaming_bytes_per_tick: 0)", "out of range"),
        ("(streaming_bytes_per_tick: 2097153)", "never raise it"),
        ("(streaming_burst_bytes: 16777217)", "never raise it"),
        ("(streaming_ack_abuse_threshold: 0)", "out of range"),
        (
            "(streaming_bytes_per_tick: 5000, streaming_burst_bytes: 4999)",
            "must be at least",
        ),
    ] {
        let errors = load(Some(file), &[]).unwrap_err();
        assert!(errors.to_string().contains(expected), "{file}: {errors}");
    }
    // Below the lower bound that keeps `Interest::drawn` non-empty.
    assert!(load(Some("(streaming_radius: 1)"), &[]).is_err());
}

/// The modified chunks caps: the quota is at most the global cap, and an unset quota follows
/// a lowered cap.
#[test]
fn the_modified_chunks_quota_is_at_most_the_global_cap() {
    let max = MAX_MODIFIED_CHUNKS;
    assert!(load(Some(&format!("(max_modified_chunks: {max})")), &[]).is_ok());
    let errors = load(Some(&format!("(max_modified_chunks: {})", max + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    let lowered = config(Some("(max_modified_chunks: 2)"), &[]);
    assert_eq!(
        lowered.max_modified_chunks_per_client.value, 2,
        "an unset quota follows the lowered cap"
    );
    let errors = load(
        Some("(max_modified_chunks: 2, max_modified_chunks_per_client: 3)"),
        &[],
    )
    .unwrap_err();
    assert!(
        errors
            .to_string()
            .contains("max_modified_chunks_per_client")
            && errors.to_string().contains("at most that"),
        "{errors}"
    );
    let caps = config(
        Some("(max_modified_chunks: 2, max_modified_chunks_per_client: 1)"),
        &[],
    )
    .world_limits()
    .modified_caps();
    assert_eq!((caps.global, caps.per_client), (2, 1));
    assert!(load(Some("(max_modified_chunks_per_client: 0)"), &[]).is_err());
}

/// Every world limit, lowered, reaches `WorldLimits`.
#[test]
fn lowered_world_settings_reach_the_world_limits() {
    let lowered = config(
        Some(
            "(generation_tasks_per_tick: 2, generation_max_tasks: 3, \
             generation_results_per_tick: 4, generation_threads: 7, \
             chunk_unload_delay_ticks: 5, max_modified_chunks: 6, \
             max_modified_chunks_per_client: 6, chunk_load_retry_ticks: 8, \
             chunk_checkpoint_edits: 9, chunk_checkpoints_per_tick: 10, \
             chunk_checkpoint_age_ticks: 11, max_journal_rows: 1200, \
             max_unload_waits: 13, world_clock_save_interval_ticks: 31, \
             block_updates_per_tick: 14, \
             support_catch_up_per_tick: 15, collapse_max_cells: 16, \
             fluid_updates_per_tick: 17, fluid_updates_per_chunk_per_tick: 18, \
             fluid_borders_per_tick: 19, scheduled_changes_per_tick: 20, \
             scheduled_changes_per_chunk_per_tick: 21, max_scheduled_per_chunk: 22, \
             revert_retry_ticks: 23, fall_max_column_cells: 24, fall_max_distance: 25, \
             fall_retry_ticks: 26, push_retry_ticks: 27, responses_per_tick: 28, \
             responses_per_chunk_per_tick: 29, max_response_chain: 30, \
             timed_changes_per_tick: 32, timed_changes_per_chunk_per_tick: 33, \
             timed_checks_per_tick: 34, spread_changes_per_tick: 35, \
             spread_changes_per_chunk_per_tick: 36, spread_checks_per_tick: 37, \
             max_spreads_per_chunk: 38)",
        ),
        &[],
    );
    assert_eq!(
        lowered.world_limits(),
        WorldLimits {
            generation_tasks_per_tick: 2,
            generation_max_tasks: 3,
            generation_results_per_tick: 4,
            generation_threads: 7,
            unload_delay_ticks: 5,
            max_modified_chunks: 6,
            max_modified_chunks_per_client: 6,
            load_retry_ticks: 8,
            checkpoint_edits: 9,
            checkpoints_per_tick: 10,
            checkpoint_age_ticks: 11,
            max_journal_rows: 1200,
            max_unload_waits: 13,
            world_clock_save_interval_ticks: 31,
            block_updates_per_tick: 14,
            support_catch_up_per_tick: 15,
            collapse_max_cells: 16,
            flow: crate::edit::FlowBudget {
                updates: 17,
                per_chunk: 18,
                borders: 19,
            },
            schedule: crate::edit::ScheduleLimits {
                per_tick: 20,
                per_chunk: 21,
                max_per_chunk: 22,
                retry_ticks: 23,
            },
            falls: crate::edit::FallLimits {
                column: 24,
                distance: 25,
                retry_ticks: 26,
            },
            push_retry_ticks: 27,
            responses: crate::edit::ResponseLimits {
                per_tick: 28,
                per_chunk: 29,
                max_chain: 30,
                retry_ticks: 23,
            },
            timed: crate::edit::TimedLimits {
                per_tick: 32,
                per_chunk: 33,
                checks: 34,
                retry_ticks: 23,
            },
            spreads: crate::edit::SpreadLimits {
                per_tick: 35,
                per_chunk: 36,
                checks: 37,
                max_per_chunk: 38,
                retry_ticks: 23,
            },
        }
    );
}

#[test]
fn debug_and_display_never_show_the_key_nor_display_the_seed() {
    let hex = "ab".repeat(32);
    let config = config(None, &[(env::NETCODE_KEY, &hex), (env::SEED, "987654321")]);
    assert_eq!(config.netcode_key(), [0xab; 32]);
    let debug = format!("{config:?}");
    // 0xab = 171: neither the hex text nor the bytes.
    assert!(
        !debug.contains("ab, ab") && !debug.contains("171"),
        "{debug}"
    );
    assert!(!debug.to_lowercase().contains(&hex), "{debug}");
    assert!(debug.contains("REDACTED"), "{debug}");
    let display = config.to_string();
    assert!(
        !display.contains("171") && !display.contains(&hex),
        "{display}"
    );
    assert!(
        !display.contains("987654321"),
        "the seed is debug only: {display}"
    );
    assert!(
        display.contains("netcode_key = [REDACTED] (env VOXEL_NETCODE_KEY)"),
        "{display}"
    );
}

#[test]
fn key_errors_never_echo_the_value() {
    let found = load(None, &[(env::NETCODE_KEY, "secretzz")])
        .unwrap_err()
        .to_string();
    assert!(!found.contains("secretzz"), "{found}");
    assert!(found.contains("VOXEL_NETCODE_KEY"), "{found}");
}

#[test]
fn key_from_a_file() {
    let read = |path: &Path| -> io::Result<String> {
        assert_eq!(path, Path::new("/run/secrets/key"));
        Ok(format!("{}\n", "01".repeat(32)))
    };
    let load_with = |vars: &[(&str, &str)]| {
        ServerConfig::load(&Sources {
            file: None,
            env: &lookup(vars),
            read_secret_file: &read,
        })
    };
    let loaded = load_with(&[(env::NETCODE_KEY_FILE, "/run/secrets/key")]).unwrap();
    assert_eq!(loaded.config.netcode_key(), [1; 32]);
    assert_eq!(
        loaded.config.netcode_key.origin,
        ConfigOrigin::Env {
            name: env::NETCODE_KEY_FILE
        }
    );
    // Both variables: ambiguous, refused.
    let both = [
        (env::NETCODE_KEY_FILE, "/run/secrets/key"),
        (env::NETCODE_KEY, "01"),
    ];
    assert!(load_with(&both).is_err());
    // An unreadable file names the path.
    let found = load(None, &[(env::NETCODE_KEY_FILE, "/missing")])
        .unwrap_err()
        .to_string();
    assert!(found.contains("/missing"), "{found}");
}

#[test]
fn template_parses_back_to_the_defaults() {
    let text = ServerConfig::template().unwrap();
    let layer: ServerConfigLayer = parse_layer(&text, "server.ron.example").unwrap();
    // Every field is present (a missing one would also resolve to its default, unnoticed),
    // except the optional `content_dir`, whose default is a path of the build machine, and
    // `seed`, which is a request once written.
    assert_eq!(
        layer,
        ServerConfigLayer {
            version: Some(CONFIG_VERSION),
            bind_addr: Some(DEFAULT_BIND_ADDR),
            allow_lan: Some(false),
            max_players: Some(DEFAULT_MAX_PLAYERS),
            world_name: Some(DEFAULT_WORLD_NAME.to_owned()),
            worlds_dir: Some(PathBuf::from(DEFAULT_WORLDS_DIR)),
            // Described in the header, not written: a seed in the file is a request.
            seed: None,
            // Deprecated: never written.
            world_radius: None,
            spawn_pregen_radius: Some(DEFAULT_SPAWN_PREGEN_RADIUS),
            content_dir: None,
            // Every file-only setting, at the default of its row in the settings table.
            ..ServerConfigLayer::file_defaults()
        }
    );
    // And loads to the same effective values as no file at all.
    let (from_template, defaults) = (config(Some(&text), &[]), config(None, &[]));
    let value = |line: &str| line.rsplit_once(" (").map(|(value, _)| value.to_owned());
    let (a, b) = (from_template.to_string(), defaults.to_string());
    assert_eq!(a.lines().count(), b.lines().count());
    for (a, b) in a.lines().zip(b.lines()) {
        assert_eq!(value(a), value(b));
    }
    assert_eq!(from_template.seed.value, defaults.seed.value);
    // Not a request: a world created with another seed still opens.
    assert_eq!(from_template.seed.origin, ConfigOrigin::Default);
    assert!(
        text.contains(&format!("(default: {DEFAULT_SEED})")),
        "{text}"
    );
}

/// In single player the link is in memory: the network flow-control limits get the
/// integrated defaults unless set explicitly (a radius of 32 could not fill at the default budget).
/// The dedicated server keeps its defaults.
#[test]
fn the_integrated_flow_limits_are_the_ceilings_unless_set_explicitly() {
    let defaults = config(None, &[]);
    let integrated = defaults.integrated_streaming_limits();
    assert_eq!(integrated.window, INTEGRATED_WINDOW);
    assert_eq!(integrated.bytes_per_tick, INTEGRATED_BYTES_PER_TICK);
    assert_eq!(integrated.burst_bytes, INTEGRATED_BURST_BYTES);
    let dedicated = defaults.streaming_limits();
    assert_eq!(dedicated.window, DEFAULT_WINDOW);
    assert_eq!(dedicated.bytes_per_tick, DEFAULT_BYTES_PER_TICK);
    assert_eq!(dedicated.burst_bytes, DEFAULT_BURST_BYTES);
    let explicit = config(
        Some("(streaming_window: 16, streaming_bytes_per_tick: 65536, streaming_burst_bytes: 131072)"),
        &[],
    )
    .integrated_streaming_limits();
    assert_eq!(explicit.window, 16);
    assert_eq!(explicit.bytes_per_tick, 65536);
    assert_eq!(explicit.burst_bytes, 131072);
}

/// ADR 0014, amendment of 2026-12-10: in single player, the view distance is capped by the
/// code ceiling, not by the default `streaming_radius`; an explicit `streaming_radius` caps
/// it as on a dedicated server. Either way a client that never asked gets `streaming_radius`.
#[test]
fn the_integrated_view_distance_cap_is_the_ceiling_unless_set_explicitly() {
    let defaults = config(None, &[]).integrated_streaming_limits();
    assert_eq!(defaults.max_view_radius, Some(MAX_STREAMING_RADIUS));
    assert_eq!(defaults.interest, Interest::DEFAULT);
    let explicit = config(Some("(streaming_radius: 12)"), &[]).integrated_streaming_limits();
    assert_eq!(explicit.max_view_radius, Some(12));
    assert_eq!(explicit.interest.radius(), 12);
    // Set to the default value, but explicitly: still the owner's choice.
    let same = config(Some("(streaming_radius: 8)"), &[]).integrated_streaming_limits();
    assert_eq!(same.max_view_radius, Some(8));
    // The rest is the dedicated server's.
    let cooldown = config(Some("(view_distance_cooldown_ticks: 7)"), &[]);
    assert_eq!(
        cooldown.integrated_streaming_limits().view_cooldown_ticks,
        7
    );
    assert_eq!(
        cooldown.integrated_streaming_limits().max_view_radius,
        Some(MAX_STREAMING_RADIUS),
        "another field set explicitly does not count"
    );
}

/// The view bonus of the send order: default 50, 0 to 90, the same for both servers.
#[test]
fn the_streaming_view_bonus_is_bounded() {
    assert_eq!(
        config(None, &[]).streaming_limits().view_bonus,
        DEFAULT_VIEW_BONUS
    );
    for bonus in [0, 90] {
        let loaded = config(Some(&format!("(streaming_view_bonus: {bonus})")), &[]);
        assert_eq!(loaded.streaming_limits().view_bonus, bonus);
        assert_eq!(loaded.integrated_streaming_limits().view_bonus, bonus);
    }
    let errors = load(Some("(streaming_view_bonus: 91)"), &[]).unwrap_err();
    assert!(
        errors.to_string().contains("streaming_view_bonus"),
        "{errors}"
    );
}

/// The world database settings (ADR 0006 amendment of 2026-12-10): defaults, the file's
/// values in `DbSettings`, every range error at once.
#[test]
fn database_settings_come_from_the_file_within_their_ranges() {
    let defaults = config(None, &[]).database_settings();
    assert_eq!(defaults, game_persistence::DbSettings::default());
    let set = config(
        Some(
            "(db_full_sync: true, db_checkpoint_interval_secs: 3, db_busy_timeout_ms: 250, \
             db_commit_retry_ms: 1500, db_journal_size_limit_mib: 2, db_read_connections: 4, db_queue_capacity: 80, \
             db_quick_check: false, generation_max_tasks: 62, far_max_build_tasks: 1)",
        ),
        &[],
    )
    .database_settings();
    assert_eq!(
        set,
        game_persistence::DbSettings {
            durability: game_persistence::Durability::Full,
            checkpoint_interval: std::time::Duration::from_secs(3),
            busy_timeout: std::time::Duration::from_millis(250),
            commit_retry: std::time::Duration::from_millis(1_500),
            journal_size_limit: 2 * 1024 * 1024,
            read_connections: 4,
            queue_capacity: 80,
            quick_check: false,
        }
    );
    let fields: Vec<String> = errors(
        Some(
            "(db_checkpoint_interval_secs: 0, db_busy_timeout_ms: 60001, \
             db_commit_retry_ms: 60001, db_journal_size_limit_mib: 0, db_read_connections: 9, db_queue_capacity: 15, \
             generation_max_tasks: 8, max_players: 4, far_max_build_tasks: 1)",
        ),
        &[],
    )
    .into_iter()
    .map(|(field, _)| field)
    .collect();
    assert_eq!(
        fields,
        [
            "db_checkpoint_interval_secs",
            "db_busy_timeout_ms",
            "db_commit_retry_ms",
            "db_journal_size_limit_mib",
            "db_read_connections",
            "db_queue_capacity",
        ]
    );
}

/// The metrics file (ADR 0030, step LT-2a): off by default and for a blank path, a path
/// otherwise; the interval in whole ticks.
#[test]
fn the_metrics_file_is_off_unless_a_path_is_given() {
    let default = config(None, &[]);
    assert_eq!(default.metrics_file_path(), None);
    assert_eq!(default.metrics_interval_ticks(), 30, "one row a second");
    assert_eq!(
        config(Some("(metrics_file: \"  \")"), &[]).metrics_file_path(),
        None
    );
    let set = config(
        Some("(metrics_file: \"runs/load.jsonl\", metrics_interval_ms: 100)"),
        &[],
    );
    assert_eq!(
        set.metrics_file_path(),
        Some(PathBuf::from("runs/load.jsonl"))
    );
    assert_eq!(set.metrics_interval_ticks(), 3);
    let found = errors(Some("(metrics_interval_ms: 99)"), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "metrics_interval_ms");
}

/// A shipped build never lets a `server.ron` past the measured ceiling (ADR 0029); the code
/// constant is the default.
#[cfg(not(feature = "load_test"))]
#[test]
fn a_shipped_build_allows_sixteen_players_at_most() {
    assert_eq!(MAX_PLAYERS, DEFAULT_MAX_PLAYERS);
    assert_eq!(MAX_PLAYERS, 16);
    let errors = load(Some("(max_players: 17)"), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
}

/// A `load_test` build (ADR 0030, step LT-3) takes a thousand bots, still with the database
/// queue's room for each of them, and keeps the shipped default.
#[cfg(feature = "load_test")]
#[test]
fn a_load_test_build_takes_a_thousand_players_with_their_database_queue() {
    assert_eq!(MAX_PLAYERS, LOAD_TEST_MAX_PLAYERS);
    assert_eq!(config(None, &[]).max_players.value, DEFAULT_MAX_PLAYERS);
    let thousand = config(Some("(max_players: 1000, db_queue_capacity: 2048)"), &[]);
    assert_eq!(thousand.max_players.value, 1000);
    // The queue must hold a request per player plus the generation's: refused below.
    let found = errors(Some("(max_players: 1000)"), &[]);
    assert!(
        found.iter().any(|(field, _)| field == "db_queue_capacity"),
        "{found:?}"
    );
    assert!(
        load(
            Some(&format!("(max_players: {})", LOAD_TEST_MAX_PLAYERS + 1)),
            &[]
        )
        .is_err()
    );
}

/// Step D5-5c2: `admins` lists player numbers, file only, checked at load.
#[test]
fn admins_are_player_numbers_listed_once() {
    let config = load(Some("(admins: [3, 7])"), &[]).unwrap().config;
    let ids: Vec<u32> = config
        .initial_admins()
        .into_iter()
        .map(game_protocol::PlayerId::get)
        .collect();
    assert_eq!(ids, [3, 7]);
    assert!(
        load(Some("()"), &[])
            .unwrap()
            .config
            .initial_admins()
            .is_empty()
    );
    for bad in ["(admins: [0])", "(admins: [4, 4])"] {
        let found = errors(Some(bad), &[]);
        assert!(
            found.iter().any(|(field, _)| field == "admins"),
            "{bad}: {found:?}"
        );
    }
    let too_many = format!(
        "(admins: [{}])",
        (1..=65)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(
        errors(Some(&too_many), &[])
            .iter()
            .any(|(field, _)| field == "admins")
    );
}

/// ADR 0032 (step IM-4): the interest radius never passes the drawn terrain. Set past it, the
/// start is refused; left to its default, it follows a lowered `streaming_radius`.
#[test]
fn the_interest_radius_stays_within_the_drawn_terrain() {
    let default = config(None, &[]).interest_limits();
    assert_eq!(
        (
            default.radius,
            default.hysteresis,
            default.crossings_per_tick
        ),
        (4, 1, 256)
    );
    assert_eq!(
        (
            default.max_visible,
            default.swap_margin,
            default.cap_recomputes_per_tick
        ),
        (64, 8, 32)
    );
    let capped = config(
        Some("(interest_max_visible: 5, interest_swap_margin: 0, interest_cap_recomputes_per_tick: 7)"),
        &[],
    )
    .interest_limits();
    assert_eq!(
        (
            capped.max_visible,
            capped.swap_margin,
            capped.cap_recomputes_per_tick
        ),
        (5, 0, 7)
    );
    let lowered = config(Some("(streaming_radius: 4)"), &[]).interest_limits();
    assert_eq!(lowered.radius, 2, "the default follows the drawn radius");
    let set = config(
        Some("(entity_interest_radius: 3, entity_interest_hysteresis: 2, interest_crossings_per_tick: 9)"),
        &[],
    )
    .interest_limits();
    assert_eq!(
        (set.radius, set.hysteresis, set.crossings_per_tick),
        (3, 2, 9)
    );
    let refused = errors(
        Some("(streaming_radius: 4, entity_interest_radius: 3)"),
        &[],
    );
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0].0, "entity_interest_radius");
}

/// Failed before: the server only logged a warning, and the first client of the local network to
/// ask for the netcode id of a player `admins` names was an administrator.
#[test]
fn admins_are_refused_where_anybody_could_join_as_one() {
    let dir = std::env::temp_dir().join(format!("voxel-forgeable-admins-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("server.ron");
    let name = path.to_str().unwrap();
    let start = |text: &str, key: Option<&str>| {
        std::fs::write(&path, text).unwrap();
        let mut vars = vec![(env::SERVER_CONFIG, name)];
        vars.extend(key.map(|key| (env::NETCODE_KEY, key)));
        load_dedicated(&lookup(&vars)).map(|loaded| loaded.config)
    };
    let lan = "(bind_addr: \"192.168.1.10:5000\", allow_lan: true, admins: [1])";
    let error = format!("{:#}", start(lan, None).unwrap_err());
    for said in ["admins", "192.168.1.10:5000", env::NETCODE_KEY] {
        assert!(error.contains(said), "{said} missing: {error}");
    }
    // The public key written out is the same public key.
    let public_key = "00".repeat(32);
    assert!(start(lan, Some(public_key.as_str())).is_err());
    // Each way out the message names.
    let own_key = "ab".repeat(32);
    let config = start(lan, Some(own_key.as_str())).unwrap();
    assert!(!config.identities_are_forgeable());
    assert!(
        !start("(admins: [1])", None)
            .unwrap()
            .identities_are_forgeable()
    );
    let no_admin = "(bind_addr: \"192.168.1.10:5000\", allow_lan: true)";
    assert!(start(no_admin, None).unwrap().identities_are_forgeable());
    // Single player reads the same file and ignores all three settings.
    std::fs::write(&path, lan).unwrap();
    assert!(load_integrated(&lookup(&[(env::SERVER_CONFIG, name)])).is_ok());
    std::fs::remove_dir_all(&dir).unwrap();
}
