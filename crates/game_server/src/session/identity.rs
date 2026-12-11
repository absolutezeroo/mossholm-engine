//! Who a connected link is (step S4c-4 of `reports/Player persistence S4c.md`, ADR 0018
//! amendment "host link", INV-28): an [`IdentityKey`] resolved from the link alone, never from
//! a game message. `dev_client` is the one documented exception to "never an id the client
//! chose": forgeable by design, for trusted networks only (below).
//!
//! - The `game` binary marks the server-side mirror of its own in-memory link with
//!   [`HostLink`]: that link is the world's host (`local_host`), whatever netcode client id
//!   its token holds. A UDP link is spawned by lightyear when a datagram arrives, so no
//!   network client can ever carry the marker.
//! - Any other netcode link is a development client (`dev_client`), keyed on its netcode
//!   client id. That id is in a connect token anyone holding the key can mint: a throwaway
//!   identity for trusted networks, announced by a warning on a dedicated server, until LAN
//!   devices and accounts bring real ones.

use bevy::prelude::*;
use game_persistence::IdentityKey;
use lightyear::prelude::PeerId;

/// Marks the server-side link of the `game` binary's own client: the world's host. Inserted
/// by that binary only, on the link entity it spawns itself; never by anything a client
/// sends.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct HostLink;

/// The identity the server resolved for a connected link, on the link entity. Read by the
/// joins (step S4c-5); its `Debug` never shows the subject.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub struct LinkIdentity(pub IdentityKey);

/// The identity of a link that is the host (`host`) or not, with netcode peer `remote`:
/// `local_host` for the host whatever its peer, `dev_client` for any other netcode peer, and
/// `None` for a peer that is not a netcode client (this server only accepts netcode links:
/// never reached today, refused if it ever is).
pub(crate) fn resolve(host: bool, remote: PeerId) -> Option<IdentityKey> {
    if host {
        return Some(IdentityKey::local_host());
    }
    match remote {
        PeerId::Netcode(client_id) => Some(IdentityKey::dev_client(client_id)),
        PeerId::Entity(_)
        | PeerId::Raw(_)
        | PeerId::Steam(_)
        | PeerId::Local(_)
        | PeerId::Server => None,
    }
}

#[cfg(test)]
mod tests {
    use game_persistence::IdentityProvider;

    use super::*;

    #[test]
    fn the_host_link_is_the_host_whatever_its_client_id() {
        for client_id in [0, 1, 2, u64::MAX] {
            assert_eq!(
                resolve(true, PeerId::Netcode(client_id)),
                Some(IdentityKey::local_host())
            );
        }
    }

    /// Client id 1 is what the `game` binary's client used to be recognised by: without
    /// the marker, it is a development client like any other.
    #[test]
    fn a_netcode_link_without_the_marker_is_a_development_client() {
        for client_id in [1, 2, u64::MAX] {
            let identity = resolve(false, PeerId::Netcode(client_id)).unwrap();
            assert_eq!(identity, IdentityKey::dev_client(client_id));
            assert_eq!(identity.provider(), IdentityProvider::DevClient);
        }
    }

    #[test]
    fn a_peer_that_is_not_a_netcode_client_has_no_identity() {
        for peer in [
            PeerId::Entity(1),
            PeerId::Raw(std::net::SocketAddr::from(([127, 0, 0, 1], 5000))),
            PeerId::Steam(1),
            PeerId::Local(1),
            PeerId::Server,
        ] {
            assert_eq!(resolve(false, peer), None, "{peer:?}");
        }
    }
}
