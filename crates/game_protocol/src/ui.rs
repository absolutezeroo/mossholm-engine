//! Inventory and screen messages (ADR 0025 and 0071, protocol v22): the slot actions a client
//! asks for, and what the server sends on the `Ui` channel.

use std::num::NonZeroU16;

use game_voxel::ItemTypeId;
use serde::{Deserialize, Serialize};

use crate::{BoundedList, BoundedText, ItemId};

mod rows;

pub use rows::{
    ListRow, MAX_ROW_NUMBER_BYTES, MAX_ROW_VALUES, MAX_ROWS_BYTES, RowNumber, RowSays, RowsBytes,
    RowsUnreadable,
};

/// Slots one [`SlotAction::Split`] spreads a stack over.
pub const MAX_SPLIT_SLOTS: usize = 64;
/// The first of the slots of a player's grid (ADR 0092), past any inventory's: the grid of the screen it
/// has open, row by row from the top. They are slots of [`Container::Player`] like the others.
pub const FIRST_GRID_SLOT: u16 = 4096;
/// The first of the slots where a player wears things, past any grid's: that of number 0 in the content. They
/// are slots of [`Container::Player`] like the others.
pub const FIRST_WORN_SLOT: u16 = 8192;
/// The most things a player wears (`game_content::screens::MAX_WORN_SLOTS`, checked where both are known).
pub const MAX_WORN: usize = 32;
/// Slot changes of one [`UiToClient::Slots`]: the largest message stays under 1200 bytes. A
/// whole inventory is several of them.
pub const MAX_SLOT_CHANGES: usize = 42;
/// Rows one [`UiToClient::ListGone`] takes away.
pub const MAX_GONE_ROWS: usize = 100;
/// Bytes of a screen's text value.
pub const MAX_SCREEN_VALUE_BYTES: usize = 256;

/// Text lines of one [`Label`].
pub const MAX_LABEL_LINES: usize = 4;
/// Bytes of a label's line, or of the language key it names.
pub const MAX_LABEL_LINE_BYTES: usize = 64;
/// Values a label's line puts in its text.
pub const MAX_LABEL_ARGS: usize = 4;
/// Bytes of one such value.
pub const MAX_LABEL_ARG_BYTES: usize = 32;
/// A label's bar when full.
pub const LABEL_BAR_FULL: u16 = 10_000;
/// The most improvements one stack carries.
pub const MAX_IMPROVED: usize = 16;

/// A container the client may name a slot of.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Container {
    /// The player's own inventory, its grid from [`FIRST_GRID_SLOT`] on, and what it wears from
    /// [`FIRST_WORN_SLOT`] on.
    Player,
    /// The container the screen of that session was opened on. The session is named so that an
    /// action sent before a screen closed never reaches the next one.
    Screen { session: u16 },
}

/// A slot of a container.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct SlotRef {
    pub container: Container,
    pub slot: u16,
}

/// A stack as the client sees it (ADR 0025's `expect`): if the server holds anything else, or
/// its container changed since `revision`, nothing happens and the client is sent the container
/// again.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Seen {
    pub at: SlotRef,
    pub item: ItemId,
    pub count: NonZeroU16,
    /// The revision of its container the client saw.
    pub revision: u32,
}

