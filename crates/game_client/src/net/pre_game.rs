//! The client's side of the pre-game handshake (ADR 0012, amendments of 2026-12-07 and
//! 2026-12-12). For now the **transitional shim** the 2026-12-07 amendment allows (step N8-3):
//! on `Announce`, the client answers `Ready` with the hash of the registry it already holds
//! (its local pack's, or in single player the world's), and the server refuses it if that
//! differs. Step N8-6 replaces it: the client requests the snapshot, verifies it and installs
//! the server's registry.
//!
//! Every pre-game message is read every frame (lightyear warns once per frame for an unread
//! one). On `Refused`, the client disconnects itself: lightyear 0.31.0 cannot disconnect a
//! single client from the server side (#1812).

use bevy::prelude::*;
use game_net::PreGameChannel;
use game_protocol::{PreGameToClient, PreGameToServer, WireContentHash};
use game_sim::Blocks;
use lightyear::prelude::client::{Client, Disconnect};
use lightyear::prelude::{MessageReceiver, MessageSender};

pub fn plugin(app: &mut App) {
    app.add_systems(Update, answer_pre_game);
}

/// Answers the server's pre-game messages (see the module documentation).
fn answer_pre_game(
    mut clients: Query<
        '_,
        '_,
        (
            Entity,
            &mut MessageReceiver<PreGameToClient>,
            &mut MessageSender<PreGameToServer>,
        ),
        With<Client>,
    >,
    blocks: Option<Res<'_, Blocks>>,
    mut commands: Commands<'_, '_>,
) {
    for (client, mut receiver, mut sender) in &mut clients {
        for message in receiver.receive() {
            match message {
                PreGameToClient::Announce { content_hash } => {
                    let Some(blocks) = blocks.as_ref() else {
                        // Never: the client app is built with a registry until N8-6.
                        error!("no block registry to answer the server's content with");
                        continue;
                    };
                    let local = WireContentHash(game_content::content_hash(&blocks.0).0);
                    if local != content_hash {
                        warn!(
                            "this client's blocks differ from the server's: the server will \
                             refuse it (until the registry snapshot, step N8-6)"
                        );
                    }
                    sender.send::<PreGameChannel>(PreGameToServer::Ready {
                        content_hash: local,
                    });
                }
                PreGameToClient::Snapshot(_) => {
                    // Never requested by the shim.
                    debug!("unrequested registry snapshot ignored");
                }
                PreGameToClient::Refused(reason) => {
                    error!(?reason, "the server refused this client: disconnecting");
                    commands.trigger(Disconnect { entity: client });
                }
            }
        }
    }
}
