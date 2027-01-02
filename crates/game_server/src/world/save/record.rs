//! What the tick records to be saved: edits, players, permissions, sky, surface and timed cells.

#[cfg(test)]
use std::ops::Deref;
use std::ops::DerefMut;

use bevy::prelude::*;
use game_persistence::{
    CooldownSave, CreatureWrite, FluidRecord, GaugeSave, ItemOp, ItemOwner, JournalEdit, LandGiven,
    LandLack, LyingPlace, MetaChange, MetaKey, ModWrite, ModeSave, NewPlayer, OwedGive,
    PermissionChange, PlayerJoin, PlayerSave, RealmId, RealmMetaChange, SkyRow, StatusSave,
    SurfaceWrite, WaySave, WorkRecord,
};
use game_protocol::{ItemId, PlayerId};
use game_sim::Tick;
use game_voxel::{ChunkPos, LocalPos};
#[cfg(test)]
use std::collections::BTreeMap;

use super::{ChunkSaves, SavesOf};
use crate::mechanisms::EditRecord;
use crate::mechanisms::TimedRows;
use crate::realm::RealmChunk;

impl ChunkSaves {
    /// `row`'s player was created this tick (its first login): its rows ride the tick's
    /// batch. Refused (`false`, nothing recorded) while halted, for a player id already
    /// waiting for its confirmation, or an identity already created in a batch not sent: the
    /// writer would refuse the batch (`InvalidBatch`, or the identity's key), which halts the
    /// saves for everyone. The caller refuses the login then.
    #[must_use]
    pub fn record_new_player(&mut self, row: NewPlayer) -> bool {
        if self.halted || self.is_player_unconfirmed(row.player) || !self.players.may_create(&row) {
            return false;
        }
        self.players.new_player(row);
        true
    }

    /// A player saved before joined this tick: its session bump rides the tick's batch.
    /// Refused (`false`, nothing recorded) while halted, or while something of the player is
    /// not confirmed (its row would be older than what the server holds, INV-28, and a second
    /// join from the same session would fail the commit as stale). The caller waits or
    /// refuses the login then.
    #[must_use]
    pub fn record_join(&mut self, join: PlayerJoin) -> bool {
        if self.halted || self.is_player_unconfirmed(join.player()) {
            return false;
        }
        self.players.join(join);
        true
    }

    /// `change` (a player's role or grant) rides the tick's batch, after the
    /// player rows, with its audit row; its target is unconfirmed until the request carrying
    /// it is confirmed (a join never loads grants older than the server's). Refused (`false`,
    /// nothing recorded) while halted: the change must then not be applied either.
    #[must_use]
    pub fn record_permission_change(&mut self, change: PermissionChange) -> bool {
        if self.halted {
            return false;
        }
        self.players.permission(change);
        true
    }

    /// `op` (the item system's, applied to the inventories this tick, ADR 0024) rides the tick's
    /// batch after its blocks, in the order given; its players are not loaded again until it is
    /// confirmed (INV-28), and the chunks of its containers and of what lies in the world stay in
    /// memory until then. Refused (`false`, nothing recorded) while halted: the operation must then
    /// not be applied either.
    #[must_use]
    pub(crate) fn record_item_op(&mut self, op: ItemOp) -> bool {
        if self.halted {
            return false;
        }
        // The chunk whose stacks they are stays in memory until they are on disk, so that what
        // was read of it is never older than what was done.
        for chunk in item_chunks(&op) {
            self.confirmations.recorded(chunk);
        }
        self.players.item(op);
        true
    }

    /// [`Self::record_item_op`], for an operation on what is inside a stack that `player` holds: it may name that
    /// stack alone (picked up straight into it, moved within it, thrown out of it), and the player's stacks are not
    /// loaded either while it is in flight.
    pub(crate) fn record_inside(&mut self, op: ItemOp, player: PlayerId) -> bool {
        let recorded = self.record_item_op(op);
        if recorded {
            self.players.gathered(player);
        }
        recorded
    }

