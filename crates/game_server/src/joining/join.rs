//! Joins (step S4c-5b of `reports/Player persistence S4c.md`; ADR 0006 amendment "player
//! persistence design", INV-28 and INV-29): from a link's `Connected` to its player.
//!
//! A connected link's identity (`identity.rs`) is admitted only if no other link of it is
//! joining or online (refuse-new: lightyear 0.31.0 cannot disconnect one client, #1812; the
//! duplicate is unreachable before accounts anyway) and the saves have not halted. With a
//! world database the join then waits until every save of a player this run already knows is
//! confirmed, loads the identity's player on the reader lane (never in the tick: started with
//! `try_load`, polled each tick), and:
//! - `Absent`: a first login; a new `PlayerId` (from the database's floor) and its rows ride
//!   this tick's batch, and the player spawns at the spawn point, session 1;
//! - `Found`: the join's session bump rides this tick's batch, and the player spawns at its
//!   saved position, in the new session, once the realm it was in is open (`comes.rs`);
//! - `Corrupt`, a closed database, a timeout (`player_load_timeout_ms`): the login is refused,
//!   **never** turned into a new player at the spawn point (its next save would overwrite the
//!   real row); a transient error is retried until the timeout.
//!
//! A refused login tells the client why ([`JoinRefusal::reason`]) and quarantines its link, as
//! every refusal of the handshake does (`pre_game::Refusal`): the client disconnects itself (no
//! single-client disconnect before X1). Without a world database (tests), nothing is saved:
//! each identity gets a player of this run at once.

mod comes;
mod steps;

use crate::appearance::PlayerLooks;
use std::net::IpAddr;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::{
    IdentityKey, PendingPlayerLoad, PlayerSession, PlayerSnapshot, RealmId, StoredCooldown,
    StoredGauge, StoredGrants, StoredStatus,
};
use game_protocol::{PlayerId, PreGameToClient};
use game_sim::{Bodies, GaugeNames, Items, PlayModes, Tick};
use game_voxel::SubBlockPos;
use lightyear::prelude::MessageSender;

use super::modes::{KeptMode, Lent, WorldMode};
use super::pre_game::{LinkPhase, Refusal};
use crate::edit::EditLimits;
use crate::gauges::{BodyRules, GaugeRules, RealmGives};
use crate::inventory::{Improves, Inventory, InventoryLimits, WornItems};
use crate::realm::{Realms, WantedRealms};
use crate::rights::ServerRights;
use crate::session::{JoinLimits, JoinRefusal, PlayerIds, SessionPlayer, Sessions, Way};
use crate::streaming::StreamingLimits;
use crate::world::{
    ChunkSaves, SpawnPoint, WorldClock, WorldDatabase, WorldLimits, WorldPlayerLoads,
};

#[cfg(test)]
mod tests;

/// On a link whose join waits (for its player's confirmations, a room in the load queue or
/// the load's answer).
#[derive(Component, Debug)]
pub(crate) struct Joining {
    identity: IdentityKey,
    /// The address a new player is counted for; none for the host and this machine's programs.
    address: Option<IpAddr>,
    started: Tick,
    /// The load in progress: dropping it (the link despawned) gives it up.
    load: Option<PendingPlayerLoad>,
    /// Ticks to wait before loading again after a transient error (`chunk_load_retry_ticks`,
    /// the same back-off as a chunk's: a failing database is not asked 30 times a second).
    retry_in: u32,
    /// The latest view distance the client asked for while joining (it asks once, when
    /// connected): applied to its chunk stream when the player spawns, never lost.
    view_request: Option<u8>,
    /// `ChunkSaves::player_events` when the load started: its answer is thrown away when
    /// the player's rows changed since (review of D5-5b2).
    load_events: u64,
    /// A player whose answer was thrown away: wait until nothing of it is unconfirmed
    /// before loading again.
    wait_for: Option<PlayerId>,
    /// The player that was found, while the realm it comes in opens.
    found: Option<Box<comes::Found>>,
}

