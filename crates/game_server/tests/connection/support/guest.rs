//! A second player beside the harness's one client, joined over UDP as a guest of the LAN does.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{DEV_PRIVATE_KEY, IntentChannel, NetClientPlugin, PROTOCOL_ID};
use game_protocol::ClientIntent;
use game_server::LanError;
use game_sim::{Blocks, LocalTickPlugin, SimPlugin};
use lightyear::prelude::client::{Client, Connect, NetcodeClient};
use lightyear::prelude::server::NetcodeServer;
use lightyear::prelude::{
    Authentication, LocalAddr, MessageSender, PeerAddr, ReplicationReceiver, UdpIo,
};

use super::{
    CreaturesReceived, DEADLINE, FarReceived, Handshake, Net, PreGame, Received, answer_pre_game,
    drain_creatures, drain_far_messages, drain_world_messages, registry,
};

/// A second player, joined over UDP: the harness has one client.
pub(crate) struct Guest {
    pub(crate) app: App,
    /// The `Client` entity in `app`.
    pub(crate) entity: Entity,
}

impl Guest {
    /// Opens the server of `net` to UDP and joins it; both players are in game after.
    pub(crate) fn join(net: &mut Net) -> Self {
        let world = net.server.world_mut();
        let server = world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap();
        let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        // Open still, if another guest came before.
        let bound = match game_server::open_lan(net.server.world_mut(), server, local) {
            Err(LanError::AlreadyOpen(bound)) => bound,
            opened => opened.unwrap(),
        };
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, NetClientPlugin))
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .insert_resource(Blocks(registry()))
            .insert_resource(Received {
                auto_ack: true,
                ..default()
            })
            .insert_resource(PreGame {
                handshake: Handshake::Ready,
                received: Vec::new(),
            })
            .insert_resource(FarReceived {
                auto_ack: true,
                ..default()
            })
            .init_resource::<CreaturesReceived>()
            .add_systems(
                Update,
                (
                    drain_world_messages,
                    answer_pre_game,
                    drain_far_messages,
                    drain_creatures,
                ),
            );
        app.finish();
        app.cleanup();
        let auth = Authentication::Manual {
            server_addr: bound,
            client_id: 2,
            private_key: DEV_PRIVATE_KEY,
            protocol_id: PROTOCOL_ID,
        };
        let entity = app
            .world_mut()
            .spawn((
                Client,
                ReplicationReceiver,
                NetcodeClient::new(auth, default()).unwrap(),
                UdpIo::default(),
                LocalAddr(local),
                PeerAddr(bound),
            ))
            .id();
        app.world_mut().trigger(Connect { entity });
        let mut guest = Self { app, entity };
        guest.step_until(net, "the second player joins", |net, _| {
            net.server_players().len() == 2
        });
        guest
    }

    /// One step of the server and of both clients.
    pub(crate) fn step(&mut self, net: &mut Net) {
        net.step();
        self.catch_up(net);
    }

    /// This client alone, brought to the time of `net`: what waits for it is received, and what it was given to send
    /// leaves.
    pub(crate) fn catch_up(&mut self, net: &Net) {
        self.app
            .insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        self.app.update();
    }

    #[track_caller]
    pub(crate) fn step_until(
        &mut self,
        net: &mut Net,
        what: &str,
        mut done: impl FnMut(&mut Net, &Self) -> bool,
    ) {
        let deadline = std::time::Instant::now() + DEADLINE;
        while !done(net, self) {
            assert!(std::time::Instant::now() < deadline, "never: {what}");
            self.step(net);
        }
    }
}

/// Sends `intent` from the `client` entity of `app`, at its next frame.
pub(crate) fn send(app: &mut App, client: Entity, intent: ClientIntent) {
    app.world_mut()
        .get_mut::<MessageSender<ClientIntent>>(client)
        .unwrap()
        .send::<IntentChannel>(intent);
}
