//! What one server tick did to items (the item part of `crate::TickBatch`, ADR 0024): the
//! operations in the order the server applied them. Each names the stacks as they were, so that
//! the writer can tell a database that is not where the server thinks it is.

use std::num::NonZeroU16;

use game_protocol::ItemId;
use game_voxel::registry::is_valid_name;

use super::{ItemOwner, ItemSlot, MAX_ITEM_NAME_LEN, MAX_STACK_DATA_LEN, Stack};

/// One change to the stacks. Only `Create`, `Add` and `Destroy` change how many items there are,
/// only `Wear`, `Turn` and `Mend` how worn one is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ItemOp {
    /// A stack that did not exist: granted by a command, or made by a block or a recipe.
    Create { stack: Stack, name: String },
    /// `count` of `from` are gone, the stack with them when it is all it holds.
    Destroy { from: Stack, count: NonZeroU16 },
    /// The whole stack goes to an empty slot.
    Move { from: Stack, to: ItemSlot },
    /// `count` of `from`, not all of it, make a new stack in an empty slot.
    Split {
        from: Stack,
        count: NonZeroU16,
        into: ItemId,
        to: ItemSlot,
    },
    /// `count` of `from` join `into`, a stack of the same type.
    Merge {
        from: Stack,
        into: Stack,
        count: NonZeroU16,
    },
    /// Two stacks exchange their places.
    Swap { a: Stack, b: Stack },
    /// `count` new items join `into`, a stack of their type: no free slot is needed.
    Add { into: Stack, count: NonZeroU16 },
    /// The tool `from`, one item that had taken `wear` uses, takes `by` more. The last use of one that
    /// is not kept is a `Destroy` or a `Turn`, not this.
    Wear {
        from: Stack,
        wear: u16,
        by: NonZeroU16,
    },
    /// `from` carries `data` from now on, `None` for a plain stack again.
    SetData {
        from: Stack,
        data: Option<Box<[u8]>>,
    },
    /// `from`, one item that had taken `wear` uses, becomes one of the type `name`, unworn: the same
    /// stack, with its data and the stacks inside it.
    Turn {
        from: Stack,
        wear: u16,
        name: String,
    },
    /// The tool `from`, one item that had taken `wear` uses, has taken no more than `to`, fewer: the same
    /// stack, with its data and the stacks inside it.
    Mend { from: Stack, wear: u16, to: u16 },
}

impl ItemOp {
    /// Who holds the stacks it changes (twice the same when it changes one owner's).
    pub fn owners(&self) -> [ItemOwner; 2] {
        match self {
            Self::Create { stack, .. } => [stack.at.owner; 2],
            Self::Destroy { from, .. } => [from.at.owner; 2],
            Self::Move { from, to } | Self::Split { from, to, .. } => [from.at.owner, to.owner],
            Self::Merge { from, into, .. } => [from.at.owner, into.at.owner],
            Self::Swap { a, b } => [a.at.owner, b.at.owner],
            Self::Add { into, .. } => [into.at.owner; 2],
            Self::Wear { from, .. }
            | Self::SetData { from, .. }
            | Self::Turn { from, .. }
            | Self::Mend { from, .. } => [from.at.owner; 2],
        }
    }

    /// Whether it puts a stack where one waits for a player.
    fn holds(&self) -> bool {
        let to = match self {
            Self::Create { stack, .. } => stack.at,
            Self::Move { to, .. } | Self::Split { to, .. } => *to,
            Self::Swap { a, b } => {
                return [a, b]
                    .iter()
                    .any(|stack| matches!(stack.at.owner, ItemOwner::Waiting(_)));
            }
            Self::Merge { into, .. } | Self::Add { into, .. } => into.at,
            Self::Destroy { .. }
            | Self::Wear { .. }
            | Self::SetData { .. }
            | Self::Turn { .. }
            | Self::Mend { .. } => return false,
        };
        matches!(to.owner, ItemOwner::Waiting(_))
    }

    /// Its number in `item_events.op`: append only.
    pub(crate) const fn code(&self) -> i64 {
        match self {
            Self::Create { .. } => 0,
            Self::Destroy { .. } => 1,
            Self::Move { .. } => 2,
            Self::Split { .. } => 3,
            Self::Merge { .. } => 4,
            Self::Swap { .. } => 5,
            Self::Add { .. } => 6,
            Self::Wear { .. } => 7,
            Self::SetData { .. } => 8,
            Self::Turn { .. } => 9,
            Self::Mend { .. } => 10,
        }
    }

    /// What makes it an operation no server could mean, whatever the database holds.
    pub(crate) fn fault(&self) -> Option<&'static str> {
        let outside = |owner| match owner {
            ItemOwner::Block(_, cell) => !cell.is_in_world(),
            ItemOwner::Lying(_, chunk) => !chunk.is_in_world(),
            ItemOwner::Player(_)
            | ItemOwner::Item(_)
            | ItemOwner::Aside(..)
            | ItemOwner::Waiting(_) => false,
        };
        if self.owners().into_iter().any(outside) {
            return Some("a stack held by a cell or a chunk outside the world");
        }
        if self.holds() {
            return Some("a stack put where the writer alone puts one, for a player to take");
        }
        match self {
            Self::Create { name, .. } => (name.len() > MAX_ITEM_NAME_LEN || !is_valid_name(name))
                .then_some("a stack of no item type name"),
            Self::Destroy { from, count } => {
                (*count > from.quantity).then_some("more destroyed than the stack holds")
            }
            Self::Move { from, to } => (*to == from.at).then_some("a stack moved where it is"),
            Self::Split {
                from,
                count,
                into,
                to,
            } => (*count >= from.quantity || *into == from.item || *to == from.at)
                .then_some("a split that leaves nothing, or makes no second stack"),
            Self::Merge { from, into, count } => (*count > from.quantity
                || from.item == into.item
                || into.quantity.checked_add(count.get()).is_none())
            .then_some("a merge of more than there is, or past what a stack can count"),
            Self::Swap { a, b } => {
                (a.item == b.item || a.at == b.at).then_some("a stack swapped with itself")
            }
            Self::Add { into, count } => into
                .quantity
                .checked_add(count.get())
                .is_none()
                .then_some("items added past what a stack can count"),
            Self::Wear { from, wear, by } => (from.quantity.get() != 1
                || wear.checked_add(by.get()).is_none())
            .then_some("a worn stack that is not one item, or past what can be counted"),
            Self::SetData { data, .. } => (data.as_ref())
                .is_some_and(|data| data.is_empty() || data.len() > MAX_STACK_DATA_LEN)
                .then_some("data of no byte, or past what a stack carries"),
            Self::Turn { from, name, .. } => {
                (from.quantity.get() != 1 || name.len() > MAX_ITEM_NAME_LEN || !is_valid_name(name))
                    .then_some("a stack turned that is not one item, or into no item type name")
            }
            Self::Mend { from, wear, to } => (from.quantity.get() != 1 || to >= wear)
                .then_some("a mended stack that is not one item, or that is no less worn"),
        }
    }
}