    /// A creature is so at the end of the tick (ADR 0096): it rides the tick's batch, in place of what waits
    /// there of the same one, and keeps unconfirmed the chunk it is in and those its row was in. Those that are
    /// not `loaded` are not loaded again before that is confirmed. Nothing while halted.
    pub(crate) fn record_creature(
        &mut self,
        mut write: CreatureWrite,
        loaded: impl Fn(RealmChunk) -> bool,
    ) {
        if self.halted {
            return;
        }
        for chunk in creature_chunks(&write) {
            self.confirmations.recorded(chunk);
            if !loaded(chunk) {
                self.leaving.insert(chunk);
            }
        }
        if let Some(before) = self.rows.creatures.remove(&write.key) {
            write.from.extend(before.from);
            write.from.extend(before.now.map(|(chunk, _)| chunk));
            write.from.sort_unstable();
            write.from.dedup();
        }
        self.rows.creatures.insert(write.key, write);
    }

    /// This land was given its creatures: with them, in the tick's batch. Nothing while halted.
    pub(crate) fn record_land_given(&mut self, given: impl IntoIterator<Item = LandGiven>) {
        if !self.halted {
            self.rows.land_given.extend(given);
        }
    }

    /// These regions of land lack so many: with those that died there, in the tick's batch. Nothing while halted.
    pub(crate) fn record_land_lacks(&mut self, lacks: impl IntoIterator<Item = LandLack>) {
        if !self.halted {
            let by_place = |lack: LandLack| ((lack.spawn.clone(), lack.region), lack);
            self.rows.land_lacks.extend(lacks.into_iter().map(by_place));
        }
    }

    /// `save` (a player's state at the end of the tick, in its current session) rides the
    /// tick's batch, replacing any save of that player not sent yet. Refused
    /// (`false`, nothing recorded) while halted.
    #[must_use]
    pub fn record_player_save(&mut self, save: PlayerSave) -> bool {
        if self.halted {
            return false;
        }
        self.players.save(save);
        true
    }

    /// Records `save`, what a player has of its gauges (ADR 0086), as [`Self::record_player_save`].
    #[must_use]
    pub(crate) fn record_gauges(&mut self, save: GaugeSave) -> bool {
        if self.halted {
            return false;
        }
        self.players.gauges(save);
        true
    }

    /// Records `save`, every status a player has (ADR 0086), as [`Self::record_player_save`].
    #[must_use]
    pub(crate) fn record_statuses(&mut self, save: StatusSave) -> bool {
        if self.halted {
            return false;
        }
        self.players.statuses(save);
        true
    }

    /// Records `save`, every cooldown of a player (ADR 0023), as [`Self::record_player_save`].
    #[must_use]
    pub(crate) fn record_cooldowns(&mut self, save: CooldownSave) -> bool {
        if self.halted {
            return false;
        }
        self.players.cooldowns(save);
        true
    }

    /// Records `save`, the mode of a player and the sets of slots it has aside (ADR 0099), as
    /// [`Self::record_player_save`].
    #[must_use]
    pub(crate) fn record_mode(&mut self, save: ModeSave) -> bool {
        if self.halted {
            return false;
        }
        self.players.mode(save);
        true
    }

    /// Records `save`, the places a player goes back to (ADR 0109), as [`Self::record_player_save`].
    #[must_use]
    pub(crate) fn record_way(&mut self, save: WaySave) -> bool {
        if self.halted {
            return false;
        }
        self.players.way(save);
        true
    }

    /// The places players go back to, not taken into a batch yet.
    #[cfg(test)]
    pub(crate) fn pending_ways(&self) -> Vec<Vec<game_persistence::WayPlace>> {
        self.players.pending_ways()
    }

    /// The modes not taken into a batch yet.
    #[cfg(test)]
    pub(crate) fn pending_modes(&self) -> Vec<ModeSave> {
        self.players.pending_modes()
    }

    /// The cooldowns not taken into a batch yet.
    #[cfg(test)]
    pub(crate) fn pending_cooldowns(&self) -> Vec<CooldownSave> {
        self.players.pending_cooldowns()
    }

    /// `text`, what `realm` keeps under `key` and may count from the world's clock (the day's anchor), rides
    /// the tick's batch with that clock, in place of what waits there. What the main one keeps is the world's. Refused
    /// (`false`, nothing recorded) while halted: the change must then not be applied either.
    #[must_use]
    pub(crate) fn record_meta(&mut self, realm: RealmId, key: MetaKey, text: String) -> bool {
        self.change_meta(realm, key, Some(text))
    }

    /// `realm` keeps nothing of its own for `key` any more, in the tick's batch. `false` as [`Self::record_meta`].
    pub(crate) fn forget_meta(&mut self, realm: RealmId, key: MetaKey) -> bool {
        self.change_meta(realm, key, None)
    }