/// What a client asks to do with slots (ADR 0025): closed, and whole from the start because
/// variants can only be appended. The server computes every result.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SlotAction {
    /// `count` of `from` to `to`, which is empty or holds the same type.
    Move {
        from: Seen,
        to: SlotRef,
        count: NonZeroU16,
    },
    /// `from` spread evenly over the slots of one drag.
    Split {
        from: Seen,
        over: BoundedList<SlotRef, MAX_SPLIT_SLOTS>,
    },
    /// Every stack of the type of `into` gathered into it, up to what it holds.
    Merge { into: Seen },
    /// The server picks where `from` goes (a shift-click).
    QuickMove { from: Seen },
    /// `count` of `from` thrown into the world.
    Drop { from: Seen, count: NonZeroU16 },
    /// The stacks of `from` and `to` exchange their slots.
    Swap { from: Seen, to: SlotRef },
    /// The container's stacks put in order.
    Sort { container: Container },
    /// What of the player's inventory the open container already holds goes into it.
    QuickStack,
    /// The hotbar slot the player holds.
    SelectHotbar { slot: u8 },
    /// The recipe of that number, made of what lies in the grid of the open screen, `times` times or as
    /// many as can be if that is fewer. What it gives first goes `to` that slot alone, or without one into
    /// the inventory.
    Craft {
        recipe: u16,
        times: u16,
        to: Option<SlotRef>,
    },
    /// What the recipe of that number takes, laid from the inventory in the grid of the open screen, for
    /// `times` times or as many as can be if that is fewer. What lay in the grid goes back first.
    FillGrid { recipe: u16, times: u16 },
    /// `count` new items of the type `item`, at most a stack, for a player whose mode has the catalogue (ADR
    /// 0099): in the slot `to` of its inventory, or without one where the server finds room. What lies in `to`
    /// goes for good where no other slot is free, only if the inventory is still at the `revision` the client
    /// saw.
    Take {
        item: ItemTypeId,
        count: NonZeroU16,
        to: Option<SlotRef>,
        revision: u32,
    },
    /// `count` of `from` are gone for good, in such a mode.
    Discard { from: Seen, count: NonZeroU16 },
    /// All that the player holds is gone for good, in such a mode, if its inventory is still at the `revision`
    /// the client saw.
    DiscardAll { revision: u32 },
}

/// A stack as the server sends it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WireStack {
    pub kind: ItemTypeId,
    pub item: ItemId,
    pub count: NonZeroU16,
    /// Uses taken from a tool that wears, 0 for the rest.
    pub wear: u16,
    /// Tells apart stacks that carry different data, which the client is not sent: 0 for a stack
    /// with none. What is told of it is the [`UiToClient::Label`] of the same number.
    pub mark: u32,
}

/// One line a mod shows under an item's name.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LabelLine {
    /// The text, or a language key that the client's languages hold.
    pub text: BoundedText<MAX_LABEL_LINE_BYTES>,
    /// What stands for `{0}`, `{1}`... in it.
    pub args: BoundedList<BoundedText<MAX_LABEL_ARG_BYTES>, MAX_LABEL_ARGS>,
}

/// What a stack is improved by (ADR 0107).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Improved {
    /// Its number in the registry snapshot; `None` for one that no pack of this world has any more.
    pub number: Option<u16>,
    pub level: u8,
}

/// What a stack says of itself besides its type: what mods show on its tooltip, and what it is improved by.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Label {
    pub lines: BoundedList<LabelLine, MAX_LABEL_LINES>,
    /// A bar, up to [`LABEL_BAR_FULL`].
    pub bar: Option<u16>,
    /// In the order of their names.
    pub improved: BoundedList<Improved, MAX_IMPROVED>,
}

/// What a slot holds after a change, `None` when it was emptied.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SlotChange {
    pub slot: u16,
    pub stack: Option<WireStack>,
}

/// A value of an open screen, of the kind its definition gives it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ScreenValue {
    Number(i32),
    Flag(bool),
    Text(BoundedText<MAX_SCREEN_VALUE_BYTES>),
    /// An item type and how many, to show: no stack of anyone's.
    Item(Option<(ItemTypeId, NonZeroU16)>),
}

/// What an input of a screen holds, of the kind its definition gives it. Other kinds are appended.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum InputValue {
    /// The option of that index.
    Choice(u8),
    /// That row of the list the input is of, or none.
    Row(Option<RowNumber>),
}

/// How much of a list the server sends. Others are appended.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ListExtent {
    /// All its rows.
    Whole,
}

/// What became of a [`crate::ClientIntent::ScreenInput`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum InputAnswer {
    Accepted,
    /// The input does not take that: an option refused for now, or none of its options.
    NotAllowed,
    /// Asked for too soon after the others.
    TooFast,
    /// The dead choose nothing.
    Dead,
}

