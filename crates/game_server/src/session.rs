//! Client lifecycle on the server: a new link may replicate, a connected client gets its
//! player (with the abilities [`FlightPolicy`] grants) and its chunk stream, a disconnected
//! client loses its player.

use bevy::prelude::*;
use game_net::replicated_player;
use game_sim::{MoveAbilities, Tick, player_bundle};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, LinkOf, PeerId, RemoteId, ReplicationSender};

use crate::edit::{EditLimiter, EditLimits};
use crate::streaming::{ChunkStream, StreamingLimits};
use crate::world::SpawnPoint;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<FlightPolicy>()
        .add_observer(enable_replication)
        .add_observer(spawn_player);
}

/// Who may fly (ADR 0026), read when a player is spawned: its [`MoveAbilities::fly`]. The
/// client cannot ask for it: it only sets the `MoveInput::FLY` bit, which the simulation
/// ignores without the ability. Default: nobody.
///
/// `add_server_plugins` inserts it from the configuration (`allow_flight`); the integrated
/// server adds its host. Changing it does not touch players already spawned.
// ponytail: granted once at spawn, until server commands and roles can change abilities live
// (the component is replicated and predicted, so a later change just works).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FlightPolicy {
    /// Every player may fly (`allow_flight` in `server.ron`).
    pub everyone: bool,
    /// The integrated server's host (its own netcode client id): may fly whatever `everyone`
    /// says, like Minecraft's "cheats allowed" in single player.
    pub host: Option<PeerId>,
}

impl FlightPolicy {
    /// Whether the player of `peer` (the link's `RemoteId`, from netcode, never from a game
    /// packet) may fly.
    pub fn allows(&self, peer: PeerId) -> bool {
        self.everyone || self.host == Some(peer)
    }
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
/// for chunks (INV-18). The player's [`MoveAbilities`] come from [`FlightPolicy`].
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
    flight: Res<'_, FlightPolicy>,
    mut commands: Commands<'_, '_>,
) {
    let link = trigger.entity;
    // A client-side `Connected` (host mode, never used here) has no `ClientOf`.
    let Ok(remote) = links.get(link) else {
        return;
    };
    let abilities = MoveAbilities {
        fly: flight.allows(remote.0),
    };
    // `insert` after the bundle: it already holds a default `MoveAbilities`, and a bundle
    // with a component twice panics.
    let player = commands
        .spawn((player_bundle(spawn.0), replicated_player(link, remote.0)))
        .insert(abilities)
        .id();
    commands.entity(link).insert((
        EditLimiter::new(*tick, &limits),
        ChunkStream::new(&streaming),
    ));
    info!(
        peer = ?remote.0,
        ?player,
        can_fly = abilities.fly,
        "client connected: player spawned, chunk stream started"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_is_granted_to_everyone_or_to_the_host_only() {
        let (host, guest) = (PeerId::Netcode(1), PeerId::Netcode(2));
        assert!(!FlightPolicy::default().allows(host));
        let solo = FlightPolicy {
            everyone: false,
            host: Some(host),
        };
        assert!(solo.allows(host) && !solo.allows(guest));
        let open = FlightPolicy {
            everyone: true,
            host: None,
        };
        assert!(open.allows(host) && open.allows(guest));
    }
}