    fn change_meta(&mut self, realm: RealmId, key: MetaKey, value: Option<String>) -> bool {
        if self.halted {
            return false;
        }
        let change = MetaChange { key, value };
        if realm.is_main() {
            self.rows.meta.retain(|other| other.key != key);
            self.rows.meta.push(change);
        } else {
            let others = &mut self.rows.realm_meta;
            others.retain(|other| (other.realm, other.change.key) != (realm, key));
            others.push(RealmMetaChange { realm, change });
        }
        true
    }

    /// What realms beside the main one changed of their own, not taken into a batch yet.
    #[cfg(test)]
    pub(crate) fn pending_realm_meta(&self) -> &[RealmMetaChange] {
        &self.rows.realm_meta
    }

    /// What mods changed of what they keep, to ride the tick's batch with what the same events
    /// did to blocks and items. Dropped while halted: nothing of the tick is saved then.
    pub(crate) fn record_mod_data(&mut self, writes: impl IntoIterator<Item = ModWrite>) {
        if self.halted {
            return;
        }
        for write in writes {
            let kept = (write.pack, write.space, write.key);
            self.rows.mod_data.insert(kept, write.value);
        }
    }

    /// The item operations not sent yet (tests).
    #[cfg(test)]
    pub(crate) fn pending_item_ops(&self) -> Vec<ItemOp> {
        self.players.pending_items()
    }

    /// The list of `chunk` not sent yet, if one was recorded (tests).
    #[cfg(test)]
    pub(crate) fn pending_owed(&self, chunk: RealmChunk) -> Option<&[OwedGive]> {
        self.rows.owed.get(&chunk).map(Vec::as_slice)
    }

    /// The player saves not sent yet (tests).
    #[cfg(test)]
    pub(crate) fn pending_player_saves(&self) -> Vec<PlayerSave> {
        self.players.pending_saves()
    }

    /// The tick's surface rows (`ServerSurface::take_writes`, ADR 0046): they ride the
    /// tick's batch after its sky rows, one per chunk column (a later one replaces an earlier
    /// one not sent yet). Nothing while halted.
    pub fn record_surface(&mut self, writes: impl IntoIterator<Item = SurfaceWrite>) {
        if self.halted {
            return;
        }
        for write in writes {
            self.surface_unconfirmed.recorded(write.column());
            self.rows.surface.insert(write.column(), write);
        }
    }
}

#[cfg(test)]
impl<S: Deref<Target = ChunkSaves>> SavesOf<S> {
    /// What blocks keep, set or gone, not sent yet.
    pub(crate) fn pending_data(&self) -> BTreeMap<(ChunkPos, LocalPos), Option<Vec<u8>>> {
        self.cells(&self.rows.data)
    }

    /// What blocks are at, set or gone, not sent yet.
    pub(crate) fn pending_work(&self) -> BTreeMap<(ChunkPos, LocalPos), Option<WorkRecord>> {
        self.cells(&self.rows.work)
    }

    /// The fluids blocks hold, set or gone, not sent yet.
    pub(crate) fn pending_fluids(&self) -> BTreeMap<(ChunkPos, LocalPos), Option<FluidRecord>> {
        self.cells(&self.rows.fluids)
    }

    fn cells<T: Clone>(
        &self,
        rows: &BTreeMap<(RealmChunk, LocalPos), T>,
    ) -> BTreeMap<(ChunkPos, LocalPos), T> {
        (rows.iter())
            .filter(|((chunk, _), _)| chunk.realm == self.realm)
            .map(|((chunk, local), row)| ((chunk.pos, *local), row.clone()))
            .collect()
    }
}

impl<S: DerefMut<Target = ChunkSaves>> SavesOf<S> {
    /// `item`, which lies in the chunk `pos`, is at `place` at the end of the tick (ADR 0091): it
    /// rides the tick's batch after the operations, and keeps the chunk unconfirmed as they do.
    /// Nothing while halted.
    pub(crate) fn record_lying(&mut self, pos: ChunkPos, item: ItemId, place: LyingPlace) {
        let chunk = self.chunk(pos);
        if self.halted {
            return;
        }
        self.confirmations.recorded(chunk);
        self.rows.lying.insert(item, (chunk, place));
    }