/// Why a recipe was not made as many times as asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RecipeStop {
    /// There is no more of something it takes.
    Lacking,
    /// What it gives has nowhere to go.
    NoRoom,
    /// The open screen does not make it, or not into that slot.
    NotHere,
    /// The grid does not hold what it takes any more.
    Changed,
    /// A mod keeps things as they are, or a slot does not take what would go there.
    Refused,
    /// The server can make nothing just now.
    NotNow,
}

/// Server -> client messages of the `Ui` channel (reliable ordered): inventories and screens.
/// Each is under 1200 bytes.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum UiToClient {
    /// The slots of a container that changed, at its new `revision`. With `clear`, every slot
    /// not named is empty: the first message of a container sent whole.
    Slots {
        container: Container,
        revision: u32,
        clear: bool,
        changes: BoundedList<SlotChange, MAX_SLOT_CHANGES>,
    },
    /// Open the screen of that number (its place among the screens of the snapshot) as
    /// `session`. It replaces the screen open before, if any.
    OpenScreen { session: u16, screen: u16 },
    /// The value of that index of the screen of `session` is now `now`.
    ScreenValue {
        session: u16,
        value: u8,
        now: ScreenValue,
    },
    /// The server closed the screen of `session`.
    CloseScreen { session: u16 },
    /// The number of that index of the screen of `session` is `from` now, and goes evenly to `to`, which it
    /// is in `ticks` server ticks, 0 for at once: until another word on it.
    ScreenCourse {
        session: u16,
        value: u8,
        from: i32,
        to: i32,
        ticks: u32,
    },
    /// What became of the last [`SlotAction::Craft`] on the screen of `session`: the recipe was made `times`
    /// times, and why not more when fewer than asked. Of a [`SlotAction::FillGrid`] only that nothing was laid,
    /// `times` being 0.
    RecipeMade {
        session: u16,
        recipe: u16,
        times: u16,
        stop: Option<RecipeStop>,
    },
    /// What the stacks of that [`WireStack::mark`] show, sent before the slots that hold one.
    Label { mark: u32, label: Label },
    /// This player waits from the tick `since` to the tick `until`, both of the server's, before they use
    /// `item` again or any item of its cooldown's group. No wait is left when both are the same.
    Cooldown {
        item: ItemTypeId,
        since: u32,
        until: u32,
    },
    /// The input of that index of the screen of `session` holds `now`: the `answer` to what the client gave it, or
    /// without one, set by the server.
    ScreenInput {
        session: u16,
        input: u8,
        now: InputValue,
        answer: Option<InputAnswer>,
    },
    /// The option of that index of an input is refused from now on, for the reason of that index of its definition;
    /// allowed again without one.
    ScreenOption {
        session: u16,
        input: u8,
        option: u8,
        refused: Option<u8>,
    },
    /// What the action of that index commits the player to is `offer` from now on, as the messages before this one
    /// tell it; the action is not to be taken without one.
    ScreenOffer {
        session: u16,
        action: u8,
        offer: Option<u32>,
    },
    /// The list of that index of the screen of `session` is empty from now on, and its rows come: the client holds
    /// none of those it had there.
    ListShown {
        session: u16,
        list: u8,
        extent: ListExtent,
    },
    /// Rows of that list, each new or in place of the one of its number. With `loaded`, all there were when it was
    /// shown have come; what comes after is what changes.
    ListRows {
        session: u16,
        list: u8,
        loaded: bool,
        rows: RowsBytes,
    },
    /// Those rows of that list are there no more; one that the client does not hold is nothing.
    ListGone {
        session: u16,
        list: u8,
        rows: BoundedList<RowNumber, MAX_GONE_ROWS>,
    },
    /// What the screen of that number says is `shown` over the game from now on, with none of its values told yet, or no
    /// more. No session: nothing is asked of it, and several are shown at once.
    DisplayShown { screen: u16, shown: bool },
    /// The value of that index of a screen shown over the game is now `now`.
    DisplayValue {
        screen: u16,
        value: u8,
        now: ScreenValue,
    },
}
