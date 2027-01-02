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
mod waiting;

use std::num::{NonZeroU8, NonZeroU16};

use game_protocol::{ItemId, PlayerId};
use game_voxel::registry::{MAX_BLOCK_NAME_LEN, is_valid_name};
use game_voxel::{BlockPos, ChunkPos, LocalPos};

use crate::chunk::{PACKED_BITS, packed, unpacked};
use crate::{ChunkKey, DbError, RealmId};

pub use batch::ItemOp;
pub(crate) use load::{stacks_from, stacks_of};
pub use lying::{LyingPlace, LyingWrite, StoredLying};
pub(crate) use lying::{LyingRow, place_from_db, place_to_db};
pub(crate) use owed::OwedRow;
pub use owed::{OwedChunk, OwedGive, OwedWhat};
pub use waiting::{EndingStep, WaitingStack};

/// The most stacks one player may hold: a bound on what a load allocates from an untrusted file,
/// 1024 of an inventory, far above any, 81 of the largest grid (ADR 0092) and 32 worn.
pub const MAX_PLAYER_STACKS: usize = 1024 + 81 + 32;

/// The most stacks one container may hold, as a screen shows at most that many slots.
pub const MAX_CONTAINER_STACKS: usize = 256;

/// The most stacks that may wait for one player: as many as their slots can be numbered.
pub const MAX_WAITING_STACKS: usize = 1 << 16;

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
    /// The container in that cell of that realm (ADR 0088).
    Block(RealmId, BlockPos),
    /// The stack that holds it, a disk or a bag (`docs/specs/mod-data.md`). A holder is held by a
    /// player, a container or a chunk, never by another.
    Item(ItemId),
    /// Nobody: it lies in that chunk of that realm (ADR 0091), where [`LyingPlace`] says.
    Lying(RealmId, ChunkPos),
    /// A player, in the set of slots of that number they have aside (ADR 0099, [`crate::StoredAside`]).
    Aside(PlayerId, NonZeroU8),
    /// Nobody yet: it waits for that player, who left it in a realm that ended (ADR 0109, [`crate::WaitingStack`]). The writer
    /// alone puts one there.
    Waiting(PlayerId),
}

/// The `owner_kind` of [`ItemOwner::Lying`].
pub(crate) const LYING: i64 = 3;

/// The `owner_kind` of [`ItemOwner::Waiting`].
pub(crate) const WAITING: i64 = 5;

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
            Self::Block(realm, cell) => (1, cell_id(realm, cell)),
            // An id past the column's is refused by it: no owner is numbered 0.
            Self::Item(item) => (2, i64::try_from(item.get()).unwrap_or(0)),
            // Nor a chunk outside the world, which has no key.
            Self::Lying(realm, chunk) => {
                (LYING, ChunkKey::of(realm, chunk).map_or(0, ChunkKey::get))
            }
            Self::Aside(player, number) => aside_columns(player, number),
            Self::Waiting(player) => (WAITING, i64::from(player.get())),
        }
    }
}

/// The owner that the columns `owner_kind` and `owner_id` of the table `item` name, as strictly as they are written.
pub(crate) fn owner_from_db(kind: i64, id: i64) -> Result<ItemOwner, DbError> {
    let owner = match kind {
        0 => (u32::try_from(id).ok().and_then(PlayerId::new)).map(ItemOwner::Player),
        1 => cell_from_id(id).map(|(realm, cell)| ItemOwner::Block(realm, cell)),
        2 => Some(ItemOwner::Item(item_id_from_db("item", id)?)),
        LYING => ChunkKey::from_raw(id).map(|key| ItemOwner::Lying(key.realm(), key.pos())),
        4 => aside_from_id(id),
        WAITING => (u32::try_from(id).ok().and_then(PlayerId::new)).map(ItemOwner::Waiting),
        _ => None,
    };
    owner.ok_or_else(|| DbError::corrupt("item", format!("owner {kind}/{id}")))
}

/// [`aside_columns`] read back.
fn aside_from_id(id: i64) -> Option<ItemOwner> {
    let player = PlayerId::new(u32::try_from(id >> 8).ok()?)?;
    let number = NonZeroU8::new(u8::try_from(id & 0xff).ok()?)?;
    Some(ItemOwner::Aside(player, number))
}

/// The bits of a cell of the world in [`cell_id`]: its chunk, then its place there.
const CELL_BITS: u32 = PACKED_BITS + LOCAL_BITS;
const LOCAL_BITS: u32 = 15;

/// [`cell_id`] read back.
pub(crate) fn cell_from_id(id: i64) -> Option<(RealmId, BlockPos)> {
    let packed = id.checked_sub(1).filter(|packed| *packed >= 0)?;
    let realm = RealmId::new(u32::try_from(packed >> CELL_BITS).ok()?)?;
    let local = LocalPos::from_index(u16::try_from(packed & 0x7fff).ok()?)?;
    Some((realm, unpacked(packed >> LOCAL_BITS).block(local)))
}

/// The `owner_id` of the container in `cell`, a cell of the world, in `realm`: the realm's number, the cell's
/// chunk (11 bits of `x`, 11 of `z`, 5 of `y`, each counted from the world's edge), then its place in the chunk
/// (15 bits), plus one. The containers of a chunk, and those of a realm, are one range of the
/// `(owner_kind, owner_id, slot)` index. The main realm's are as they were before there were others.
pub(crate) fn cell_id(realm: RealmId, cell: BlockPos) -> i64 {
    let (chunk, local) = cell.split();
    let local = i64::try_from(local.index()).unwrap_or_default();
    1 + ((i64::from(realm.get()) << CELL_BITS) | (packed(chunk) << LOCAL_BITS) | local)
}

/// The first and the last `owner_id` that a container of `realm` may have.
pub(crate) fn cells_of(realm: RealmId) -> (i64, i64) {
    let first = 1 + (i64::from(realm.get()) << CELL_BITS);
    (first, first + ((1 << CELL_BITS) - 1))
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
