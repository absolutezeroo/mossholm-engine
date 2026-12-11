//! The netcode private key: from `VOXEL_NETCODE_KEY` or the file named by
//! `VOXEL_NETCODE_KEY_FILE`, never from `server.ron`, never echoed in an error or a log.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;

use game_content::config::{ConfigError, ConfigErrors, ConfigOrigin, EnvLookup, Sourced};
use game_net::DEV_PRIVATE_KEY;
use secrecy::SecretBox;

use super::env;

/// The netcode private key. `Debug` prints `SecretBox<[u8; 32]>([REDACTED])`; read it with
/// `secrecy::ExposeSecret::expose_secret` where netcode needs it, and nowhere else.
pub type NetcodeKey = SecretBox<[u8; 32]>;

/// Reads a secret file (`std::fs::read_to_string` outside tests).
pub(super) type ReadFile<'a> = &'a dyn Fn(&Path) -> io::Result<String>;

const FIELD: &str = "netcode_key";

/// The most bytes read from `VOXEL_NETCODE_KEY_FILE`: 64 hex digits and room for whitespace.
/// A larger file is refused unread, never loaded whole (the path comes from the environment).
const MAX_KEY_FILE_BYTES: u64 = 256;

/// Reads the key file named by `VOXEL_NETCODE_KEY_FILE`, at most [`MAX_KEY_FILE_BYTES`]: a
/// larger file is an error ([`ReadFile`] outside tests).
pub(super) fn read_key_file(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    File::open(path)?
        .take(MAX_KEY_FILE_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_KEY_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("larger than {MAX_KEY_FILE_BYTES} bytes"),
        ));
    }
    Ok(text)
}

/// The key from the environment, or the public development key (`DEV_PRIVATE_KEY`, origin
/// `Default`) when neither variable is set. Errors name the variable or the file, never the
/// value.
// ponytail: the dev key stays the default until the token backend exists (the dev client
// signs its own tokens with it); make the key required for a dedicated server then (ADR 0020).
pub(super) fn load_key(
    lookup: EnvLookup<'_>,
    read_file: ReadFile<'_>,
    errors: &mut ConfigErrors,
) -> Sourced<NetcodeKey> {
    let mut fail = |name: &'static str, message: String| {
        errors.push(ConfigError {
            field: FIELD.to_owned(),
            origin: ConfigOrigin::Env { name },
            message,
        });
        dev_key()
    };
    match (lookup(env::NETCODE_KEY), lookup(env::NETCODE_KEY_FILE)) {
        (None, None) => dev_key(),
        (Some(_), Some(_)) => fail(
            env::NETCODE_KEY_FILE,
            format!(
                "set only one of {} and {}",
                env::NETCODE_KEY,
                env::NETCODE_KEY_FILE
            ),
        ),
        (Some(hex), None) => match parse_key(&hex) {
            Some(key) => Sourced::new(
                key,
                ConfigOrigin::Env {
                    name: env::NETCODE_KEY,
                },
            ),
            None => fail(
                env::NETCODE_KEY,
                "expected 64 hexadecimal digits (value not shown)".to_owned(),
            ),
        },
        (None, Some(path)) => match read_file(Path::new(&path)) {
            Ok(text) => match parse_key(text.trim()) {
                Some(key) => Sourced::new(
                    key,
                    ConfigOrigin::Env {
                        name: env::NETCODE_KEY_FILE,
                    },
                ),
                None => fail(
                    env::NETCODE_KEY_FILE,
                    format!("{path} does not hold 64 hexadecimal digits (contents not shown)"),
                ),
            },
            Err(e) => fail(env::NETCODE_KEY_FILE, format!("cannot read {path}: {e}")),
        },
    }
}

fn dev_key() -> Sourced<NetcodeKey> {
    Sourced::new(
        NetcodeKey::new(Box::new(DEV_PRIVATE_KEY)),
        ConfigOrigin::Default,
    )
}

/// 64 hexadecimal digits -> 32 bytes.
fn parse_key(hex: &str) -> Option<NetcodeKey> {
    // `from_str_radix` alone would accept a sign (`"+f"`): digits only.
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = Box::new([0; 32]);
    for (byte, pair) in key.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(NetcodeKey::new(key))
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret as _;

    use super::*;

    #[test]
    fn key_is_64_hex_digits() {
        let hex = "00".repeat(31) + "ff";
        let mut expected = [0; 32];
        expected[31] = 0xff;
        assert_eq!(parse_key(&hex).unwrap().expose_secret(), &expected);
        assert!(parse_key(&"0".repeat(63)).is_none());
        assert!(parse_key(&"é".repeat(32)).is_none());
        assert!(parse_key(&"zz".repeat(32)).is_none());
        assert!(parse_key(&"+f".repeat(32)).is_none());
    }

    /// The key file is read bounded: a key with its newline is read, a file past
    /// `MAX_KEY_FILE_BYTES` is refused without being read whole.
    #[test]
    fn the_key_file_is_read_bounded() {
        let dir = std::env::temp_dir().join(format!("voxel-key-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("key");
        let hex = "ab".repeat(32);
        std::fs::write(&key, format!("{hex}\n")).unwrap();
        assert_eq!(read_key_file(&key).unwrap().trim(), hex);
        let at_cap = " ".repeat(256);
        std::fs::write(&key, &at_cap).unwrap();
        assert_eq!(read_key_file(&key).unwrap(), at_cap);
        std::fs::write(&key, " ".repeat(257)).unwrap();
        let error = read_key_file(&key).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(read_key_file(&dir.join("missing")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
