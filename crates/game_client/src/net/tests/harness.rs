//! What the client's in-process network tests share: the client app as the game builds it
//! headless, the netcode key and addresses of the in-memory links, and the step bound.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use bevy::prelude::*;
use game_net::PROTOCOL_ID;
use lightyear::prelude::Authentication;
use lightyear::prelude::server::{NetcodeConfig, NetcodeServer};

/// The netcode key of every test server and client.
const KEY: [u8; 32] = [3; 32];
/// The address the test clients' tokens name. Crossbeam has no socket: never checked.
const SERVER_ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 5000);
/// Steps (ticks) a test waits for a condition before failing.
pub(super) const MAX_STEPS: usize = 600;

/// A client app as `build_app` makes it, minus window, rendering, input and camera:
/// [`ClientCorePlugin`](crate::ClientCorePlugin) on `MinimalPlugins`, like the `game`
/// binary's integrated tests (no registry: the server's arrives with the pre-game handshake);
/// then `extra` (plugins and resources a test adds), and the app is finished.
pub(super) fn client_app(extra: impl FnOnce(&mut App)) -> App {
    let mut client = App::new();
    let looks = game_content::parse_core_appearances(
        game_content::test_support::CORE_DIR,
        game_content::test_support::CORE_APPEARANCE_FILES,
        game_content::test_support::CORE_TEXTURE_FILES,
    )
    .unwrap();
    client
        .add_plugins((MinimalPlugins, crate::ClientCorePlugin))
        // In a session from the start, as `build_app` (step M0-1).
        .insert_state(crate::AppState::Session)
        // The `core` pack's looks, resolved against the server's registry at the handshake,
        // as the windowed client's (`build_app`).
        .insert_resource(crate::terrain::chunks::PackLooks(looks))
        .init_resource::<Assets<Mesh>>();
    extra(&mut client);
    client.finish();
    client.cleanup();
    client
}

/// The netcode server of a test server app (its endpoint entity).
pub(super) fn netcode_server() -> NetcodeServer {
    NetcodeServer::new(NetcodeConfig {
        protocol_id: PROTOCOL_ID,
        private_key: KEY,
        // Crossbeam has no socket address to check tokens against.
        server_addr_check: false,
        ..default()
    })
}

/// How the test client `client_id` authenticates to [`netcode_server`].
pub(super) fn authentication(client_id: u64) -> Authentication {
    Authentication::Manual {
        server_addr: SERVER_ADDR,
        client_id,
        private_key: KEY,
        protocol_id: PROTOCOL_ID,
    }
}

/// The address the test server's link for `port` comes from (what its UDP endpoint would see).
pub(super) fn peer_addr(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}
