//! Connection settings shared by the server and the dev client. Not part of the wire format:
//! kept out of `protocol.rs`, which `cargo xtask protocol-check` watches as a format source.

/// UDP port the server listens on and the dev client connects to by default.
pub const DEFAULT_SERVER_PORT: u16 = 5000;

/// netcode private key for local development only: the server's default, and the key the
/// client's `dev` feature hands to `Authentication::Manual`. Not a secret (both binaries know
/// it): a server reachable beyond the machine or the LAN (barrier X1, INV-20) must use connect
/// tokens signed with a real key instead.
pub const DEV_PRIVATE_KEY: [u8; 32] = [0; 32];
