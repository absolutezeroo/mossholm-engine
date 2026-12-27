//! Items in the world database (ADR 0024): the stacks each owner holds and what a tick
//! did to them ([`ItemOp`], `item/batch.rs`). Values read back are untrusted: the decoder is at
//! least as strict as its columns' `CHECK`s and answers [`DbError::Corrupt`] otherwise. Writes
//! are in the tick batch (`database/items.rs`); a player's stacks come with its load
//! (`writer/load/player.rs`), a container's and those lying in a chunk (`item/lying.rs`) by loads of
//! their own.

mod batch;
mod load;
mod lying;
mod owed;

use std::num::{NonZeroU8, NonZeroU16};

use game_protocol::{ItemId, PlayerId};
use game_voxel::registry::{MAX_BLOCK_NAME_LEN, is_valid_name};
use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos, WORLD_HALF_EXTENT, WORLD_MIN_Y};

use crate::{ChunkKey, DbError};

pub use batch::ItemOp;
pub(crate) use load::stacks_of;
pub use lying::{LyingPlace, LyingWrite, StoredLying};
pub(crate) use lying::{LyingRow, place_from_db, place_to_db};
pub(crate) use owed::OwedRow;
pub use owed::{OwedChunk, OwedGive, OwedWhat};

/// The most stacks one player may hold: a bound on what a load allocates from an untrusted file,
/// 1024 of an inventory, far above any, 81 of the largest grid (ADR 0092) and 32 worn.
pub const MAX_PLAYER_STACKS: usize = 1024 + 81 + 32;

/// The most stacks one container may hold, as a screen shows at most that many slots.
pub const MAX_CONTAINER_STACKS: usize = 256;

/// The most stacks that may lie in one chunk.
pub const MAX_LYING_STACKS: usize = 4096;

/// The most stacks held inside the stacks of one player or container, all together: the same bound
/// for a file that is not to be believed.
pub const MAX_INNER_STACKS: usize = 4096;

/// The most bytes of data one stack carries (`item.data`); the server's own limit is lower.
pub const MAX_STACK_DATA_LEN: usize = 64 * 1024;

/// The longest item type name, as a block's (`item.type_name`).
pub const MAX_ITEM_NAME_LEN: usize = MAX_BLOCK_NAME_LEN;

/// Who holds a stack. Its number in the database (`item.owner_kind`) is append only, and a new
/// one comes with a migration.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum ItemOwner {
    Player(PlayerId),
    /// The container in that cell of the world (ADR 0088).
    Block(BlockPos),
    /// The stack that holds it, a disk or a bag (`docs/specs/mod-data.md`). A holder is held by a
    /// player, a container or a chunk, never by another.
    Item(ItemId),
    /// Nobody: it lies in that chunk of the world (ADR 0091), where [`LyingPlace`] says.
    Lying(ChunkPos),
    /// A player, in the set of slots of that number they have aside (ADR 0099, [`crate::StoredAside`]).
    Aside(PlayerId, NonZeroU8),
}

/// The `owner_kind` of [`ItemOwner::Lying`].
pub(crate) const LYING: i64 = 3;

/// The `owner_kind` and `owner_id` of the set of slots `number` that `player` has aside.
pub(crate) fn aside_columns(player: PlayerId, number: NonZeroU8) -> (i64, i64) {
    let set = (i64::from(player.get()) << 8) | i64::from(number.get());
    (4, set)
}

impl ItemOwner {
    /// Its `owner_kind` and `owner_id` columns.
    pub(crate) fn columns(self) -> (i64, i64) {
        match self {
            Self::Player(player) => (0, i64::from(player.get())),
            Self::Block(cell) => (1, cell_id(cell)),
            // An id past the column's is refused by it: no owner is numbered 0.
            Self::Item(item) => (2, i64::try_from(item.get()).unwrap_or(0)),
            // Nor a chunk outside the world, which has no key.
            Self::Lying(chunk) => (LYING, ChunkKey::of(chunk).map_or(0, ChunkKey::get)),
            Self::Aside(player, number) => aside_columns(player, number),
        }
    }
}

