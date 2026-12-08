//! Client lifecycle on the server: a new link may replicate, a connected client gets its
//! player and the world, a disconnected client loses its player.

use bevy::prelude::*;
use game_net::{WorldChannel, replicated_player};
use game_protocol::WorldToClient;
use game_sim::{Tick, player_bundle};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, LinkOf, MessageSender, RemoteId, ReplicationSender};

use crate::edit::{EditLimiter, EditLimits};
use crate::world::{ChunkMessages, SpawnPoint};

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(enable_replication)
        .add_observer(spawn_player_and_send_world);
}

/// Every new link (one per remote address, created before netcode checks anything) may
/// receive replicated entities; nothing is replicated to it before it is `Connected`.
fn enable_replication(trigger: On<'_, '_, Add<LinkOf>>, mut commands: Commands<'_, '_>) {
    commands.entity(trigger.entity).insert(ReplicationSender);
}

/// On `Connected` (netcode accepted the connect token, so the `RemoteId` is the token's
/// client id, never a value from a game packet): spawns the player, controlled and predicted
/// by this client only, gives the link its edit rate limiter, and pushes every chunk of the
/// world (at its latest revision) on [`WorldChannel`]. The client never asks for chunks
/// (INV-18).
///
/// Disconnection needs no code: the player is `ControlledBy` this link with
/// `Lifetime::SessionBased`, so lightyear despawns it when the link gets `Disconnected`.
///
// ponytail: `Connected` stands in for `Ready` until the pre-game handshake (ADR 0012, step
// N7); the whole world is queued at once until the interest cylinder and the in-flight window
// (steps S1, S2).
fn spawn_player_and_send_world(
    trigger: On<'_, '_, Add<Connected>>,
    mut links: Query<'_, '_, (&RemoteId, &mut MessageSender<WorldToClient>), With<ClientOf>>,
    chunks: Res<'_, ChunkMessages>,
    spawn: Res<'_, SpawnPoint>,
    tick: Res<'_, Tick>,
    limits: Res<'_, EditLimits>,
    mut commands: Commands<'_, '_>,
) {
    let link = trigger.entity;
    // A client-side `Connected` (host mode, never used here) has no `ClientOf`.
    let Ok((remote, mut sender)) = links.get_mut(link) else {
        return;
    };
    let player = commands
        .spawn((player_bundle(spawn.0), replicated_player(link, remote.0)))
        .id();
    commands
        .entity(link)
        .insert(EditLimiter::new(*tick, &limits));
    for message in &chunks.0 {
        sender.send::<WorldChannel>(message.clone());
    }
    info!(peer = ?remote.0, ?player, chunks = chunks.0.len(), "client connected: player spawned, world queued");
}
