//! The player rows of the tick's batch (steps S4c-5a and S4c-7 of `reports/Player persistence
//! S4c.md`; ADR 0006 amendment "player persistence design"): players created, joined and saved
//! this tick, changes of their roles and grants (ADR 0031) and of their stacks
//! (ADR 0024), committed in the same `CommitTick` as the tick's chunk rows (never a separate
//! request: a
//! player must never be durable without the chunks it acted on, nor the reverse), and which
//! of them the writer has not confirmed yet. A player's row is loaded back only once every
//! save of it is confirmed (INV-28): a load would read an older row.

use std::collections::{BTreeMap, BTreeSet};

use game_persistence::{
    CooldownSave, GaugeSave, ItemOp, ItemOwner, ModeSave, NewPlayer, PermissionChange, PlayerJoin,
    PlayerSave, RequestId, StatusSave, TickBatch, WaySave,
};
use game_protocol::PlayerId;

use super::confirm::Confirmations;

#[cfg(test)]
mod tests;

#[derive(Debug, Default)]
pub(super) struct PlayerRows {
    /// Players created this tick (their first login), in order.
    new_players: Vec<NewPlayer>,
    /// Joins of players saved before, in order.
    joins: Vec<PlayerJoin>,
    /// Saves not taken into a batch yet: the newest per player (the writer refuses two saves of
    /// one player in a batch).
    saves: BTreeMap<PlayerId, PlayerSave>,
    /// What players have of their gauges, not taken into a batch yet: likewise.
    gauges: BTreeMap<PlayerId, GaugeSave>,
    /// The statuses of players, not taken into a batch yet: likewise.
    statuses: BTreeMap<PlayerId, StatusSave>,
    /// What players wait for before they use items again, not taken into a batch yet: likewise.
    cooldowns: BTreeMap<PlayerId, CooldownSave>,
    /// The modes of players and the sets of slots they have aside, not taken into a batch yet: likewise.
    modes: BTreeMap<PlayerId, ModeSave>,
    /// The places players go back to, not taken into a batch yet: likewise.
    ways: BTreeMap<PlayerId, WaySave>,
    /// Permission changes, in the order they were made (each with its audit row; written
    /// after the player rows).
    permissions: Vec<PermissionChange>,
    /// Item operations, in the order the server applied them.
    items: Vec<ItemOp>,
    /// The players whose stacks one of [`Self::items`] changed without naming them.
    gathered: BTreeSet<PlayerId>,
    /// The same of the batch that was made of them last, until it is sent.
    in_batch: BTreeSet<PlayerId>,
    /// Players with a row the writer has not confirmed (a permission change counts for its
    /// target: its grants must never be loaded while one is in flight).
    pub(super) confirmations: Confirmations<PlayerId>,
    /// Events of players' rows (one recorded, or confirmed), counted: the dating of a load
    /// (review of D5-5b2). A load started at count `n` is stale for a player whose last event
    /// is past `n`: a row recorded after it started, or confirmed after it (committed while
    /// the reader may already have read).
    events: u64,
    /// Each player's last event, for the players with a row this run.
    last_event: BTreeMap<PlayerId, u64>,
}

impl PlayerRows {
    /// An event of `player`'s rows: recorded, or confirmed.
    pub(super) fn touch(&mut self, player: PlayerId) {
        self.events = self.events.wrapping_add(1);
        self.last_event.insert(player, self.events);
    }

    /// The count of events so far: what a load starting now is dated with.
    pub(super) fn events(&self) -> u64 {
        self.events
    }

    /// Whether `player` had an event since count `since`.
    pub(super) fn touched_since(&self, player: PlayerId, since: u64) -> bool {
        self.last_event
            .get(&player)
            .is_some_and(|&event| event > since)
    }

    pub(super) fn new_player(&mut self, row: NewPlayer) {
        self.touch(row.player);
        self.confirmations.recorded(row.player);
        self.new_players.push(row);
    }

    pub(super) fn join(&mut self, join: PlayerJoin) {
        self.touch(join.player());
        self.confirmations.recorded(join.player());
        self.joins.push(join);
    }