    /// All that the blocks gone from the chunk `pos` are to leave there still is `list` (ADR 0092): it rides the
    /// tick's batch with their change, or with the stacks made of it. Nothing while halted.
    pub(crate) fn record_owed(&mut self, pos: ChunkPos, list: Vec<OwedGive>) {
        let chunk = self.chunk(pos);
        if !self.halted {
            self.rows.owed.insert(chunk, list);
        }
    }

    /// The block of `local` in the chunk `pos` keeps `data` at the end of the tick: it rides the
    /// tick's batch and keeps the chunk unconfirmed. A chunk never saved gets its checkpoint in
    /// that batch: a load reads no data of a chunk it generates. Nothing while halted.
    pub(crate) fn record_data(&mut self, pos: ChunkPos, local: LocalPos, data: Option<Vec<u8>>) {
        let chunk = self.chunk(pos);
        if self.halted {
            return;
        }
        self.confirmations.recorded(chunk);
        if !self.on_disk.contains(&chunk) {
            self.due.insert(chunk);
        }
        self.rows.data.insert((chunk, local), data);
    }

    /// The block of `local` in the chunk `pos` is at `work` at the end of the tick, as
    /// [`Self::record_data`]: with the item operations of the same work.
    pub(crate) fn record_work(&mut self, pos: ChunkPos, local: LocalPos, work: Option<WorkRecord>) {
        let chunk = self.chunk(pos);
        if self.halted {
            return;
        }
        self.confirmations.recorded(chunk);
        if !self.on_disk.contains(&chunk) {
            self.due.insert(chunk);
        }
        self.rows.work.insert((chunk, local), work);
    }

    /// The block of `local` in the chunk `pos` holds `held` at the end of the tick, as
    /// [`Self::record_data`].
    pub(crate) fn record_fluid(
        &mut self,
        pos: ChunkPos,
        local: LocalPos,
        held: Option<FluidRecord>,
    ) {
        let chunk = self.chunk(pos);
        if self.halted {
            return;
        }
        self.confirmations.recorded(chunk);
        if !self.on_disk.contains(&chunk) {
            self.due.insert(chunk);
        }
        self.rows.fluids.insert((chunk, local), held);
    }

    /// As [`Self::record_lying`] for a chunk that has just left the loaded world: it is not
    /// loaded again before that is confirmed.
    pub(crate) fn record_lying_left(&mut self, pos: ChunkPos, item: ItemId, place: LyingPlace) {
        if self.halted {
            return;
        }
        self.record_lying(pos, item, place);
        let chunk = self.chunk(pos);
        self.leaving.insert(chunk);
    }

    /// What time changed of the chunk `pos` before it came, at tick `now`: journaled as
    /// edits are, or the chunk saved whole when they are as many as make its checkpoint due, whose
    /// bytes hold them: a field that comes back is one blob, not a row for each of its cells.
    /// Nothing while halted: what is on disk says as much, and the chunk may leave.
    pub(crate) fn record_arrival(
        &mut self,
        pos: ChunkPos,
        edits: &[EditRecord],
        checkpoint_edits: usize,
        now: Tick,
    ) {
        let chunk = self.chunk(pos);
        if self.halted {
            return;
        }
        let rows = self.journal.rows(chunk).saturating_add(edits.len());
        if rows < checkpoint_edits && self.on_disk.contains(&chunk) {
            self.record(edits.iter().copied(), checkpoint_edits, now);
        } else if !edits.is_empty() {
            self.now = now;
            self.confirmations.recorded(chunk);
            self.due.insert(chunk);
        }
    }

    /// The tick's rows of cells that change with time (`TimedUpdates::take_writes`): they ride the
    /// tick's batch, each time in them read from the world's clock no later than its own, and keep
    /// their chunk unconfirmed as a journal row does. Nothing while halted.
    pub(crate) fn record_timed(&mut self, rows: TimedRows) {
        if self.halted {
            return;
        }
        for ((pos, local), record) in rows {
            let chunk = self.chunk(pos);
            self.confirmations.recorded(chunk);
            self.rows.timed.insert((chunk, local), record);
        }
    }

