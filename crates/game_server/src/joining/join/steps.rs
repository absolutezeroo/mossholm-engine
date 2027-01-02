//! What one join does, step by step: admitted, its player loaded, created or rejoined, then
//! spawned, or refused with its reason.

use std::net::IpAddr;

use bevy::prelude::*;
use game_net::{PlayerAction, PlayerAppearance, PlayerGaze, held_input, replicated_player};
use game_persistence::{
    DbError, IdentityKey, ItemOwner, NewPlayer, PlayerJoin, PlayerLoadAnswer, PlayerLookup,
    PlayerSession, PlayerSnapshot, RealmId, StoredGrants, StoredMode, StoredPlayer, TryLoadError,
};
use game_protocol::{MoveInput, PlayerId};
use game_sim::{
    MoveAbilities, MoveState, PlayerMode, Tick, abilities_in, body_with, player_bundle,
};
use lightyear::prelude::{PeerId, ReplicationSender};

use super::comes::{Comes, Found};
use super::{JoinContext, JoinRefusal, Joined, Joining, SessionPlayer, Step};
use crate::appearance::{AppearanceRequest, default_appearance};
use crate::edit::EditLimiter;
use crate::gauges::{Dead, Moment, PlayerGauges, StatusKinds, statuses_entering, with_given};
use crate::inventory::{Inventory, given_by, settle_worn};
use crate::joining::modes::KeptMode;
use crate::joining::move_abilities;
use crate::joining::saves::LastSaved;
use crate::realm::InRealm;
use crate::rights::{SessionGrants, StoredRights};
use crate::session::{Cooldowns, Placing, Way};
use crate::streaming::ChunkStream;
use game_voxel::SubBlockPos;

/// What a load's answer leads to: a step, or another load after the back-off.
#[expect(
    clippy::large_enum_variant,
    reason = "one at a time, on the stack of the join it is of: a `Box` would save nothing"
)]
enum Answered {
    Step(Step),
    Retry,
    /// The answer predates a row of its player (recorded or confirmed since the load
    /// started): thrown away, loaded again once that player is confirmed.
    Stale(PlayerId),
}

impl JoinContext<'_, '_> {
    /// Where a player comes that is nowhere yet.
    pub(super) fn main_spawn(&self) -> SubBlockPos {
        (self.spawns.get(RealmId::MAIN)).map_or_else(SubBlockPos::default, |spawn| spawn.0)
    }

