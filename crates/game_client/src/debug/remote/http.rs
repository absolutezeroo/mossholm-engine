//! The debug channel's HTTP transport: bevy_remote's server on [`ADDRESS`] only, at
//! `RemoteSettings::port`. Without the `bevy_render` feature of bevy_remote (workspace
//! `Cargo.toml`), so there is no second listener for the render sub-app.

use std::net::{IpAddr, Ipv4Addr, TcpListener};

use bevy::prelude::*;
use bevy_remote::RemoteMethods;
use bevy_remote::http::RemoteHttpPlugin;

use super::RemoteSettings;

/// Loopback only, never configurable (INV-20): the channel has no authentication.
pub const ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

pub fn plugin(app: &mut App) {
    let port = app.world().resource::<RemoteSettings>().port;
    // bevy_remote binds in a detached task and drops the error if the port is taken: check
    // first, so a second game (or another program on the port) gets a visible warning.
    if let Err(error) = TcpListener::bind((ADDRESS, port)) {
        warn!(
            "debug remote: cannot listen on {ADDRESS}:{port} ({error}); the channel will not answer"
        );
    }
    app.add_plugins(
        RemoteHttpPlugin::default()
            .with_address(ADDRESS)
            .with_port(port),
    )
    .add_systems(PostStartup, log_address);
}

/// The line an agent waits for before its first request.
fn log_address(settings: Res<'_, RemoteSettings>, methods: Res<'_, RemoteMethods>) {
    let mut names = methods.methods();
    names.sort();
    info!(
        "debug remote listening on http://{ADDRESS}:{} (dev only, JSON-RPC 2.0 POST); methods: {}",
        settings.port,
        names.join(", ")
    );
}
