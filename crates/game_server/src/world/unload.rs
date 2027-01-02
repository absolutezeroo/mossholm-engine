//! Unloading (ADR 0014): a loaded chunk that no player has wanted for
//! `chunk_unload_delay_ticks` is dropped from memory once everything about it is on disk (or,
//! never saved and never modified, once the generator, pure and seeded, can give it back
//! identical): a player coming back gets it from the world database or the generator.
//! A chunk is wanted while it is in the retained cylinder (`Interest::retained`, with
//! hysteresis) of a client's stream, so a chunk a client holds or waits for is never dropped;
//! the spawn area is pinned.
//!
//! A sweep looks at a bounded number of loaded chunks per tick, resuming where it stopped. A
//! chunk goes once seen unwanted on visits at least the delay apart; a player passing by
//! between two visits may go unnoticed, which at worst regenerates an unmodified chunk.
//!
//! Modified chunks are tracked here, not read from revisions: an edit marks its chunk before
//! anything else, so no failure further on can let it be unloaded before its edits are saved.
//!
//! An idle chunk waits for its saves (`ChunkSaves`): one whose last
//! save the writer has not confirmed stays loaded; a modified one also needs a checkpoint
//! (`ChunkSaves::is_on_disk`), so it stays loaded for good without a world database (nothing
//! saves edits) or once the saves halted; an explored one waits for its first save (the
//! checkpoint scheduler serves it first, within `max_unload_waits`). A later sweep unloads
//! it, and it leaves the modified set: the caps below count modified chunks **in memory**.
//!
//! Their number is capped twice (rules of `crate::edit`): each connection may modify at most
//! `max_modified_chunks_per_client` new chunks (fairness: one client cannot use up the room
//! of the others), and the server holds at most `max_modified_chunks` (the hard memory bound;
//! reaching it is an operator alert, logged once). The quota lives on the connection
//! (`EditLimiter`): a reconnecting player starts a fresh quota, its chunks stay counted
//! against the global cap. Fairness is per connection, not per person: simultaneous or
//! successive connections of one player (4 at the defaults) can fill the global cap, never
//! exceed it.
// ponytail: the quota counts every first edit of a chunk by a connection, also of chunks
// unloaded since, so a long session that builds in many places reaches it. The crash tests
// (S4b-9) now back the saves: both caps can be raised and the quota can follow the player's
// resident chunks (`PlayerId`) rather than the connection, as `docs/ROADMAP.md` schedules.

use crate::realm::{InRealm, MainMut, MainState as _, RealmBlocks, RealmChunk, Realms};
use game_persistence::RealmId;
use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::query::QueryData;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_protocol::PlayerId;
use game_sim::{TICK_HZ, Tick};
use game_voxel::ChunkPos;

use super::{
    ChunkGeneration, ChunkMessages, ChunkSaves, RealmSaves, Retained, StaleChunks, WorldLimits,
    ticks_since,
};
use crate::round_robin::round_robin;
use crate::streaming::{ChunkHolders, ChunkStream};

/// Default ticks a chunk nobody wants stays loaded before it may unload (once everything about
/// it is on disk): 30 s (Luanti: 29 s), so a player turning back finds it without a load or a
/// regeneration. Server setting `chunk_unload_delay_ticks`.
pub const DEFAULT_UNLOAD_DELAY_TICKS: u32 = 30 * TICK_HZ;
/// Code ceiling of `chunk_unload_delay_ticks`: one hour.
pub const MAX_UNLOAD_DELAY_TICKS: u32 = 3600 * TICK_HZ;
/// Loaded chunks the sweep looks at per tick: bounded work (each that no client
/// holds against every stream).
const SWEEP_PER_TICK: usize = 1024;
/// Default modified chunks in memory (a modified chunk unloads only once its edits are on
/// disk): at most 128 KiB each (storage and encoded bytes of a `Direct` chunk), so 512 MiB at
/// worst, usually far less. Server setting `max_modified_chunks`.
pub const DEFAULT_MAX_MODIFIED_CHUNKS: usize = 4096;
/// Code ceiling of `max_modified_chunks` (2 GiB at worst).
pub const MAX_MODIFIED_CHUNKS: usize = 16_384;
/// Default new chunks one connection may modify: a quarter of the default global cap, so at
/// least four clients get their full quota. Server setting `max_modified_chunks_per_client`,
/// at most `max_modified_chunks`.
pub const DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT: usize = 1024;

