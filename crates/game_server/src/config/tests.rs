//! `ServerConfig` loading: precedence, every error at once with its source, the deprecated
//! alias, the exposure barrier on merged values, ceilings, the secret key, the template.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use game_content::config::{ConfigErrors, ConfigOrigin, parse_layer};
use game_net::{DEV_PRIVATE_KEY, MAX_INPUT_MESSAGES_PER_FRAME};
use game_worldgen::DEFAULT_COLUMN_CACHE;

use super::*;
use crate::config::settings::{
    INTEGRATED_BURST_BYTES, INTEGRATED_BYTES_PER_TICK, INTEGRATED_WINDOW,
};
use crate::edit::{EDIT_BURST, EDIT_REFILL_TICKS, MAX_EDIT_REQUESTS_PER_FRAME};
use crate::streaming::{
    DEFAULT_ACK_ABUSE_THRESHOLD, DEFAULT_BURST_BYTES, DEFAULT_BYTES_PER_TICK, DEFAULT_VIEW_BONUS,
    DEFAULT_VIEW_COOLDOWN_TICKS, DEFAULT_WINDOW, Interest, MAX_HALF_HEIGHT, MAX_STREAMING_RADIUS,
    MAX_VIEW_COOLDOWN_TICKS,
};
use crate::world::{
    AUTO_GENERATION_THREADS, DEFAULT_GENERATION_MAX_TASKS, DEFAULT_GENERATION_RESULTS_PER_TICK,
    DEFAULT_GENERATION_TASKS_PER_TICK, DEFAULT_MAX_MODIFIED_CHUNKS,
    DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT, DEFAULT_SPAWN_PREGEN_RADIUS,
    DEFAULT_UNLOAD_DELAY_TICKS, MAX_GENERATION_MAX_TASKS, MAX_GENERATION_RESULTS_PER_TICK,
    MAX_GENERATION_TASKS_PER_TICK, MAX_GENERATION_THREADS, MAX_MODIFIED_CHUNKS,
    MAX_SPAWN_PREGEN_RADIUS, MAX_UNLOAD_DELAY_TICKS, WorldLimits,
};
use crate::world::{DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR};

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
        config.flight_policy(),
        crate::session::FlightPolicy::default()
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

/// Every acquire in flight may queue a load: the queue holds at least `generation_max_tasks`.
#[test]
fn the_database_queue_holds_every_acquire_in_flight() {
    let found = errors(
        Some("(generation_max_tasks: 200, db_queue_capacity: 199)"),
        &[],
    );
    assert!(
        found.iter().any(|e| e.0 == "db_queue_capacity"),
        "{found:?}"
    );
    assert!(
        load(
            Some("(generation_max_tasks: 200, db_queue_capacity: 200)"),
            &[]
        )
        .is_ok()
    );
}

#[test]
fn allow_flight_is_read_from_the_file_only() {
    let config = config(Some("(allow_flight: true)"), &[]);
    assert_eq!(config.allow_flight.origin, ConfigOrigin::file(PATH));
    let policy = config.flight_policy();
    assert!(policy.everyone && policy.host.is_none());
    assert_eq!(policy.max_fly_speed, crate::session::DEFAULT_MAX_FLY_SPEED);
    // A non-boolean is a parse error at its position, never a silent "no".
    let found = errors(Some("(allow_flight: 1)"), &[]);
    assert_eq!(found, [(String::new(), format!("{PATH}:1:15"))]);
}

#[test]
fn max_fly_speed_is_read_from_the_file_and_bounded_by_the_level_table() {
    use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};
    let fast = config(Some("(allow_flight: true, max_fly_speed: 6)"), &[]);
    assert_eq!(fast.max_fly_speed.origin, ConfigOrigin::file(PATH));
    assert_eq!(fast.flight_policy().max_fly_speed, FLY_SPEED_MAX);
    let slow = config(Some(&format!("(max_fly_speed: {FLY_SPEED_MIN})")), &[]);
    assert_eq!(slow.flight_policy().max_fly_speed, FLY_SPEED_MIN);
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