impl Joining {
    /// Keeps `chunks` as the view distance to apply at spawn (the latest wins, like
    /// `ChunkStream::request_view`; constant work per message).
    pub(crate) fn request_view(&mut self, chunks: u8) {
        self.view_request = Some(chunks);
    }
}

/// A join that succeeded: the player to spawn.
#[derive(Clone, Debug)]
struct Joined {
    player: PlayerId,
    session: PlayerSession,
    /// The realm it comes in, which is open.
    realm: RealmId,
    feet: SubBlockPos,
    /// Spawned at the spawn point, not at its saved feet: `placement::place_players` checks it
    /// either way, but lifts it there as far as it takes.
    at_spawn: bool,
    /// The snapshot its row holds now (`saves::LastSaved`).
    saved: PlayerSnapshot,
    /// The view distance the client asked for while joining.
    view_request: Option<u8>,
    /// Its stored role and grants: its rights at spawn.
    grants: StoredGrants,
    /// Its stored stacks.
    inventory: Inventory,
    /// What it had of its gauges.
    gauges: Vec<StoredGauge>,
    /// The statuses it had.
    statuses: Vec<StoredStatus>,
    /// What it waited for before it used items again.
    cooldowns: Vec<StoredCooldown>,
    /// The mode it is in.
    mode: KeptMode,
    /// Where it goes back to from its realm.
    way: Way,
}

/// What a join does next.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one at a time, on the stack of the join it is of: a `Box` would save nothing"
)]
enum Step {
    Wait,
    Refuse(JoinRefusal),
    Spawn {
        player: PlayerId,
        session: PlayerSession,
        /// The realm it comes in, which is open.
        realm: RealmId,
        feet: SubBlockPos,
        /// Spawned at the spawn point, not at its saved feet (S4c-6).
        at_spawn: bool,
        /// The snapshot its row holds now.
        saved: PlayerSnapshot,
        /// Its stored role and grants (none for a new player).
        grants: StoredGrants,
        /// Its stored stacks (none for a new player).
        inventory: Inventory,
        /// What it had of its gauges (none for a new player).
        gauges: Vec<StoredGauge>,
        /// The statuses it had (none for a new player).
        statuses: Vec<StoredStatus>,
        /// What it waited for before it used items again (nothing for a new player).
        cooldowns: Vec<StoredCooldown>,
        /// The mode it is in.
        mode: KeptMode,
        /// Where it goes back to from its realm (nowhere for a new player).
        way: Way,
    },
}

/// Everything a join reads and changes.
#[derive(SystemParam)]
pub(crate) struct JoinContext<'w, 's> {
    tick: Res<'w, Tick>,
    limits: Res<'w, JoinLimits>,
    /// Of each open realm.
    spawns: Realms<'w, 's, &'static SpawnPoint>,
    /// What each open realm lends whoever is in it.
    lends: Realms<'w, 's, (Option<&'static Lent>, Option<&'static RealmGives>)>,
    /// Those that are to open (none in apps without).
    wanted: Option<ResMut<'w, WantedRealms>>,
    bodies: Res<'w, Bodies>,
    /// This run's roles (`None` in apps without commands: no rights, fail closed).
    rights: Option<Res<'w, ServerRights>>,
    edit_limits: Res<'w, EditLimits>,
    streaming: Res<'w, StreamingLimits>,
    sessions: ResMut<'w, Sessions>,
    saves: ResMut<'w, ChunkSaves>,
    ids: Option<ResMut<'w, PlayerIds>>,
    loads: Option<Res<'w, WorldPlayerLoads>>,
    database: Option<Res<'w, WorldDatabase>>,
    world_limits: Res<'w, WorldLimits>,
    /// The game's player character (`None`: players get no appearance).
    looks: Option<Res<'w, PlayerLooks>>,
    /// The packs' gauges (none in apps without content).
    gauges: Option<Res<'w, GaugeRules>>,
    gauge_names: Option<Res<'w, GaugeNames>>,
    /// The packs' statuses, among the rest of what the content does to bodies.
    body_rules: Option<Res<'w, BodyRules>>,
    /// What its items are, how many slots they have, and where they are worn.
    items: Option<Res<'w, Items>>,
    inventory_limits: Option<Res<'w, InventoryLimits>>,
    worn: Option<Res<'w, WornItems>>,
    improves: Option<Res<'w, Improves>>,
    clock: Res<'w, WorldClock>,
    modes: PlayModes<'w>,
    /// The mode of who has none kept.
    world_mode: Option<Res<'w, WorldMode>>,
}

