//! Items in the world database (ADR 0024): the stacks each owner holds and what a tick
//! did to them ([`ItemOp`], `item/batch.rs`). Values read back are untrusted: the decoder is at
//! least as strict as its columns' `CHECK`s and answers [`DbError::Corrupt`] otherwise. Writes
//! are in the tick batch (`database/items.rs`); a player's stacks come with its load
//! (`writer/load/player.rs`).

mod batch;

use std::num::NonZeroU16;

use game_protocol::{ItemId, PlayerId};
use game_voxel::registry::{MAX_BLOCK_NAME_LEN, is_valid_name};

use crate::DbError;

pub use batch::ItemOp;

/// The most stacks one player may hold: a bound on what a load allocates from an untrusted file,
/// far above any inventory.
pub const MAX_PLAYER_STACKS: usize = 1024;

/// The longest item type name, as a block's (`item.type_name`).
pub const MAX_ITEM_NAME_LEN: usize = MAX_BLOCK_NAME_LEN;

/// Who holds a stack. Its number in the database (`item.owner_kind`) is append only, and a new
/// one comes with a migration.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum ItemOwner {
    Player(PlayerId),
}

impl ItemOwner {
    /// Its `owner_kind` and `owner_id` columns.
    pub(crate) fn columns(self) -> (i64, i64) {
        match self {
            Self::Player(player) => (0, i64::from(player.get())),
        }
    }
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
}

impl StoredStack {
    /// A stack read from `table`'s `item_id`, `type_name` (`None` once longer than
    /// [`MAX_ITEM_NAME_LEN`]), `quantity`, `slot` and `wear`.
    pub(crate) fn from_db(
        table: &'static str,
        (item, name, quantity, slot, wear): (i64, Option<String>, i64, i64, i64),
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
        Ok(Self {
            item,
            name,
            quantity,
            slot,
            wear,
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