    pub(super) fn permission(&mut self, change: PermissionChange) {
        self.touch(change.target());
        self.confirmations.recorded(change.target());
        self.permissions.push(change);
    }

    /// An operation on players' stacks: their stacks are never loaded while it is in flight.
    pub(super) fn item(&mut self, op: ItemOp) {
        for player in holders(&op) {
            self.touch(player);
            self.confirmations.recorded(player);
        }
        self.items.push(op);
    }

    /// The last item operation changed the stacks of `player`, which it does not name.
    pub(super) fn gathered(&mut self, player: PlayerId) {
        self.touch(player);
        self.confirmations.recorded(player);
        self.gathered.insert(player);
    }

    /// Request `id` took the batch whose rows name `players`: they wait for its answer, with those its
    /// operations do not name.
    pub(super) fn sent(&mut self, id: RequestId, mut players: Vec<PlayerId>) {
        players.extend(std::mem::take(&mut self.in_batch));
        players.sort_unstable();
        players.dedup();
        self.confirmations.sent(id, players);
    }

    /// `save` replaces any save of its player not taken into a batch yet.
    pub(super) fn save(&mut self, save: PlayerSave) {
        self.touch(save.player);
        self.confirmations.recorded(save.player);
        self.saves.insert(save.player, save);
    }

    /// `save` replaces what was recorded of its player's gauges and not taken into a batch yet.
    pub(super) fn gauges(&mut self, save: GaugeSave) {
        self.touch(save.player);
        self.confirmations.recorded(save.player);
        self.gauges.insert(save.player, save);
    }

    /// `save` replaces what was recorded of its player's statuses and not taken into a batch yet.
    pub(super) fn statuses(&mut self, save: StatusSave) {
        self.touch(save.player);
        self.confirmations.recorded(save.player);
        self.statuses.insert(save.player, save);
    }

    /// `save` replaces what was recorded of its player's cooldowns and not taken into a batch yet.
    pub(super) fn cooldowns(&mut self, save: CooldownSave) {
        self.touch(save.player);
        self.confirmations.recorded(save.player);
        self.cooldowns.insert(save.player, save);
    }

    /// `save` replaces what was recorded of its player's mode and not taken into a batch yet.
    pub(super) fn mode(&mut self, save: ModeSave) {
        self.touch(save.player);
        self.confirmations.recorded(save.player);
        self.modes.insert(save.player, save);
    }

    /// `save` replaces what was recorded of the places its player goes back to and not taken into a batch yet.
    pub(super) fn way(&mut self, save: WaySave) {
        self.touch(save.player);
        self.confirmations.recorded(save.player);
        self.ways.insert(save.player, save);
    }

    /// Rows recorded and not taken into a batch yet.
    pub(super) fn has_pending(&self) -> bool {
        !self.new_players.is_empty()
            || !self.joins.is_empty()
            || !self.saves.is_empty()
            || !self.gauges.is_empty()
            || !self.statuses.is_empty()
            || !self.cooldowns.is_empty()
            || !self.modes.is_empty()
            || !self.ways.is_empty()
            || !self.permissions.is_empty()
            || !self.items.is_empty()
    }

    /// The item operations not taken into a batch yet (tests).
    #[cfg(test)]
    pub(super) fn pending_items(&self) -> Vec<ItemOp> {
        self.items.clone()
    }

    /// The saves not taken into a batch yet (tests).
    #[cfg(test)]
    pub(super) fn pending_saves(&self) -> Vec<PlayerSave> {
        self.saves.values().copied().collect()
    }

    /// The cooldowns not taken into a batch yet (tests).
    #[cfg(test)]
    pub(super) fn pending_cooldowns(&self) -> Vec<CooldownSave> {
        self.cooldowns.values().cloned().collect()
    }

    /// The modes not taken into a batch yet (tests).
    #[cfg(test)]
    pub(super) fn pending_modes(&self) -> Vec<ModeSave> {
        self.modes.values().cloned().collect()
    }