#[test]
fn a_setting_may_lower_a_ceiling_never_raise_it() {
    let at = |field: &str, value: i64| format!("({field}: {value})");
    for (field, ceiling) in [
        ("streaming_radius", i64::from(MAX_STREAMING_RADIUS)),
        ("streaming_half_height", i64::from(MAX_HALF_HEIGHT)),
        (
            "generation_tasks_per_tick",
            MAX_GENERATION_TASKS_PER_TICK as i64,
        ),
        ("generation_max_tasks", MAX_GENERATION_MAX_TASKS as i64),
        (
            "generation_results_per_tick",
            MAX_GENERATION_RESULTS_PER_TICK as i64,
        ),
        (
            "chunk_unload_delay_ticks",
            i64::from(MAX_UNLOAD_DELAY_TICKS),
        ),
        ("max_players", MAX_PLAYERS as i64),
        (
            "max_input_messages_per_frame",
            MAX_INPUT_MESSAGES_PER_FRAME as i64,
        ),
        (
            "max_edit_requests_per_frame",
            MAX_EDIT_REQUESTS_PER_FRAME as i64,
        ),
        (
            "view_distance_cooldown_ticks",
            i64::from(MAX_VIEW_COOLDOWN_TICKS),
        ),
        (
            "chunk_checkpoints_per_tick",
            crate::world::MAX_CHECKPOINTS_PER_TICK as i64,
        ),
        (
            "chunk_checkpoint_age_ticks",
            i64::from(crate::world::MAX_CHECKPOINT_AGE_TICKS),
        ),
        ("max_unload_waits", crate::world::MAX_UNLOAD_WAITS as i64),
    ] {
        assert!(load(Some(&at(field, ceiling)), &[]).is_ok(), "{field}");
        assert!(load(Some(&at(field, 2)), &[]).is_ok(), "{field}");
        let errors = load(Some(&at(field, ceiling + 1)), &[]).unwrap_err();
        assert!(errors.to_string().contains("never raise it"), "{errors}");
        let errors = load(Some(&at(field, 0)), &[]).unwrap_err();
        assert!(errors.to_string().contains("out of range"), "{errors}");
    }
    // The global journal cap has a floor above 1: a tiny cap would checkpoint every tick.
    let (floor, ceiling) = (
        crate::world::MIN_JOURNAL_ROWS as i64,
        crate::world::MAX_JOURNAL_ROWS_TOTAL as i64,
    );
    assert!(load(Some(&at("max_journal_rows", floor)), &[]).is_ok());
    assert!(load(Some(&at("max_journal_rows", ceiling)), &[]).is_ok());
    let errors = load(Some(&at("max_journal_rows", ceiling + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    let errors = load(Some(&at("max_journal_rows", floor - 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("out of range"), "{errors}");
    // The generation pool: 0 is automatic (the default), any count up to the ceiling.
    let ceiling = MAX_GENERATION_THREADS;
    for threads in [0, 1, ceiling] {
        let loaded = config(Some(&format!("(generation_threads: {threads})")), &[]);
        assert_eq!(loaded.world_limits().generation_threads, threads);
    }
    let errors = load(Some(&format!("(generation_threads: {})", ceiling + 1)), &[]).unwrap_err();
    assert!(errors.to_string().contains("never raise it"), "{errors}");
    assert!(load(Some("(generation_threads: -1)"), &[]).is_err());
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
    // The modified chunks caps: the quota is at most the global cap.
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
    // The world limits, lowered.
    let lowered = config(
        Some(
            "(generation_tasks_per_tick: 2, generation_max_tasks: 3, \
             generation_results_per_tick: 4, generation_threads: 7, \
             chunk_unload_delay_ticks: 5, max_modified_chunks: 6, \
             max_modified_chunks_per_client: 6, chunk_load_retry_ticks: 8, \
             chunk_checkpoint_edits: 9, chunk_checkpoints_per_tick: 10, \
             chunk_checkpoint_age_ticks: 11, max_journal_rows: 1200, \
             max_unload_waits: 13)",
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
            max_players: Some(MAX_PLAYERS),
            world_name: Some(DEFAULT_WORLD_NAME.to_owned()),
            worlds_dir: Some(PathBuf::from(DEFAULT_WORLDS_DIR)),
            // Described in the header, not written: a seed in the file is a request.
            seed: None,
            // Deprecated: never written.
            world_radius: None,
            spawn_pregen_radius: Some(DEFAULT_SPAWN_PREGEN_RADIUS),
            content_dir: None,
            streaming_radius: Some(Interest::DEFAULT.radius()),
            streaming_half_height: Some(Interest::DEFAULT.half_height()),
            streaming_window: Some(DEFAULT_WINDOW),
            streaming_bytes_per_tick: Some(DEFAULT_BYTES_PER_TICK),
            streaming_burst_bytes: Some(DEFAULT_BURST_BYTES),
            streaming_ack_abuse_threshold: Some(DEFAULT_ACK_ABUSE_THRESHOLD),
            view_distance_cooldown_ticks: Some(DEFAULT_VIEW_COOLDOWN_TICKS),
            streaming_view_bonus: Some(DEFAULT_VIEW_BONUS),
            max_input_messages_per_frame: Some(MAX_INPUT_MESSAGES_PER_FRAME),
            edit_burst: Some(EDIT_BURST),
            edit_refill_ticks: Some(EDIT_REFILL_TICKS),
            max_edit_requests_per_frame: Some(MAX_EDIT_REQUESTS_PER_FRAME),
            worldgen_column_cache: Some(DEFAULT_COLUMN_CACHE),
            generation_tasks_per_tick: Some(DEFAULT_GENERATION_TASKS_PER_TICK),
            generation_max_tasks: Some(DEFAULT_GENERATION_MAX_TASKS),
            generation_results_per_tick: Some(DEFAULT_GENERATION_RESULTS_PER_TICK),
            generation_threads: Some(AUTO_GENERATION_THREADS),
            chunk_unload_delay_ticks: Some(DEFAULT_UNLOAD_DELAY_TICKS),
            chunk_load_retry_ticks: Some(crate::world::DEFAULT_LOAD_RETRY_TICKS),
            chunk_checkpoint_edits: Some(crate::world::DEFAULT_CHECKPOINT_EDITS),
            chunk_checkpoints_per_tick: Some(crate::world::DEFAULT_CHECKPOINTS_PER_TICK),
            chunk_checkpoint_age_ticks: Some(crate::world::DEFAULT_CHECKPOINT_AGE_TICKS),
            max_journal_rows: Some(crate::world::DEFAULT_MAX_JOURNAL_ROWS),
            max_unload_waits: Some(crate::world::DEFAULT_MAX_UNLOAD_WAITS),
            max_modified_chunks: Some(DEFAULT_MAX_MODIFIED_CHUNKS),
            max_modified_chunks_per_client: Some(DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT),
            allow_flight: Some(false),
            max_fly_speed: Some(crate::session::DEFAULT_MAX_FLY_SPEED),
            slow_tick_ms: Some(crate::metrics::DEFAULT_SLOW_TICK_MS),
            slow_tick_log_interval_ms: Some(crate::metrics::DEFAULT_SLOW_TICK_LOG_INTERVAL_MS),
            shutdown_save_timeout_ms: Some(crate::shutdown::DEFAULT_SHUTDOWN_SAVE_TIMEOUT_MS),
            shutdown_close_reserve_ms: Some(crate::shutdown::DEFAULT_SHUTDOWN_CLOSE_RESERVE_MS),
            db_full_sync: Some(false),
            db_checkpoint_interval_secs: Some(game_persistence::DEFAULT_CHECKPOINT_INTERVAL_SECS),
            db_busy_timeout_ms: Some(game_persistence::DEFAULT_BUSY_TIMEOUT_MS),
            db_journal_size_limit_mib: Some(game_persistence::DEFAULT_JOURNAL_SIZE_LIMIT_MIB),
            db_read_connections: Some(game_persistence::DEFAULT_READ_CONNECTIONS),
            db_queue_capacity: Some(game_persistence::DEFAULT_QUEUE_CAPACITY),
            db_quick_check: Some(true),
            log_filter: Some("info".to_owned()),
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
             db_journal_size_limit_mib: 2, db_read_connections: 4, db_queue_capacity: 64, \
             db_quick_check: false, generation_max_tasks: 64)",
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
            journal_size_limit: 2 * 1024 * 1024,
            read_connections: 4,
            queue_capacity: 64,
            quick_check: false,
        }
    );
    let fields: Vec<String> = errors(
        Some(
            "(db_checkpoint_interval_secs: 0, db_busy_timeout_ms: 60001, \
             db_journal_size_limit_mib: 0, db_read_connections: 9, db_queue_capacity: 15, \
             generation_max_tasks: 8)",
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
            "db_journal_size_limit_mib",
            "db_read_connections",
            "db_queue_capacity",
        ]
    );
}