    /// Starts the join of `link` (identity `identity`, netcode peer `peer`, the view
    /// distance its client asked for before `Ready`, the `address` a new player is counted for):
    /// refused (counted and logged here, told to the client by the caller), done at once (no world
    /// database), or left to [`advance_joins`](super::advance_joins).
    pub(crate) fn start(
        &mut self,
        commands: &mut Commands<'_, '_>,
        link: Entity,
        peer: PeerId,
        identity: IdentityKey,
        view_request: Option<u8>,
        address: Option<IpAddr>,
    ) -> Result<(), JoinRefusal> {
        if let Err(refusal) = self.sessions.admit(&identity) {
            return Err(self.refuse(&identity, refusal));
        }
        if self.saves.halted() {
            return Err(self.refuse(&identity, JoinRefusal::SavesHalted));
        }
        if self.loads.is_none() {
            if self.database.is_some() {
                // Never: both binaries insert the loads with the database.
                error!("the world database has no player loads: logins are refused");
                return Err(self.refuse(&identity, JoinRefusal::NoPlayerLoads));
            }
            // No world database: nothing is saved, an identity is a player of this run only.
            let player = match self.sessions.known.get(&identity) {
                Some(&player) => Some(player),
                None => self.sessions.memory_ids.allocate(),
            };
            let Some(player) = player else {
                return Err(self.refuse(&identity, JoinRefusal::NoPlayerIds));
            };
            self.sessions.know(identity.clone(), player);
            let feet = self.main_spawn();
            let joined = Joined {
                player,
                session: PlayerSession::FIRST,
                realm: RealmId::MAIN,
                feet,
                at_spawn: true,
                // Nothing is saved without a world database: never differs.
                saved: PlayerSnapshot {
                    realm: RealmId::MAIN,
                    pos: feet,
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
                view_request,
                grants: StoredGrants::default(),
                inventory: Inventory::default(),
                gauges: Vec::new(),
                statuses: Vec::new(),
                cooldowns: Vec::new(),
                mode: KeptMode::unsaved(self.modes.table(), self.world_mode()),
                way: Way::default(),
            };
            self.spawn_player(commands, link, peer, &identity, joined);
            return Ok(());
        }
        self.sessions.joining.insert(identity.clone(), link);
        commands.entity(link).insert(Joining {
            identity,
            address,
            started: *self.tick,
            load: None,
            retry_in: 0,
            view_request,
            load_events: 0,
            wait_for: None,
            found: None,
        });
        Ok(())
    }

    /// The next step of a join: its load's answer, or the load started once the player's
    /// earlier saves are confirmed.
    pub(super) fn advance(&mut self, joining: &mut Joining) -> Step {
        if self.saves.halted() {
            return Step::Refuse(JoinRefusal::SavesHalted);
        }
        if self.tick.0.wrapping_sub(joining.started.0) >= self.limits.load_timeout_ticks {
            return Step::Refuse(JoinRefusal::Timeout);
        }
        if let Some(found) = joining.found.take() {
            return self.found(joining, found);
        }
        if let Some(pending) = joining.load.take() {
            return match pending.try_answer() {
                Ok(answer) => match self.answered(joining, answer) {
                    Answered::Step(step) => step,
                    Answered::Retry => {
                        joining.retry_in = self.world_limits.load_retry_ticks();
                        Step::Wait
                    }
                    Answered::Stale(player) => {
                        joining.wait_for = Some(player);
                        Step::Wait
                    }
                },
                Err(pending) => {
                    joining.load = Some(pending);
                    Step::Wait
                }
            };
        }
        if joining.retry_in > 0 {
            joining.retry_in -= 1;
            return Step::Wait;
        }
        if let Some(player) = joining.wait_for {
            if self.saves.is_player_unconfirmed(player) {
                return Step::Wait;
            }
            joining.wait_for = None;
        }
        if let Some(&player) = self.sessions.known.get(&joining.identity) {
            if self.sessions.online.contains_key(&player) {
                return Step::Refuse(JoinRefusal::AlreadyOnline);
            }
            // Its row would be older than what the server holds (INV-28).
            if self.saves.is_player_unconfirmed(player) {
                return Step::Wait;
            }
        }
        let Some(loads) = &self.loads else {
            return Step::Refuse(JoinRefusal::NoPlayerLoads);
        };
        match loads.0.try_load(joining.identity.clone()) {
            Ok(pending) => {
                joining.load_events = self.saves.player_events();
                joining.load = Some(pending);
                Step::Wait
            }
            // Shared with the chunk loads: tried again next tick, within the timeout.
            Err(TryLoadError::Full) => Step::Wait,
            Err(TryLoadError::Closed) => Step::Refuse(JoinRefusal::DatabaseClosed),
        }
    }

    fn answered(&mut self, joining: &mut Joining, answer: PlayerLoadAnswer) -> Answered {
        let identity = &joining.identity;
        Answered::Step(match answer {
            Ok(PlayerLookup::Absent) => {
                if self.sessions.known.contains_key(identity) {
                    // Created this run and confirmed, yet not found: never create it again.
                    error!(
                        provider = identity.provider().as_db(),
                        "a player created this run is missing from the world database"
                    );
                    return Answered::Step(Step::Refuse(JoinRefusal::Corrupt));
                }
                self.create(identity, joining.address)
            }
            Ok(PlayerLookup::Found(stored))
                if self
                    .saves
                    .player_changed_since(stored.player, joining.load_events) =>
            {
                debug!(
                    player_id = stored.player.get(),
                    "a player load predates a row of the player: loaded again"
                );
                return Answered::Stale(stored.player);
            }
            Ok(PlayerLookup::Found(stored)) => {
                // The wait for confirmations covers this identity's player only: a player this
                // run knows under another identity may have been read before that identity's
                // join was committed (a stale session would fail the commit and halt the saves).
                // ponytail: refused until identities are linked (the LAN step); then date the
                // load against the player's latest recorded row instead.
                if self.sessions.is_of_another(stored.player, identity) {
                    Step::Refuse(JoinRefusal::PlayerOfAnotherIdentity)
                } else {
                    self.found(joining, Box::new(Found::new(stored)))
                }
            }
            Err(DbError::Corrupt { .. }) => Step::Refuse(JoinRefusal::Corrupt),
            Err(DbError::Closed) => Step::Refuse(JoinRefusal::DatabaseClosed),
            Err(e) => {
                // Transient (a lock held elsewhere, an I/O error): loaded again after the
                // back-off, within the timeout.
                debug!(error = %e, "a player load failed: tried again");
                return Answered::Retry;
            }
        })
    }

    /// A first login: a new player at the spawn point, its rows in this tick's batch.
    /// At most `max_new_players_per_hour`: anybody with a key may name identities without end, and
    /// each player's rows stay in the database for good. From one `address`, at most
    /// `max_new_players_per_hour_per_address`: one machine alone keeps no newcomer out.
    fn create(&mut self, identity: &IdentityKey, address: Option<IpAddr>) -> Step {
        let created = &mut self.sessions.created;
        if !created.take(*self.tick, address, &self.limits) {
            return Step::Refuse(JoinRefusal::TooManyNewPlayers);
        }
        let Some(player) = self.ids.as_mut().and_then(|ids| ids.allocate()) else {
            if self.ids.is_none() {
                error!("the server has no player id allocator: new players are refused");
            }
            return Step::Refuse(JoinRefusal::NoPlayerIds);
        };
        let feet = self.main_spawn();
        let saved = PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: feet,
            yaw: 0,
            flying: false,
            noclip: false,
        };
        let row = NewPlayer {
            player,
            identity: identity.clone(),
            snapshot: saved,
        };
        // An id allocated but never written is simply never used: ids are not reused.
        if !self.saves.record_new_player(row) {
            return Step::Refuse(JoinRefusal::NotRecorded);
        }
        self.sessions.know(identity.clone(), player);
        let mut inventory = Inventory::default();
        let whose = SessionPlayer {
            player,
            session: PlayerSession::FIRST,
        };
        let mode = self.enter_mode(None, &mut inventory, (whose, RealmId::MAIN));
        Step::Spawn {
            player,
            session: PlayerSession::FIRST,
            realm: RealmId::MAIN,
            feet,
            at_spawn: true,
            saved,
            grants: StoredGrants::default(),
            inventory,
            gauges: Vec::new(),
            statuses: Vec::new(),
            cooldowns: Vec::new(),
            mode,
            way: Way::default(),
        }
    }

