//! Who can reach the server and what a key gives them: the exposure barrier, the netcode key never
//! shown, and the administrators.

use std::io;
use std::path::Path;

use game_content::config::ConfigOrigin;

use super::{PATH, config, errors, load, lookup};
use crate::config::*;
use crate::exposure::Exposure;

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

/// `admins` lists player numbers, file only, checked at load.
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