    /// The chunk `pos`, with such cells, left the loaded world at the tick `at` of the world's clock,
    /// or is back in it (`None`). It is not loaded again before that is confirmed. Nothing while
    /// halted.
    pub(crate) fn record_release(&mut self, pos: ChunkPos, at: Option<u64>) {
        let chunk = self.chunk(pos);
        if self.halted {
            return;
        }
        self.confirmations.recorded(chunk);
        self.rows.released.insert(chunk, at);
        if at.is_some() {
            self.leaving.insert(chunk);
        }
    }

    /// The tick's changes of stored sky rows (`ServerSky::take_rows`), after its edits: they
    /// ride the tick's batch, after its checkpoints, and keep their chunk unconfirmed (never
    /// unloaded) until that batch is confirmed, as a journal row does. Nothing while halted
    /// (edits are refused).
    pub fn record_sky(&mut self, rows: impl IntoIterator<Item = (ChunkPos, Option<SkyRow>)>) {
        if self.halted {
            return;
        }
        for (pos, row) in rows {
            let chunk = self.chunk(pos);
            self.confirmations.recorded(chunk);
            self.rows.sky.insert(chunk, row);
        }
    }

    /// Journals `edits`, in order, at tick `now`. The first edit of a chunk with nothing on
    /// disk, or the edit that brings its journal to `checkpoint_edits` rows, makes its
    /// checkpoint due this tick: a chunk's journal stays bounded whatever the edits and the
    /// sessions.
    pub fn record(
        &mut self,
        edits: impl IntoIterator<Item = EditRecord>,
        checkpoint_edits: usize,
        now: Tick,
    ) {
        self.now = now;
        // The chunk of the edits being read and the rows it comes to: a tick changes many cells of
        // a chunk one after the other, and what is kept of a chunk is written once for them all.
        let mut run: Option<(RealmChunk, usize)> = None;
        for EditRecord {
            pos,
            revision,
            block,
            second,
            fluid,
        } in edits
        {
            let (chunk, local) = pos.split();
            let chunk = self.chunk(chunk);
            let Some(key) = chunk.key() else {
                // Never: an accepted edit is always in the world (`check_and_apply`). Applied
                // and not journaled, it lives in memory only: halt, so its chunk (modified)
                // is never unloaded behind older bytes, as for an unjournaled edit.
                error!(?pos, "an applied edit is outside the saved world");
                self.halt("an applied edit is outside the saved world");
                continue;
            };
            run = match run {
                Some((same, rows)) if same == chunk => Some((same, rows.saturating_add(1))),
                ended => {
                    if let Some((ended, rows)) = ended {
                        self.journaled(ended, rows, checkpoint_edits, now);
                    }
                    Some((chunk, self.journal.rows(chunk).saturating_add(1)))
                }
            };
            self.rows.edits.push(JournalEdit {
                chunk: key,
                revision,
                local,
                block,
                second,
                fluid,
            });
        }
        if let Some((ended, rows)) = run {
            self.journaled(ended, rows, checkpoint_edits, now);
        }
    }

    /// The journal of `chunk` is `rows` long after edits of the tick `now`: its checkpoint is due
    /// when it has nothing on disk or that many rows.
    fn journaled(&mut self, chunk: RealmChunk, rows: usize, checkpoint_edits: usize, now: Tick) {
        self.journal.set_rows(chunk, Some(rows));
        self.journal.mark_dirty(chunk, now);
        self.confirmations.recorded(chunk);
        if !self.on_disk.contains(&chunk) || rows >= checkpoint_edits {
            self.due.insert(chunk);
        }
    }
}

/// The chunk a creature is in, and those its row was in.
pub(super) fn creature_chunks(write: &CreatureWrite) -> impl Iterator<Item = RealmChunk> + use<> {
    let now = write.now.as_ref().map(|(chunk, _)| *chunk);
    let from = write.from.clone();
    from.into_iter().chain(now).map(RealmChunk::from)
}

/// The chunks whose stacks `op` changes: those of its containers, and those where they lie.
pub(super) fn item_chunks(op: &ItemOp) -> impl Iterator<Item = RealmChunk> + use<> {
    op.owners().into_iter().filter_map(|owner| match owner {
        ItemOwner::Block(realm, cell) => Some(RealmChunk {
            realm,
            pos: cell.chunk(),
        }),
        ItemOwner::Lying(realm, pos) => Some(RealmChunk { realm, pos }),
        ItemOwner::Player(_)
        | ItemOwner::Item(_)
        | ItemOwner::Aside(..)
        | ItemOwner::Waiting(_) => None,
    })
}