/// The two caps on modified chunks, clamped (`WorldLimits::modified_caps`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ModifiedCaps {
    /// Modified chunks the server holds at most: the memory bound.
    pub global: usize,
    /// New chunks one connection may modify (first edit of a chunk), at most.
    pub per_client: usize,
}

/// Which loaded chunks may be unloaded, and since when nobody wants them.
#[derive(Component, Default, Debug)]
pub struct ChunkResidency {
    /// Never unloaded: the spawn area.
    pinned: BTreeSet<ChunkPos>,
    /// Edited since loaded, with the player who edited it first (whose quota counts it):
    /// unloaded only once the edits are on disk, and then removed. At most
    /// [`ModifiedCaps::global`].
    modified: BTreeMap<ChunkPos, Option<PlayerId>>,
    /// Each player's modified chunks in memory, those it edited first (the
    /// quota `max_modified_chunks_per_client` is the player's, released as they unload).
    modified_by: BTreeMap<PlayerId, usize>,
    /// The modified chunks a flowing fluid (ADR 0047) was the first to change: their own quota.
    flowed: BTreeSet<ChunkPos>,
    /// Players already warned of their used-up quota (one `warn` per player and run).
    warned_quota: BTreeSet<PlayerId>,
    /// Whether the global cap was reached (logged once: an operator alert).
    warned_full: bool,
    /// Loaded chunks seen unwanted (modified or not), with the tick they were first seen so.
    idle_since: BTreeMap<ChunkPos, Tick>,
    /// The last chunk the sweep looked at.
    cursor: Option<ChunkPos>,
    /// Chunks unloaded since startup.
    pub unloaded: u64,
}

impl ChunkResidency {
    /// `pinned` chunks are never unloaded.
    pub fn pinned(pinned: BTreeSet<ChunkPos>) -> Self {
        Self {
            pinned,
            ..Self::default()
        }
    }

    /// Whether `pos` is pinned (in the spawn area): never unloaded.
    pub fn is_pinned(&self, pos: ChunkPos) -> bool {
        self.pinned.contains(&pos)
    }

    /// The pinned chunks (for [`Retained`]).
    pub(super) fn pinned_chunks(&self) -> &BTreeSet<ChunkPos> {
        &self.pinned
    }

    /// Records an edit of chunk `pos` by no player in particular (tests, tools): see
    /// [`mark_modified_by`](Self::mark_modified_by).
    pub fn mark_modified(&mut self, pos: ChunkPos) -> bool {
        self.mark_modified_by(pos, None)
    }

    /// Records an edit of chunk `pos` by `player`: from now on it is unloaded only once its
    /// edits are on disk. Returns whether it was not modified before; then it counts in
    /// `player`'s quota until it unloads.
    pub fn mark_modified_by(&mut self, pos: ChunkPos, player: Option<PlayerId>) -> bool {
        if self.modified.contains_key(&pos) {
            return false;
        }
        self.modified.insert(pos, player);
        if let Some(player) = player {
            let count = self.modified_by.entry(player).or_default();
            *count = count.saturating_add(1);
        }
        true
    }

    /// As [`mark_modified_by`](Self::mark_modified_by), for a change a fluid made by flowing:
    /// no player's, it counts in the flows' own quota.
    pub(crate) fn mark_modified_by_flow(&mut self, pos: ChunkPos) {
        if self.mark_modified_by(pos, None) {
            self.flowed.insert(pos);
        }
    }

