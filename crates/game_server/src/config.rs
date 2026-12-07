//! Server settings, read from environment variables, and the exposure barrier (INV-20).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;

use game_net::{DEFAULT_SERVER_PORT, DEV_PRIVATE_KEY};

/// Default world seed: any constant works, this one is just recognisable.
pub const DEFAULT_SEED: u64 = 0x564F_584D_0000_0001;
/// Default world radius in chunks (x and z in `-radius..radius`).
pub const DEFAULT_RADIUS: i32 = 4;
/// Largest accepted radius: generation runs synchronously at startup and every chunk is
/// pushed to every client at once (no interest area before step S1).
pub const MAX_RADIUS: i32 = 16;

/// Environment variables read by [`ServerConfig::from_env`].
pub mod env {
    /// UDP socket address to bind, e.g. `127.0.0.1:5000`.
    pub const ADDR: &str = "VOXEL_SERVER_ADDR";
    /// Set to `1` to allow an explicit private LAN bind address (INV-20).
    pub const ALLOW_LAN: &str = "VOXEL_ALLOW_LAN";
    /// World seed (`u64`, decimal).
    pub const SEED: &str = "VOXEL_SEED";
    /// World radius in chunks.
    pub const RADIUS: &str = "VOXEL_WORLD_RADIUS";
    /// netcode private key: 64 hexadecimal digits (32 bytes).
    pub const NETCODE_KEY: &str = "VOXEL_NETCODE_KEY";
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ServerConfig {
    pub addr: SocketAddr,
    pub seed: u64,
    pub radius: i32,
    pub private_key: [u8; 32],
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("{var}: cannot parse `{value}`")]
    Invalid { var: &'static str, value: String },
    #[error("{var} must be within 1..={MAX_RADIUS}, got {value}")]
    RadiusOutOfRange { var: &'static str, value: i32 },
    #[error(transparent)]
    Exposure(#[from] ExposureError),
}

/// Refused bind addresses: lightyear 0.31.0 must not be reachable beyond the local machine or
/// the local network until barrier X1 is lifted (INV-20, ADR 0003 amended on 2026-12-07).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ExposureError {
    #[error(
        "{0} is not a loopback address: set {ALLOW_LAN}=1 to serve the local network \
         (development only, barrier X1 / INV-20)",
        ALLOW_LAN = env::ALLOW_LAN
    )]
    NeedsLanFlag(IpAddr),
    #[error(
        "{0} is neither loopback nor a private LAN address: no server may be reachable from \
         the Internet before barrier X1 (lightyear fixes #1808, #1812, #1818; INV-20)"
    )]
    Public(IpAddr),
    #[error(
        "{0} listens on every interface, public ones included (and netcode only accepts \
         tokens naming the loopback address there): bind an explicit loopback or LAN address \
         (barrier X1 / INV-20)"
    )]
    Unspecified(IpAddr),
}

/// How far a bind address can be reached.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exposure {
    /// This machine only.
    Loopback,
    /// The local network (private, link-local or unique-local address).
    Lan,
}

/// Checks `ip` against the X1 barrier: loopback always passes; a private LAN address only
/// with `allow_lan`; anything else never. `0.0.0.0` / `::` are refused: on a host with a
/// public address (or any global IPv6) they are reachable from the Internet.
pub fn check_exposure(ip: IpAddr, allow_lan: bool) -> Result<Exposure, ExposureError> {
    let exposure = match ip {
        ip if ip.is_loopback() => return Ok(Exposure::Loopback),
        ip if ip.is_unspecified() => return Err(ExposureError::Unspecified(ip)),
        IpAddr::V4(v4) if v4.is_private() || v4.is_link_local() => Exposure::Lan,
        IpAddr::V6(v6) if v6.is_unique_local() || v6.is_unicast_link_local() => Exposure::Lan,
        ip => return Err(ExposureError::Public(ip)),
    };
    if allow_lan {
        Ok(exposure)
    } else {
        Err(ExposureError::NeedsLanFlag(ip))
    }
}

impl ServerConfig {
    /// Reads the settings through `var` (`None` = unset), applying the
    /// defaults, and checks the bind address against the X1 barrier.
    pub fn from_env(var: impl Fn(&str) -> Option<String>) -> Result<(Self, Exposure), ConfigError> {
        let addr = parse(&var, env::ADDR)?.unwrap_or(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            DEFAULT_SERVER_PORT,
        ));
        let seed = parse(&var, env::SEED)?.unwrap_or(DEFAULT_SEED);
        let radius = parse(&var, env::RADIUS)?.unwrap_or(DEFAULT_RADIUS);
        if !(1..=MAX_RADIUS).contains(&radius) {
            return Err(ConfigError::RadiusOutOfRange {
                var: env::RADIUS,
                value: radius,
            });
        }
        let private_key = match var(env::NETCODE_KEY) {
            // Never echo a key, even a malformed one.
            Some(hex) => parse_key(&hex).ok_or(ConfigError::Invalid {
                var: env::NETCODE_KEY,
                value: "<redacted>".to_owned(),
            })?,
            None => DEV_PRIVATE_KEY,
        };
        let allow_lan = var(env::ALLOW_LAN).is_some_and(|v| v == "1");
        let exposure = check_exposure(addr.ip(), allow_lan)?;
        Ok((
            Self {
                addr,
                seed,
                radius,
                private_key,
            },
            exposure,
        ))
    }
}

