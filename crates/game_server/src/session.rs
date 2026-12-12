//! Client lifecycle on the server: a new link may replicate, a connected client gets its
//! identity (`identity.rs`), its player (with the abilities [`FlightPolicy`] grants) and its
//! chunk stream, a disconnected client loses its player.

mod identity;
mod ids;
mod join;
mod placement;
mod saves;

use bevy::prelude::*;
use game_persistence::{IdentityKey, IdentityProvider};
use game_sim::{FLY_SPEED_MAX, MoveAbilities};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, LinkOf, RemoteId, ReplicationSender};

pub use identity::{HostLink, LinkIdentity};
pub use ids::PlayerIds;
pub(crate) use join::Joining;
pub use join::{
    DEFAULT_PLAYER_LOAD_TIMEOUT_MS, JoinLimits, JoinRefusal, PLAYER_LOAD_TIMEOUT_MS_RANGE,
    SessionPlayer, Sessions,
};
pub use placement::{DEFAULT_MAX_RISE_BLOCKS, MAX_RISE_BLOCKS_RANGE, Placing};
pub use saves::{DEFAULT_SAVE_INTERVAL_TICKS, LastSaved, SAVE_INTERVAL_TICKS_RANGE};

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<FlightPolicy>()
        .init_resource::<JoinLimits>()
        .init_resource::<Sessions>()
        .add_observer(enable_replication)
        .add_observer(start_join)
        .add_observer(join::forget_join)
        .add_observer(join::end_session)
        .add_observer(saves::save_on_leave)
        // The tick's player saves ride its commit, as the leave saves recorded this tick do.
        .add_systems(
            PostUpdate,
            saves::save_players_on_interval.before(crate::world::commit_chunk_saves),
        )
        .add_systems(
            crate::shutdown::FinalSave,
            saves::save_players_on_stop.before(crate::world::commit_chunk_saves),
        )
        .add_systems(
            Update,
            join::advance_joins
                .run_if(crate::shutdown::running)
                // A chunk acquired this tick is in the world for this tick's joins.
                .after(crate::world::collect_generated)
                .before(crate::intents::handle_intents)
                .before(crate::streaming::stream_chunks),
        )
        .add_systems(
            Update,
            placement::place_players
                .run_if(crate::shutdown::running)
                // The joins of this tick spawned, its chunks integrated; before anything reads
                // the players' positions (and before the next simulation step).
                .after(join::advance_joins)
                .before(crate::intents::handle_intents)
                .before(crate::streaming::stream_chunks),
        );
}

/// Default of `max_fly_speed` in `server.ron` (ADR 0026 amendment): the fastest fly speed
/// level a dedicated server grants to the players `allow_flight` lets fly. Level 2 is twice
/// the base fly speed (≈ 21.8 m/s, today's sprint flight; ≈ 43.6 m/s sprinting): a little
/// above the base, so the wheel is useful when an operator turns flight on, while the chunk
/// streaming and generation load per player stays within twice what sprint flight already
/// asks for. Lower is always allowed to the player (down to `game_sim::FLY_SPEED_MIN`).
pub const DEFAULT_MAX_FLY_SPEED: i8 = 2;

/// Who may fly and how fast (ADR 0026 and its amendment), read when a player is spawned: its
/// [`MoveAbilities`]. The client cannot ask for either: it only sets the `MoveInput::FLY` bit
/// and a requested `MoveInput::fly_speed` level, which the simulation ignores without the
/// ability and caps at the granted maximum. Default: nobody flies.
///
/// `add_server_plugins` inserts it from the configuration (`allow_flight`, `max_fly_speed`);
/// the integrated server adds its host. Changing it does not touch players already spawned.
// ponytail: granted once at spawn, until server commands and roles can change abilities live
// (the component is replicated and predicted, so a later change just works).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlightPolicy {
    /// Every player may fly (`allow_flight` in `server.ron`).
    pub everyone: bool,
    /// The world's host (the link marked [`HostLink`], resolved to `local_host`, never a
    /// client id) may fly whatever `everyone` says, at every speed level ([`FLY_SPEED_MAX`]),
    /// like Minecraft's "cheats allowed" in single player. Set by the integrated server.
    pub host: bool,
    /// Fastest fly speed level granted to the players `everyone` lets fly (`max_fly_speed`
    /// in `server.ron`, validated to `game_sim::FLY_SPEED_MIN..=FLY_SPEED_MAX`).
    pub max_fly_speed: i8,
}