/// The `owner_id` of the container in `cell`, a cell of the world: its chunk (11 bits of `x`, 11
/// of `z`, 5 of `y`, each counted from the world's edge), then its place in the chunk (15 bits),
/// plus one. A chunk's containers are one range of the `(owner_kind, owner_id, slot)` index.
pub(crate) fn cell_id(cell: BlockPos) -> i64 {
    let (chunk, local) = cell.split();
    let half = WORLD_HALF_EXTENT / CHUNK_SIZE;
    let x = i64::from(chunk.x.saturating_add(half));
    let z = i64::from(chunk.z.saturating_add(half));
    let y = i64::from(chunk.y.saturating_sub(WORLD_MIN_Y / CHUNK_SIZE));
    let local = i64::try_from(local.index()).unwrap_or_default();
    1 + ((x << 31) | (z << 20) | (y << 15) | local)
}

/// One place for a stack. An owner holds at most one stack in each.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ItemSlot {
    pub owner: ItemOwner,
    pub slot: u16,
}

/// A stack as the server holds it: what a statement expects to find.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Stack {
    pub item: ItemId,
    pub at: ItemSlot,
    pub quantity: NonZeroU16,
}

/// A stack as the database holds it. Its type by name: the server finds the type among its own,
/// and keeps the name of one it no longer has.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredStack {
    pub item: ItemId,
    pub name: String,
    pub quantity: NonZeroU16,
    pub slot: u16,
    /// Uses taken from a tool that wears, 0 for the rest.
    pub wear: u16,
    /// What mods keep on it, as the server wrote it; `None` for a plain stack.
    pub data: Option<Box<[u8]>>,
    /// The stacks it holds, `slot` being their place in it.
    pub inside: Vec<StoredStack>,
}

/// The columns of a stack, as every load selects them.
pub(crate) type StackRow = (i64, Option<String>, i64, i64, i64, bool, Option<Vec<u8>>);

impl StoredStack {
    /// A stack read from `table`'s `item_id`, `type_name` (`None` once longer than
    /// [`MAX_ITEM_NAME_LEN`]), `quantity`, `slot`, `wear`, whether it has data, and its data
    /// (`None` once longer than [`MAX_STACK_DATA_LEN`]). What it holds is read after it.
    pub(crate) fn from_db(
        table: &'static str,
        (item, name, quantity, slot, wear, has_data, data): StackRow,
    ) -> Result<Self, DbError> {
        let item = item_id_from_db(table, item)?;
        let corrupt = |what: &str| DbError::corrupt(table, format!("item {}: {what}", item.get()));
        let name = name
            .filter(|name| name.len() <= MAX_ITEM_NAME_LEN && is_valid_name(name))
            .ok_or_else(|| corrupt("not a type name"))?;
        let quantity = u16::try_from(quantity)
            .ok()
            .and_then(NonZeroU16::new)
            .ok_or_else(|| corrupt("not a quantity"))?;
        let slot = u16::try_from(slot).map_err(|_| corrupt("not a slot"))?;
        let wear = u16::try_from(wear).map_err(|_| corrupt("not a wear"))?;
        if has_data != data.is_some() {
            return Err(corrupt("more data than a stack carries"));
        }
        Ok(Self {
            item,
            name,
            quantity,
            slot,
            wear,
            data: data.map(Vec::into_boxed_slice),
            inside: Vec::new(),
        })
    }
}

/// An item id read from `table`.
pub(crate) fn item_id_from_db(table: &'static str, raw: i64) -> Result<ItemId, DbError> {
    u64::try_from(raw)
        .ok()
        .and_then(ItemId::new)
        .ok_or_else(|| DbError::corrupt(table, format!("item id {raw}")))
}