    /// A player saved before: it comes in as soon as the realm it comes in is open.
    fn found(&mut self, joining: &mut Joining, mut found: Box<Found>) -> Step {
        // What it was read with is older than what the server holds: read again.
        let since = joining.load_events;
        if (self.saves).player_changed_since(found.stored.player, since) {
            joining.wait_for = Some(found.stored.player);
            return Step::Wait;
        }
        let Some(comes) = self.comes(&mut found, joining.started) else {
            joining.found = Some(found);
            return Step::Wait;
        };
        self.rejoin(&joining.identity, found.stored, comes)
    }

    /// A player saved before: its session bump in this tick's batch, spawned where it `comes`.
    fn rejoin(&mut self, identity: &IdentityKey, stored: StoredPlayer, comes: Comes) -> Step {
        if self.sessions.online.contains_key(&stored.player) {
            return Step::Refuse(JoinRefusal::AlreadyOnline);
        }
        let Some(join) = PlayerJoin::new(stored.player, stored.session) else {
            return Step::Refuse(JoinRefusal::LastSession);
        };
        // Its stacks may be exchanged for those of another set, in the same batch.
        if !self.saves.accepts_edits() {
            return Step::Wait;
        }
        if !self.saves.record_join(join) {
            // Something of it is not confirmed: never here today (an identity waits for its
            // own player's confirmations before loading, and another identity's player is
            // refused above); loaded again next tick, within the timeout.
            return Step::Wait;
        }
        self.sessions.know(identity.clone(), stored.player);
        let mut inventory = Inventory::from_stored(stored.items);
        let whose = SessionPlayer {
            player: stored.player,
            session: join.to(),
        };
        let saved = self.save_where_it_comes(&comes, whose, stored.snapshot);
        let Comes {
            realm,
            feet,
            at_spawn,
            way,
            ..
        } = comes;
        let mode = self.enter_mode(stored.mode, &mut inventory, (whose, realm));
        // The packs may have changed since: each thing it wears is put back in its slot.
        if let Some((worn, limits)) = self.worn.as_ref().zip(self.inventory_limits.as_ref()) {
            let owner = ItemOwner::Player(whose.player);
            settle_worn(
                &mut inventory,
                &worn.0,
                (owner, limits.slots),
                &mut self.saves,
            );
        }
        Step::Spawn {
            player: stored.player,
            session: join.to(),
            realm,
            feet,
            at_spawn,
            saved,
            grants: stored.grants,
            inventory,
            gauges: stored.gauges,
            statuses: stored.statuses,
            cooldowns: stored.cooldowns,
            mode,
            way,
        }
    }

    /// The mode the players of this world start in.
    fn world_mode(&self) -> Option<u8> {
        self.world_mode.as_ref().and_then(|mode| mode.0)
    }