    /// Whether a flow may change chunk `pos`: one already modified, or a new one while all the
    /// flows together hold less than one client's quota, and the server less than its own cap.
    /// A flow is no player's, so without this a player opening a sea would use up through it
    /// the room kept for the others.
    pub(crate) fn admits_flow(&self, pos: ChunkPos, caps: ModifiedCaps) -> bool {
        self.admits_flows([pos], caps)
    }

    /// As [`Self::admits_flow`], for one change of all these chunks, each named once: it takes
    /// its room whole or not at all.
    pub(crate) fn admits_flows(
        &self,
        chunks: impl IntoIterator<Item = ChunkPos>,
        caps: ModifiedCaps,
    ) -> bool {
        let new = chunks
            .into_iter()
            .filter(|&chunk| !self.is_modified(chunk))
            .count();
        new == 0
            || (self.flowed.len().saturating_add(new) <= caps.per_client
                && self.modified.len().saturating_add(new) <= caps.global)
    }

    /// Whether `pos` was edited since it was loaded: it unloads only once its edits are on
    /// disk.
    pub fn is_modified(&self, pos: ChunkPos) -> bool {
        self.modified.contains_key(&pos)
    }

    /// `player`'s modified chunks in memory (those it edited first): what
    /// [`ModifiedCaps::per_client`] bounds. Keyed on the player, never the connection, so a
    /// reconnection loop frees nothing (INV-20); unloading a saved chunk does.
    pub fn modified_by(&self, player: PlayerId) -> usize {
        self.modified_by.get(&player).copied().unwrap_or(0)
    }

    /// Records that `player` was refused for its quota. `true` the first time only (the
    /// caller logs it).
    pub(crate) fn warn_quota_once(&mut self, player: PlayerId) -> bool {
        self.warned_quota.insert(player)
    }

    /// Whether `player` was refused for its quota at least once.
    pub fn warned_quota(&self, player: PlayerId) -> bool {
        self.warned_quota.contains(&player)
    }

    /// Modified chunks in memory: what [`ModifiedCaps::global`] bounds.
    pub fn modified_len(&self) -> usize {
        self.modified.len()
    }

    /// Whether the global cap was reached at least once.
    pub fn warned_full(&self) -> bool {
        self.warned_full
    }

    /// Records that the global cap was reached. Returns `true` the first time only (the
    /// caller logs the alert), until [`rearm_full_alert`](Self::rearm_full_alert).
    pub(crate) fn alert_full(&mut self) -> bool {
        !std::mem::replace(&mut self.warned_full, true)
    }

    /// Modified chunks unload once saved, so the global cap can be reached
    /// again: back under `global`, the next time alerts again.
    pub(crate) fn rearm_full_alert(&mut self, global: usize) {
        if self.modified.len() < global {
            self.warned_full = false;
        }
    }
}

/// The loaded chunks of the main realm, for a system that changes them: their blocks, the messages a client is given
/// them with, and which are modified.
#[derive(SystemParam)]
pub(crate) struct LoadedChunks<'w, 's> {
    pub world: MainMut<'w, 's, RealmBlocks>,
    pub messages: MainMut<'w, 's, ChunkMessages>,
    pub residency: MainMut<'w, 's, ChunkResidency>,
}

/// As [`LoadedChunks`], of any realm.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct RealmChunks {
    pub world: &'static mut RealmBlocks,
    pub messages: &'static mut ChunkMessages,
    pub residency: &'static mut ChunkResidency,
}

pub(super) fn plugin(app: &mut App) {
    app.init_main::<ChunkResidency>()
        .init_main::<ChunkHolders>()
        .add_systems(
            Update,
            unload_idle_chunks
                .in_set(crate::schedule::ServerSet::Unload)
                .run_if(crate::schedule::running),
        );
}

