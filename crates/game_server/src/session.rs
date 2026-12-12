//! Client lifecycle on the server: a new link may replicate, a connected client goes
//! through the pre-game handshake (`pre_game.rs`: the content announced, the registry
//! snapshot on request, `Ready`), then gets its identity (`identity.rs`), its player (with the
//! abilities [`FlightPolicy`] grants) and its chunk stream; a disconnected client loses its
//! player.

mod identity;
mod ids;
mod join;
mod placement;
mod pre_game;
mod saves;

use bevy::prelude::*;
use game_persistence::{IdentityKey, IdentityProvider};
use game_sim::{FLY_SPEED_MAX, MoveAbilities};

pub use identity::{HostLink, LanIdentities, LinkIdentity};
pub use ids::PlayerIds;
pub(crate) use join::Joining;
pub use join::ticks_of_ms;
pub use join::{
    DEFAULT_PLAYER_LOAD_TIMEOUT_MS, JoinLimits, JoinRefusal, PLAYER_LOAD_TIMEOUT_MS_RANGE,
    SessionPlayer, Sessions,
};
pub use placement::{DEFAULT_MAX_RISE_BLOCKS, MAX_RISE_BLOCKS_RANGE, Placing};
pub use pre_game::{
    ContentSnapshot, DEFAULT_PRE_GAME_TIMEOUT_MS, DEFAULT_PRE_GAME_VIOLATION_LIMIT, LinkPhase,
    PRE_GAME_TIMEOUT_MS_RANGE, PRE_GAME_VIOLATION_LIMIT_RANGE, PreGameViolations,
    insert_world_registry,
};
pub use saves::{DEFAULT_SAVE_INTERVAL_TICKS, LastSaved, SAVE_INTERVAL_TICKS_RANGE};

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<FlightPolicy>()
        .init_resource::<JoinLimits>()
        .init_resource::<Sessions>()
        .add_observer(pre_game::await_content)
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
            // Every frame, stopping included (it then only reads): an unread pre-game message
            // is a lightyear `warn` per frame.
            (
                pre_game::run_pre_game,
                // After its commands (a player spawned this frame is seen), before the joins.
                pre_game::despawn_players_of_refused_links,
            )
                .chain()
                .after(crate::world::collect_generated)
                .before(join::advance_joins),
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