    /// The mode the player `whose` enters in, its row being `stored`, and what it holds in that `realm`.
    fn enter_mode(
        &mut self,
        stored: Option<StoredMode>,
        held: &mut Inventory,
        (whose, realm): (SessionPlayer, RealmId),
    ) -> KeptMode {
        let lent = self.lends.get(realm).and_then(|(lent, _)| lent.cloned());
        let modes = (
            self.modes.table(),
            self.world_mode(),
            lent.unwrap_or_default(),
        );
        KeptMode::entering(stored, held, modes, whose, &mut self.saves)
    }

    /// Spawns `player`, controlled and predicted by `link`'s client only, with its mode and the movement
    /// abilities that its rights (`mossholm.fly` and its role's fly speed quota) and that mode give, and
    /// gives the link its rights, its edit rate limiter and its [`ChunkStream`] (the client
    /// never asks for chunks, INV-18).
    pub(super) fn spawn_player(
        &mut self,
        commands: &mut Commands<'_, '_>,
        link: Entity,
        peer: PeerId,
        identity: &IdentityKey,
        joined: Joined,
    ) {
        let Joined {
            player,
            session,
            realm,
            feet,
            at_spawn,
            saved,
            view_request,
            grants,
            inventory,
            gauges,
            statuses,
            cooldowns,
            mode: kept,
            way,
        } = joined;
        // Its rights: from what the world database holds of it. Without the
        // server's rights (an app without commands), none: fail closed, no flight.
        let rights = self.rights.as_ref().map(|server| {
            server.rights_for(
                identity.provider(),
                Some(player),
                &grants,
                crate::rights::now_ms(),
            )
        });
        let mode = kept.now().map(PlayerMode);
        let given = match (&self.rights, &rights) {
            (Some(server), Some(rights)) => move_abilities(server, rights),
            _ => MoveAbilities::default(),
        };
        let mut abilities = abilities_in(self.modes.rules(mode.as_ref()), given);
        let mut gauges = match (&self.gauges, &self.gauge_names) {
            (Some(rules), Some(names)) => {
                PlayerGauges::entering(rules, names, &gauges, self.clock.ticks())
            }
            _ => PlayerGauges::default(),
        };
        // One who left dead is dead from its first tick here, before it is even placed.
        let dead =
            (self.gauges.as_ref()).is_some_and(|rules| gauges.emptied(rules, self.clock.ticks()));
        abilities.inert = dead;
        let no_kinds = StatusKinds::default();
        let kinds = (self.body_rules.as_ref()).map_or(&no_kinds, |bodies| &bodies.statuses);
        let at = Moment::after(*self.tick, *self.clock);
        let (mut held, strangers) = statuses_entering(kinds, &statuses, dead, at);
        // Before its gauges are brought within their bounds, which what it wears may move.
        if let Some((items, bodies)) = self.items.as_ref().zip(self.body_rules.as_ref())
            && !dead
        {
            let worn = (
                &bodies.given,
                self.worn.as_deref(),
                self.improves.as_deref(),
            );
            let of_realm = self.lends.get(realm).and_then(|(_, gives)| gives);
            let gives = given_by((&inventory, None), items, worn)
                .and(of_realm.map_or(&[][..], |gives| &gives.0));
            held = with_given(kinds, &held, &gives);
        }
        // Asked of its body too, and of what lasts on it in the first tick it moves in: a status may let it
        // fly, or keep it from it.
        let first = Tick(self.tick.0.wrapping_add(1));
        let body = body_with(&self.bodies, None, Some(&held), first);
        let able = abilities.within(&body);
        if saved.flying && !able.fly {
            gauges.spare_fall();
        }
        let gauges = gauges.with_statuses(statuses, strangers, at);
        // `insert` after the bundle: it already holds a default `MoveAbilities`, and a bundle
        // with a component twice panics.
        let entity = commands
            .spawn((
                player_bundle(feet),
                self.bodies.players(),
                replicated_player(link, peer),
                (SessionPlayer { player, session }, InRealm(realm)),
                LastSaved(saved),
                AppearanceRequest::default(),
                PlayerGaze::default(),
                PlayerAction::default(),
                crate::gaze::SaidHand::default(),
                (inventory, gauges, held),
                Cooldowns::entering(cooldowns, *self.tick),
                (kept, way),
            ))
            .insert(abilities)
            .id();
        if let Some(mode) = mode {
            commands.entity(entity).insert(mode);
        }
        if dead {
            commands.entity(entity).insert(Dead::default());
        }
        // The game's default look until its client declares one (ADR 0043 amendment: sent at
        // every connection, never stored).
        if let Some(look) = self
            .looks
            .as_deref()
            .and_then(|looks| default_appearance(&looks.0))
        {
            commands.entity(entity).insert(PlayerAppearance(look));
        }
        // ADR 0031: a player saved noclipping (it was flying too: noclip only
        // while flying) comes back noclipping only if it may still fly and noclip; then it
        // skips the inside-blocks check (blocks are where a noclipper may be: `Placing`'s
        // noclip variant never lifts it, but still sends it to the spawn point next to a chunk
        // that will never load, or past the timeout), and the simulation's stay-inside rule
        // keeps it noclipping there. Otherwise it is placed like anyone (lifted out, or to the
        // spawn point).
        // Asked of its body too: one that cannot would be left in the blocks.
        let noclip = saved.noclip && saved.flying && able.noclip && able.fly;
        commands.entity(entity).insert(if at_spawn {
            Placing::at_spawn(*self.tick)
        } else {
            Placing {
                since: *self.tick,
                noclip,
                at_spawn: false,
            }
        });
        // A player saved flying comes back flying, if it may still fly (the grant
        // is its rights' or a status's, never the row's). It holds the fly bit (and the noclip
        // mode, above) and its heading until its client's inputs cover the simulated ticks
        // (`game_net::held_input` prefills lightyear's input buffer: its first message would
        // otherwise reset the input to the default, and the player fell for the ticks the
        // client runs ahead); its client seeds its toggles from the replicated `MoveState`.
        if saved.flying && able.fly {
            let modes = if noclip { MoveInput::NOCLIP } else { 0 };
            let input = MoveInput {
                yaw: saved.yaw,
                buttons: MoveInput::FLY,
                fly_speed: 0,
                modes,
                pitch: 0,
            };
            commands.entity(entity).insert((
                MoveState {
                    prev_buttons: MoveInput::FLY,
                    prev_modes: modes,
                    ..MoveState::default()
                },
                held_input(*self.tick, input),
            ));
        }
        let mut stream = ChunkStream::new(&self.streaming);
        if let Some(chunks) = view_request {
            stream.request_view(chunks);
        }
        // `ReplicationSender` only now (review): a link replicates nothing before
        // its player exists, not even the other players (lightyear admits a link into
        // replication when it gains the sender, and then sends what already exists).
        commands.entity(link).insert((
            EditLimiter::new(*self.tick, &self.edit_limits),
            (stream, InRealm(realm)),
            ReplicationSender,
        ));
        // Its rights, and what the world database holds of it kept on the link for the
        // commands that change it (`joining::follow_rights` keeps the abilities in step).
        if let Some(rights) = rights {
            commands.entity(link).insert(rights);
        }
        commands
            .entity(link)
            .insert((StoredRights(grants), SessionGrants::default()));
        self.sessions.online.insert(player, entity);
        // The provider, never the subject (the netcode id of a development client is one).
        info!(
            provider = identity.provider().as_db(),
            player = player.get(),
            session = session.get(),
            can_fly = abilities.fly,
            max_fly_speed = abilities.max_fly_speed,
            "player joined: spawned, chunk stream started"
        );
    }