/// Whether the idle chunk `pos` (nobody has wanted it for the delay) may be unloaded now:
/// everything about it is on disk. Never before: a later load would read older bytes (mined
/// blocks back), lose its edits, or a newer generator would change an explored chunk. An
/// explored chunk not saved yet is handed to the checkpoint scheduler
/// ([`ChunkSaves::wants_unload`], which releases it past `max_waits`).
pub(crate) fn may_unload(
    saves: &mut RealmSaves<'_>,
    pos: ChunkPos,
    modified: bool,
    max_waits: usize,
) -> bool {
    if saves.is_unconfirmed(pos) {
        return false;
    }
    if modified {
        // Its edits are on disk only with a checkpoint (the first edit makes one due):
        // without a world database nothing saves them, it stays. Once the saves halted it
        // stays too: an edit that could not be journaled (the halt's cause) is in memory only,
        // and its chunk is not marked unconfirmed.
        return !saves.halted() && saves.is_on_disk(pos);
    }
    !saves.wants_unload(pos, max_waits)
}

/// What a realm keeps of its loaded chunks, and is rid of with one that unloads.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct UnloadedLand {
    chunks: RealmChunks,
    holders: &'static ChunkHolders,
    stale: &'static mut StaleChunks,
    updates: Option<&'static mut crate::mechanisms::BlockUpdates>,
    sky: Option<&'static mut super::ServerSky>,
    lying: Option<&'static mut crate::lying::Lying>,
    creatures: Option<&'static mut crate::creatures::Creatures>,
    data: Option<&'static mut super::BlockData>,
    work: Option<&'static mut super::BlockWork>,
    fluids: Option<&'static mut super::BlockFluids>,
}

/// What unloads the same way in every realm.
#[derive(SystemParam)]
pub(crate) struct UnloadsBy<'w> {
    tick: Res<'w, Tick>,
    limits: Res<'w, WorldLimits>,
    generation: Res<'w, ChunkGeneration>,
    clock: Option<Res<'w, super::WorldClock>>,
    kinds: Option<Res<'w, crate::creatures::Kinds>>,
}

/// Looks at the next [`SWEEP_PER_TICK`] loaded chunks of the realms, one realm after the other, beginning one
/// further each tick ([`sweep`]).
pub(crate) fn unload_idle_chunks(
    streams: Query<'_, '_, (&ChunkStream, &InRealm)>,
    mut realms: Realms<'_, '_, UnloadedLand>,
    by: UnloadsBy<'_>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut first: Local<'_, Option<RealmId>>,
) {
    let mut left = SWEEP_PER_TICK;
    let turns: Vec<RealmId> = realms.numbers_after(*first).collect();
    *first = turns.first().copied();
    for realm in turns {
        if let Some(land) = realms.get_mut(realm) {
            let shown = streams.iter().filter(|(_, shown)| shown.0 == realm);
            let streams = shown.map(|(stream, _)| stream);
            left = left.saturating_sub(sweep(land, streams, &by, (&mut saves, realm), left));
        }
    }
}