/// `name` parsed as a `T`, or `None` when unset.
fn parse<T: FromStr>(
    var: impl Fn(&str) -> Option<String>,
    name: &'static str,
) -> Result<Option<T>, ConfigError> {
    var(name)
        .map(|value| {
            value
                .parse()
                .map_err(|_| ConfigError::Invalid { var: name, value })
        })
        .transpose()
}

/// 64 hexadecimal digits -> 32 bytes.
fn parse_key(hex: &str) -> Option<[u8; 32]> {
    let mut key = [0; 32];
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    for (byte, pair) in key.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config(vars: &[(&str, &str)]) -> Result<(ServerConfig, Exposure), ConfigError> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        ServerConfig::from_env(|name| vars.get(name).cloned())
    }

    #[test]
    fn defaults_bind_loopback_with_the_dev_key() {
        let (config, exposure) = config(&[]).unwrap();
        assert_eq!(config.addr, "127.0.0.1:5000".parse().unwrap());
        assert_eq!(config.seed, DEFAULT_SEED);
        assert_eq!(config.radius, DEFAULT_RADIUS);
        assert_eq!(config.private_key, DEV_PRIVATE_KEY);
        assert_eq!(exposure, Exposure::Loopback);
    }

    #[test]
    fn non_loopback_bind_is_refused_without_the_dev_flag() {
        for addr in ["192.168.1.10:5000", "[fd00::1]:5000", "169.254.1.1:5000"] {
            let err = config(&[(env::ADDR, addr)]).unwrap_err();
            assert!(
                matches!(err, ConfigError::Exposure(ExposureError::NeedsLanFlag(_))),
                "{addr}: {err}"
            );
        }
        // Any other value than "1" is not the flag.
        let err = config(&[(env::ADDR, "10.0.0.2:5000"), (env::ALLOW_LAN, "true")]).unwrap_err();
        assert!(matches!(err, ConfigError::Exposure(_)));
    }

    #[test]
    fn lan_bind_needs_the_dev_flag() {
        let (_, exposure) =
            config(&[(env::ADDR, "192.168.1.10:5000"), (env::ALLOW_LAN, "1")]).unwrap();
        assert_eq!(exposure, Exposure::Lan);
        let (_, exposure) = config(&[(env::ADDR, "[::1]:5000")]).unwrap();
        assert_eq!(exposure, Exposure::Loopback);
    }

    #[test]
    fn every_interface_bind_is_refused_even_with_the_dev_flag() {
        for addr in ["0.0.0.0:5000", "[::]:5000"] {
            for vars in [
                &[(env::ADDR, addr)][..],
                &[(env::ADDR, addr), (env::ALLOW_LAN, "1")],
            ] {
                let err = config(vars).unwrap_err();
                assert!(
                    matches!(err, ConfigError::Exposure(ExposureError::Unspecified(_))),
                    "{addr}: {err}"
                );
            }
        }
    }

    #[test]
    fn public_bind_is_refused_even_with_the_dev_flag() {
        for addr in ["8.8.8.8:5000", "[2001:db8::1]:5000"] {
            let err = config(&[(env::ADDR, addr), (env::ALLOW_LAN, "1")]).unwrap_err();
            assert!(
                matches!(err, ConfigError::Exposure(ExposureError::Public(_))),
                "{addr}: {err}"
            );
        }
    }

    #[test]
    fn invalid_values_are_typed_errors() {
        assert!(matches!(
            config(&[(env::SEED, "abc")]),
            Err(ConfigError::Invalid { .. })
        ));
        assert!(matches!(
            config(&[(env::RADIUS, "0")]),
            Err(ConfigError::RadiusOutOfRange { .. })
        ));
        // The key never appears in the error.
        let err = config(&[(env::NETCODE_KEY, "zz")]).unwrap_err().to_string();
        assert!(!err.contains("zz"), "{err}");
    }

    #[test]
    fn key_is_64_hex_digits() {
        let hex = "00".repeat(31) + "ff";
        let mut expected = [0; 32];
        expected[31] = 0xff;
        let (config, _) = config(&[(env::NETCODE_KEY, &hex)]).unwrap();
        assert_eq!(config.private_key, expected);
        assert_eq!(parse_key(&"0".repeat(63)), None);
        assert_eq!(parse_key(&"é".repeat(32)), None);
    }
}