impl Default for FlightPolicy {
    fn default() -> Self {
        Self {
            everyone: false,
            host: false,
            max_fly_speed: DEFAULT_MAX_FLY_SPEED,
        }
    }
}

impl FlightPolicy {
    /// The abilities of the player of `identity` (resolved from the link, never from a game
    /// packet): the host flies at every level, everyone else at `max_fly_speed` if
    /// `everyone`, and a player who may not fly keeps the default abilities.
    pub fn abilities(&self, identity: &IdentityKey) -> MoveAbilities {
        if self.host && identity.provider() == IdentityProvider::LocalHost {
            MoveAbilities {
                fly: true,
                max_fly_speed: FLY_SPEED_MAX,
            }
        } else if self.everyone {
            MoveAbilities {
                fly: true,
                max_fly_speed: self.max_fly_speed,
            }
        } else {
            MoveAbilities::default()
        }
    }
}

/// Every new link (one per remote address, created before netcode checks anything) may
/// receive replicated entities; nothing is replicated to it before it is `Connected`.
fn enable_replication(trigger: On<'_, '_, Add<LinkOf>>, mut commands: Commands<'_, '_>) {
    commands.entity(trigger.entity).insert(ReplicationSender);
}

/// On `Connected` (netcode accepted the connect token, so the `RemoteId` is the token's
/// client id, never a value from a game packet): resolves the link's identity
/// ([`LinkIdentity`]: the host for a [`HostLink`], else a development client; a link without
/// one gets nothing) and starts its join (`join.rs`): refused, done at once without a world
/// database, else left to [`join::advance_joins`], which loads the identity's player and
/// spawns it. The player's [`MoveAbilities`] come from [`FlightPolicy::abilities`] for that
/// identity.
///
/// Disconnection needs no code: the player is `ControlledBy` this link with
/// `Lifetime::SessionBased`, so lightyear despawns it when the link gets `Disconnected`.
///
// ponytail: `Connected` stands in for `Ready` until the pre-game handshake (ADR 0012, step
// N8).
fn start_join(
    trigger: On<'_, '_, Add<Connected>>,
    links: Query<'_, '_, (&RemoteId, Has<HostLink>), With<ClientOf>>,
    stopping: Option<Res<'_, crate::shutdown::Stopping>>,
    mut join: join::JoinContext<'_>,
    mut commands: Commands<'_, '_>,
) {
    // The server is closing: lightyear's `Stop` disconnects this link in the same frame. An
    // observer has no `run_if`: the same condition as the systems, called by hand.
    if !crate::shutdown::running(stopping) {
        return;
    }
    let link = trigger.entity;
    // A client-side `Connected` (host mode, never used here) has no `ClientOf`.
    let Ok((remote, host)) = links.get(link) else {
        return;
    };
    let Some(identity) = identity::resolve(host, remote.0) else {
        // Not a netcode client: this server accepts no other kind of link, so this is never
        // reached today (netcode only inserts `PeerId::Netcode`).
        // ponytail: such a link would stay connected without a player, and lightyear would
        // drop its messages with a `warn` each frame; disconnect it once a single-client
        // `Disconnect` is available (lightyear #1812, step X1).
        warn!("a link with no identity connected: no player");
        return;
    };
    commands.entity(link).insert(LinkIdentity(identity.clone()));
    join.start(&mut commands, link, remote.0, identity);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_is_granted_to_everyone_or_to_the_host_only() {
        let (host, guest) = (IdentityKey::local_host(), IdentityKey::dev_client(1));
        assert_eq!(
            FlightPolicy::default().abilities(&host),
            MoveAbilities::default()
        );
        let solo = FlightPolicy {
            everyone: false,
            host: true,
            max_fly_speed: 0,
        };
        let fastest = MoveAbilities {
            fly: true,
            max_fly_speed: FLY_SPEED_MAX,
        };
        assert_eq!(
            solo.abilities(&host),
            fastest,
            "the host flies at every level"
        );
        assert_eq!(solo.abilities(&guest), MoveAbilities::default());
        let open = FlightPolicy {
            everyone: true,
            host: true,
            max_fly_speed: 1,
        };
        let granted = MoveAbilities {
            fly: true,
            max_fly_speed: 1,
        };
        assert_eq!(open.abilities(&guest), granted);
        assert_eq!(open.abilities(&host), fastest, "the host's grant wins");
    }
}
