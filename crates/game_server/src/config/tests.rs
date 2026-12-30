//! `ServerConfig` loading: precedence, every error at once with its source, the deprecated
//! alias, the exposure barrier on merged values, ceilings, the secret key, the template.

mod bounds;
mod exposure;
mod limits;
mod sources;

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use game_content::config::{ConfigErrors, ConfigOrigin, parse_layer};
use game_net::DEV_PRIVATE_KEY;

use super::settings::{CONFIG_VERSION, DEFAULT_SEED, ServerConfigLayer};
use super::*;
use crate::exposure::Exposure;
use crate::streaming::Interest;
use crate::world::{
    DEFAULT_SPAWN_PREGEN_RADIUS, DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR, WorldLimits,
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
    assert_eq!(
        config.mechanism_limits(),
        crate::mechanisms::MechanismLimits::default()
    );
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
    assert_eq!(
        config.failure_settings(),
        crate::failures::FailureSettings::default()
    );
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
