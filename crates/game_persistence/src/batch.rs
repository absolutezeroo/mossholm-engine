//! [`TickBatch`]: what one server tick saves, committed in one `BEGIN IMMEDIATE` transaction
//! (ADR 0024's ordered stream; ADR 0006 amendments "chunk persistence design" and "player
//! persistence design"): its new players, their joins, its chunk edits and checkpoints, its
//! stored sky columns and surfaces, what time makes of its cells, what was done to items, what
//! mods noted, its player saves, then its permission changes, each with its audit row. After a crash the database
//! holds every
//! tick up to some tick, whole, and none after it, so a player is never saved in a world state that
//! was not saved. The rows themselves are chunk types (`chunk/batch.rs`) and player types
//! (`player/batch.rs`).

use crate::chunk::{
    CellWrite, Checkpoint, FluidWrite, JournalEdit, SkyWrite, SurfaceWrite, TimedRelease,
    TimedWrite, WorkWrite,
};
use crate::creature::{CreatureWrite, LandGiven, LandLack};
use crate::item::{ItemOp, LyingWrite, OwedChunk};
use crate::meta::{MetaChange, RealmMetaChange};
use crate::mod_data::ModWrite;
use crate::permission::PermissionChange;
use crate::player::{
    CooldownSave, GaugeSave, ModeSave, NewPlayer, PlayerJoin, PlayerSave, StatusSave, WaySave,
};

/// What a tick saves, in the order it is written: new players first (anything citing a
/// player comes after its row), then joins, the block edits in the order the server applied
/// them, the checkpoints chosen for the tick (each holding the chunk's bytes at the end of the
/// tick, every edit of the tick included), the stored sky columns, the stored surfaces, the
/// records of the cells time changes, the item operations in the order the server applied them, where
/// those that lie in the world are, what blocks are to leave still, the creatures and the land given its own,
/// the player saves, their gauges, their statuses, their cooldowns, their modes, the permission changes, what the world keeps beside
/// its clock, then the clock.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TickBatch {
    pub new_players: Vec<NewPlayer>,
    pub joins: Vec<PlayerJoin>,
    pub edits: Vec<JournalEdit>,
    pub checkpoints: Vec<Checkpoint>,
    /// The chunks whose stored sky columns change (ADR 0042), at most one write per
    /// chunk, written after the checkpoints.
    pub sky: Vec<SkyWrite>,
    /// The chunk columns whose stored surface changes (ADR 0046), at most one write
    /// per chunk column, written after the sky columns.
    pub surface: Vec<SurfaceWrite>,
    /// The cells whose process begins, changes speed or is gone (ADR 0053), at most one write per
    /// cell, written after the surfaces.
    pub timed: Vec<TimedWrite>,
    /// The chunks with such cells that left the loaded world or came back to it, at most one write
    /// per chunk.
    pub released: Vec<TimedRelease>,
    /// What mods keep on blocks, set or gone, at most one write per cell.
    pub data: Vec<CellWrite>,
    /// What the blocks that work alone are at (ADR 0092), set or gone, at most one write per cell, with
    /// the item operations of the same work.
    pub work: Vec<WorkWrite>,
    /// The fluids blocks hold (ADR 0098), set or gone, at most one write per cell.
    pub fluids: Vec<FluidWrite>,
    /// What was done to items (ADR 0024), with the blocks of the same tick.
    pub items: Vec<ItemOp>,
    /// Where the stacks that lie in the world came to be (ADR 0091), each stack at most once, written
    /// after the operations.
    pub lying: Vec<LyingWrite>,
    /// The chunks where what blocks are to leave changed (ADR 0092), at most one write per chunk.
    pub owed: Vec<OwedChunk>,
    /// The creatures that came, moved or are no more (ADR 0096), each at most once.
    pub creatures: Vec<CreatureWrite>,
    /// The pieces of land that were given their creatures, in the transaction of those that came with them.
    pub land_given: Vec<LandGiven>,
    /// What is missing in the regions where some died or came back (ADR 0105), each region at most once for a file.
    pub land_lacks: Vec<LandLack>,
    pub player_saves: Vec<PlayerSave>,
    /// What players have of their gauges (ADR 0086), each player at most once.
    pub gauge_saves: Vec<GaugeSave>,
    /// The statuses players have (ADR 0086), each player at most once.
    pub status_saves: Vec<StatusSave>,
    /// What players wait for before they use items again, each player at most once.
    pub cooldown_saves: Vec<CooldownSave>,
    /// The modes players are in and the sets of slots they have aside (ADR 0099), each player at most once.
    pub mode_saves: Vec<ModeSave>,
    /// The places players go back to (ADR 0109), each player at most once.
    pub way_saves: Vec<WaySave>,
    /// Changes of players' roles and grants, in the order the server made them,
    /// each with its audit row.
    pub permissions: Vec<PermissionChange>,
    /// What the world keeps beside its clock and counts from it: the day's anchor (ADR 0080). Each
    /// key once, and only those a tick writes. In the clock's own transaction, so a crash takes both
    /// back together.
    pub meta: Vec<MetaChange>,
    /// The same of the realms beside the main one (ADR 0109): each key once for a realm.
    pub realm_meta: Vec<RealmMetaChange>,
    /// What mods' scripts changed of what they keep (ADR 0050), each key once: in the
    /// transaction of the blocks and items the same events made.
    pub mod_data: Vec<ModWrite>,
    /// The world's clock at the end of the tick, in game ticks (ADR 0052): no time the
    /// batch stores is later. It never goes back from one batch to the next.
    pub clock: Option<u64>,
}

impl TickBatch {
    /// Nothing to save: committing it writes nothing. Without `..`: a kind of row left out here would be
    /// lost in a tick that has no other.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let Self {
            new_players,
            joins,
            edits,
            checkpoints,
            sky,
            surface,
            timed,
            released,
            data,
            work,
            fluids,
            items,
            lying,
            owed,
            creatures,
            land_given,
            land_lacks,
            player_saves,
            gauge_saves,
            status_saves,
            cooldown_saves,
            mode_saves,
            way_saves,
            permissions,
            meta,
            realm_meta,
            mod_data,
            clock,
        } = self;
        new_players.is_empty()
            && joins.is_empty()
            && edits.is_empty()
            && checkpoints.is_empty()
            && sky.is_empty()
            && surface.is_empty()
            && timed.is_empty()
            && released.is_empty()
            && data.is_empty()
            && work.is_empty()
            && fluids.is_empty()
            && items.is_empty()
            && lying.is_empty()
            && owed.is_empty()
            && creatures.is_empty()
            && land_given.is_empty()
            && land_lacks.is_empty()
            && player_saves.is_empty()
            && gauge_saves.is_empty()
            && status_saves.is_empty()
            && cooldown_saves.is_empty()
            && mode_saves.is_empty()
            && way_saves.is_empty()
            && permissions.is_empty()
            && meta.is_empty()
            && realm_meta.is_empty()
            && mod_data.is_empty()
            && clock.is_none()
    }
}