    /// Counts and logs a refused login: `warn` for what an operator must see (a damaged or
    /// stopped database, a timeout, a missing resource; the limit of new players, which a client
    /// meets at will, the first time only), `debug` otherwise. Returns `refusal`,
    /// which the caller tells the client.
    pub(super) fn refuse(&mut self, identity: &IdentityKey, refusal: JoinRefusal) -> JoinRefusal {
        let count = self.sessions.refused.entry(refusal).or_default();
        let first = *count == 0;
        *count = count.saturating_add(1);
        let provider = identity.provider().as_db();
        match refusal {
            JoinRefusal::AlreadyJoining | JoinRefusal::AlreadyOnline | JoinRefusal::SavesHalted => {
                debug!(provider, %refusal, "login refused: no player");
            }
            JoinRefusal::TooManyNewPlayers if !first => {
                debug!(provider, %refusal, "login refused: no player");
            }
            JoinRefusal::TooManyNewPlayers
            | JoinRefusal::Timeout
            | JoinRefusal::Corrupt
            | JoinRefusal::DatabaseClosed
            | JoinRefusal::NoPlayerIds
            | JoinRefusal::LastSession
            | JoinRefusal::NoPlayerLoads
            | JoinRefusal::NotRecorded
            | JoinRefusal::PlayerOfAnotherIdentity => {
                warn!(provider, %refusal, "login refused: no player");
            }
        }
        refusal
    }
}
