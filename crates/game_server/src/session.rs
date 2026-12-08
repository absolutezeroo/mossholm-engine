//! Client lifecycle on the server: a new link may replicate, a connected client gets its
//! player and its chunk stream, a disconnected client loses its player.

use bevy::prelude::*;
use game_net::replicated_player;
use game_sim::{Tick, player_bundle};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, LinkOf, RemoteId, ReplicationSender};

use crate::edit::{EditLimiter, EditLimits};
use crate::streaming::{ChunkStream, StreamingLimits};
use crate::world::SpawnPoint;

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(enable_replication)
        .add_observer(spawn_player);
}

/// Every new link (one per remote address, created before netcode checks anything) may
/// receive replicated entities; nothing is replicated to it before it is `Connected`.
fn enable_replication(trigger: On<'_, '_, Add<LinkOf>>, mut commands: Commands<'_, '_>) {
    commands.entity(trigger.entity).insert(ReplicationSender);
}

/// On `Connected` (netcode accepted the connect token, so the `RemoteId` is the token's
/// client id, never a value from a game packet): spawns the player, controlled and predicted
/// by this client only, and gives the link its edit rate limiter and its [`ChunkStream`],
/// which streams the chunks around the player from the next frame on. The client never asks
/// for chunks (INV-18).
///
/// Disconnection needs no code: the player is `ControlledBy` this link with
/// `Lifetime::SessionBased`, so lightyear despawns it when the link gets `Disconnected`.
///
// ponytail: `Connected` stands in for `Ready` until the pre-game handshake (ADR 0012, step
// N7).
fn spawn_player(
    trigger: On<'_, '_, Add<Connected>>,
    links: Query<'_, '_, &RemoteId, With<ClientOf>>,
    spawn: Res<'_, SpawnPoint>,
    tick: Res<'_, Tick>,
    limits: Res<'_, EditLimits>,
    streaming: Res<'_, StreamingLimits>,
    mut commands: Commands<'_, '_>,
) {
    let link = trigger.entity;
    // A client-side `Connected` (host mode, never used here) has no `ClientOf`.
    let Ok(remote) = links.get(link) else {
        return;
    };
    let player = commands
        .spawn((player_bundle(spawn.0), replicated_player(link, remote.0)))
        .id();
    commands.entity(link).insert((
        EditLimiter::new(*tick, &limits),
        ChunkStream::new(&streaming),
    ));
    info!(peer = ?remote.0, ?player, "client connected: player spawned, chunk stream started");
}