/// Looks at the next loaded chunks of `realm`, at most `most` (in `ChunkPos` order, wrapping
/// around), with the `streams` that show it: a wanted or pinned one is kept and its idle time forgotten; another is
/// unloaded once idle for the delay and everything about it is on disk (see the module
/// documentation). How many it looked at.
fn sweep<'a>(
    land: UnloadedLandItem<'_, '_>,
    streams: impl Iterator<Item = &'a ChunkStream>,
    by: &UnloadsBy<'_>,
    (saves, realm): (&mut ChunkSaves, RealmId),
    most: usize,
) -> usize {
    let UnloadedLandItem {
        chunks,
        holders,
        mut stale,
        mut updates,
        mut sky,
        mut lying,
        mut creatures,
        mut data,
        mut work,
        mut fluids,
    } = land;
    let RealmChunksItem {
        mut world,
        mut messages,
        mut residency,
    } = chunks;
    let UnloadsBy {
        tick,
        limits,
        generation,
        clock,
        kinds,
    } = by;
    let tick = **tick;
    let mut saves = saves.of_mut(realm);
    if let Some(sky) = sky.as_deref_mut() {
        sky.forget_idle_columns(|pos| generation.in_progress(RealmChunk::new(realm, pos)));
    }
    let batch: Vec<ChunkPos> = round_robin(&messages.0, residency.cursor)
        .take(most)
        .collect();
    let Some(&last) = batch.last() else {
        return 0;
    };
    let looked = batch.len();
    // One `&mut` for the whole sweep: `retained` borrows the pinned set while the loop
    // updates the other fields.
    let residency = &mut *residency;
    residency.cursor = Some(last);
    let retained = Retained::of(streams, &residency.pinned);
    let delay = limits.unload_delay_ticks();
    let mut unloaded = 0_u32;
    let mut freed = 0_usize;
    for pos in batch {
        // Held: in its holder's retained cylinder. The cylinders are tried only for the others.
        if holders.is_held(pos) || retained.wants(pos) {
            residency.idle_since.remove(&pos);
            saves.cancel_unload_wait(pos);
            continue;
        }
        let since = *residency.idle_since.entry(pos).or_insert(tick);
        if ticks_since(tick, since) >= delay {
            // Its idle time is kept: a later sweep unloads it once saved.
            let modified = residency.is_modified(pos);
            if !may_unload(&mut saves, pos, modified, limits.max_unload_waits()) {
                continue;
            }
            residency.idle_since.remove(&pos);
            freed += usize::from(modified);
            release(&mut residency.modified, &mut residency.modified_by, pos);
            residency.flowed.remove(&pos);
            world.remove_chunk(pos);
            messages.0.remove(&pos);
            stale.unloaded(pos);
            saves.forget(pos);
            if let Some(data) = data.as_deref_mut() {
                data.unloaded(pos);
            }
            if let Some(work) = work.as_deref_mut() {
                work.unloaded(pos);
            }
            if let Some(fluids) = fluids.as_deref_mut() {
                fluids.unloaded(pos);
            }
            // What it owed goes: its next load works it out again, with what time does of its cells
            // from now on.
            if let Some(updates) = updates.as_deref_mut()
                && updates.chunk_unloaded(pos)
                && let Some(clock) = clock
            {
                saves.record_release(pos, Some(clock.ticks()));
            }
            // Nobody is near: those that lie there stop, and so does their time.
            for lies in (lying.as_deref_mut()).map_or_else(Vec::new, |lying| lying.unload(pos)) {
                let now = clock.as_ref().map_or(0, |clock| clock.ticks());
                saves.record_lying_left(pos, lies.item, lies.place(now));
            }
            if let (Some(creatures), Some(kinds)) = (creatures.as_deref_mut(), kinds) {
                for write in creatures.unload(pos, kinds) {
                    saves.record_creature(write, |chunk| {
                        chunk.realm == realm && world.chunk(chunk.pos).is_some()
                    });
                }
            }
            if let Some(sky) = sky.as_deref_mut() {
                sky.unloaded(pos);
            }
            unloaded += 1;
        }
    }
    // A modified chunk gone frees a place under the cap: the breaks it refused are judged
    // again (ADR 0038).
    if freed > 0
        && let Some(updates) = updates.as_deref_mut()
    {
        updates.catch_up.release_held(freed);
    }
    if unloaded > 0 {
        residency.rearm_full_alert(limits.modified_caps().global);
        residency.unloaded = residency.unloaded.saturating_add(u64::from(unloaded));
        debug!(
            unloaded,
            loaded = messages.0.len(),
            total_unloaded = residency.unloaded,
            "idle chunks unloaded"
        );
    }
    looked
}

/// `pos` unloaded: no longer modified in memory, and out of its first editor's quota. On the
/// two fields only: the sweep holds the pinned set meanwhile.
fn release(
    modified: &mut BTreeMap<ChunkPos, Option<PlayerId>>,
    modified_by: &mut BTreeMap<PlayerId, usize>,
    pos: ChunkPos,
) {
    let Some(Some(player)) = modified.remove(&pos) else {
        return;
    };
    if let Some(count) = modified_by.get_mut(&player) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            modified_by.remove(&player);
        }
    }
}