    /// The places players go back to, not taken into a batch yet (tests).
    #[cfg(test)]
    pub(super) fn pending_ways(&self) -> Vec<Vec<game_persistence::WayPlace>> {
        self.ways.values().map(|save| save.places.clone()).collect()
    }

    /// Moves the pending rows into `batch`.
    pub(super) fn take_into(&mut self, batch: &mut TickBatch) {
        batch.new_players.append(&mut self.new_players);
        batch.joins.append(&mut self.joins);
        batch
            .player_saves
            .extend(std::mem::take(&mut self.saves).into_values());
        batch
            .gauge_saves
            .extend(std::mem::take(&mut self.gauges).into_values());
        batch
            .status_saves
            .extend(std::mem::take(&mut self.statuses).into_values());
        batch
            .cooldown_saves
            .extend(std::mem::take(&mut self.cooldowns).into_values());
        batch
            .mode_saves
            .extend(std::mem::take(&mut self.modes).into_values());
        batch
            .way_saves
            .extend(std::mem::take(&mut self.ways).into_values());
        batch.permissions.append(&mut self.permissions);
        batch.items.append(&mut self.items);
        self.in_batch.append(&mut self.gathered);
    }

    /// A player is created at most once per batch, and two new players never share an
    /// identity: the writer refuses such a batch (`InvalidBatch`), which halts the saves.
    pub(super) fn may_create(&self, row: &NewPlayer) -> bool {
        !self
            .new_players
            .iter()
            .any(|pending| pending.player == row.player || pending.identity == row.identity)
    }

    /// Players with a row recorded and not taken into a batch yet.
    pub(super) fn pending(&self) -> impl Iterator<Item = PlayerId> + '_ {
        self.new_players
            .iter()
            .map(|row| row.player)
            .chain(self.joins.iter().map(|join| join.player()))
            .chain(self.saves.keys().copied())
            .chain(self.gauges.keys().copied())
            .chain(self.statuses.keys().copied())
            .chain(self.cooldowns.keys().copied())
            .chain(self.modes.keys().copied())
            .chain(self.ways.keys().copied())
            .chain(self.permissions.iter().map(PermissionChange::target))
            .chain(self.items.iter().flat_map(holders))
            .chain(self.gathered.iter().copied())
    }

    /// Drops the pending rows (halted: nothing more is saved; or no world database).
    pub(super) fn clear_pending(&mut self) {
        self.new_players.clear();
        self.joins.clear();
        self.saves.clear();
        self.gauges.clear();
        self.statuses.clear();
        self.cooldowns.clear();
        self.modes.clear();
        self.ways.clear();
        self.permissions.clear();
        self.items.clear();
        self.gathered.clear();
        self.in_batch.clear();
    }
}

/// The players whose stacks `op` changes.
fn holders(op: &ItemOp) -> impl Iterator<Item = PlayerId> + use<> {
    op.owners().into_iter().filter_map(|owner| match owner {
        ItemOwner::Player(player) | ItemOwner::Aside(player, _) | ItemOwner::Waiting(player) => {
            Some(player)
        }
        // A chunk, not a player, waits for the write.
        ItemOwner::Block(..) | ItemOwner::Item(_) | ItemOwner::Lying(..) => None,
    })
}

/// Every player `batch` holds a row of, once each.
pub(super) fn batch_players(batch: &TickBatch) -> Vec<PlayerId> {
    let mut players: Vec<PlayerId> = batch
        .new_players
        .iter()
        .map(|row| row.player)
        .chain(batch.joins.iter().map(|join| join.player()))
        .chain(batch.player_saves.iter().map(|save| save.player))
        .chain(batch.gauge_saves.iter().map(|save| save.player))
        .chain(batch.status_saves.iter().map(|save| save.player))
        .chain(batch.cooldown_saves.iter().map(|save| save.player))
        .chain(batch.mode_saves.iter().map(|save| save.player))
        .chain(batch.way_saves.iter().map(|save| save.player))
        .chain(batch.permissions.iter().map(PermissionChange::target))
        .chain(batch.items.iter().flat_map(holders))
        .collect();
    players.sort_unstable();
    players.dedup();
    players
}