/// Advances every join, once per tick: polls its load, starts it once the player's earlier
/// saves are confirmed, spawns the player or refuses the login (the client is told why).
pub(crate) fn advance_joins(
    // A joining link was `Ready`: it has a phase and a sender.
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &lightyear::prelude::RemoteId,
            &mut Joining,
            &mut LinkPhase,
            &mut MessageSender<PreGameToClient>,
        ),
    >,
    mut join: JoinContext<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    for (link, remote, mut joining, mut phase, mut sender) in &mut links {
        let step = join.advance(&mut joining);
        let done = match step {
            Step::Wait => false,
            Step::Refuse(refusal) => {
                let refusal = join.refuse(&joining.identity, refusal);
                Refusal {
                    link,
                    phase: &mut phase,
                    sender: &mut sender,
                }
                .refuse(refusal.reason(), &mut commands);
                true
            }
            Step::Spawn {
                player,
                session,
                realm,
                feet,
                at_spawn,
                saved,
                grants,
                inventory,
                gauges,
                statuses,
                cooldowns,
                mode,
                way,
            } => {
                let identity = joining.identity.clone();
                let joined = Joined {
                    player,
                    session,
                    realm,
                    feet,
                    at_spawn,
                    saved,
                    view_request: joining.view_request,
                    grants,
                    inventory,
                    gauges,
                    statuses,
                    cooldowns,
                    mode,
                    way,
                };
                join.spawn_player(&mut commands, link, remote.0, &identity, joined);
                true
            }
        };
        if done {
            join.sessions.joining.remove(&joining.identity);
            commands.entity(link).remove::<Joining>();
        }
    }
}

/// A link that left during its join (despawned by lightyear): its identity is free again,
/// and its load, dropped with the component, is given up.
pub(crate) fn forget_join(
    trigger: On<'_, '_, Remove<Joining>>,
    joins: Query<'_, '_, &Joining>,
    mut sessions: ResMut<'_, Sessions>,
) {
    let Ok(joining) = joins.get(trigger.entity) else {
        return;
    };
    if sessions.joining.get(&joining.identity) == Some(&trigger.entity) {
        sessions.joining.remove(&joining.identity);
    }
}

/// A player despawned (its client left): its session ends. It stays known until its saves are
/// confirmed ([`forget_players_that_left`]).
pub(crate) fn end_session(
    trigger: On<'_, '_, Remove<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    mut sessions: ResMut<'_, Sessions>,
) {
    let Ok(session) = players.get(trigger.entity) else {
        return;
    };
    if sessions.online.get(&session.player) == Some(&trigger.entity) {
        sessions.online.remove(&session.player);
        sessions.leaving.insert(session.player);
    }
}

/// Every tick: forgets the players that left once the world database holds all of them, so that
/// what a run remembers follows the players present, not every identity that ever came. A player
/// that comes back is then loaded like any other; a load started before its last row was
/// confirmed is thrown away (`ChunkSaves::player_changed_since`). Without a world database
/// nothing else knows them: they stay.
pub(crate) fn forget_players_that_left(
    mut sessions: ResMut<'_, Sessions>,
    saves: Res<'_, ChunkSaves>,
    loads: Option<Res<'_, WorldPlayerLoads>>,
) {
    if loads.is_none() || sessions.leaving.is_empty() {
        return;
    }
    let Sessions {
        online,
        known,
        identities,
        leaving,
        ..
    } = &mut *sessions;
    leaving.retain(|player| {
        if online.contains_key(player) {
            return false;
        }
        if saves.is_player_unconfirmed(*player) {
            return true;
        }
        if let Some(identity) = identities.remove(player) {
            known.remove(&identity);
        }
        false
    });
}
