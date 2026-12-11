//! The player rows of the tick's batch (step S4c-5a of `reports/Player persistence S4c.md`;
//! ADR 0006 amendment "player persistence design"): players created and joined this tick,
//! committed in the same `CommitTick` as the tick's chunk rows (never a separate request: a
//! player must never be durable without the chunks it acted on, nor the reverse), and which
//! of them the writer has not confirmed yet. A player's row is loaded back only once every
//! save of it is confirmed (INV-28): a load would read an older row.

use game_persistence::{NewPlayer, PlayerJoin, TickBatch};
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
    /// Players with a row the writer has not confirmed.
    pub(super) confirmations: Confirmations<PlayerId>,
}

impl PlayerRows {
    pub(super) fn new_player(&mut self, row: NewPlayer) {
        self.confirmations.recorded(row.player);
        self.new_players.push(row);
    }

    pub(super) fn join(&mut self, join: PlayerJoin) {
        self.confirmations.recorded(join.player());
        self.joins.push(join);
    }

    /// Rows recorded and not taken into a batch yet.
    pub(super) fn has_pending(&self) -> bool {
        !self.new_players.is_empty() || !self.joins.is_empty()
    }

    /// Moves the pending rows into `batch`.
    pub(super) fn take_into(&mut self, batch: &mut TickBatch) {
        batch.new_players.append(&mut self.new_players);
        batch.joins.append(&mut self.joins);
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
    }

    /// Drops the pending rows (halted: nothing more is saved; or no world database).
    pub(super) fn clear_pending(&mut self) {
        self.new_players.clear();
        self.joins.clear();
    }
}

/// Every player `batch` holds a row of, once each.
pub(super) fn batch_players(batch: &TickBatch) -> Vec<PlayerId> {
    let mut players: Vec<PlayerId> = batch
        .new_players
        .iter()
        .map(|row| row.player)
        .chain(batch.joins.iter().map(|join| join.player()))
        .chain(batch.player_saves.iter().map(|save| save.player))
        .collect();
    players.sort_unstable();
    players.dedup();
    players
}
