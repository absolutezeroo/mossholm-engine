//! The server's inventories (ADR 0024): what each player holds, authoritative while the
//! server runs and journaled in the tick that changed it. A player's [`Inventory`] comes with it
//! from the world database; [`ItemSystem`] alone changes it (INV-23); [`ItemIds`] gives the
//! never-reused ids of new stacks (INV-25).

mod actions;
mod aside;
mod asked;
mod bettered;
mod broken;
mod chances;
mod containers;
mod data;
mod given;
mod ids;
mod improved;
mod inside;
mod lying;
mod movers;
mod moves;
mod opened;
mod requests;
mod sensed;
mod sync;
mod system;
mod takes;
#[cfg(test)]
mod tests;
mod waiting;
mod works;
mod worn;

use crate::realm::{MainState as _, begins_as_main};
use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::ops::RangeInclusive;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::recipes::MAX_INGREDIENTS;
use game_content::screens::MAX_WORN_SLOTS;
use game_persistence::{MAX_INNER_STACKS, MAX_PLAYER_STACKS, MAX_STACK_DATA_LEN, StoredStack};
use game_protocol::{FIRST_WORN_SLOT, ItemId};

use crate::edit::{
    AskingHand, BlockStock, EditHolds, HandStock, OwedUses, RoomStock, ToolStock, UseStock,
};
use crate::schedule::{ServerSet, Step};
use crate::screens::{PackScreens, ScreenSession};

pub(crate) use aside::{AsideSets, NotExchanged};
pub(crate) use asked::{
    Answer, Crafting, LetsHandle, PickingUp, PlayerNow, PlayerParts, StackJudge, Throwing,
};
pub(crate) use bettered::{Better, Bettered, ItemsBettered};
pub(crate) use containers::{ContainerBlocks, Containers};
#[cfg(test)]
pub(crate) use containers::{follow_content, serve_containers};
pub use data::StackData;
pub(crate) use data::{label_name, write_label};
pub(crate) use given::Draws;
pub use ids::ItemIds;
#[cfg(test)]
pub(crate) use improved::tests::{improve, improving};
pub(crate) use improved::{Betters, Improves, improvement_bytes, improvements_renamed, kept};
pub(crate) use inside::{Holders, most_inside};
#[cfg(test)]
pub(crate) use lying::LyingStacks;
pub use lying::OwedGives;
pub(crate) use lying::{
    Aloft, Ammunition, Carrying, ChangesGives, DropsOnDeath, GivesJudge, Giving, GroundUsed,
    GroundView, Handled, Lain, RestedStacks,
};
pub use movers::MoversLimits;
pub(crate) use movers::{DEFAULT_MOVES_PER_TICK, MOVES_PER_TICK_RANGE};
pub(crate) use moves::{plain, room};
pub use requests::DEFAULT_SLOT_ACTION_REFILL_TICKS;
pub(crate) use requests::{ContainerUsed, GridsBack, ItemsCrafted};
pub(crate) use requests::{
    DEFAULT_SLOT_ACTION_BURST, SLOT_ACTION_BURST_RANGE, SLOT_ACTION_REFILL_TICKS_RANGE, UiRequest,
    UiRequests,
};
pub use requests::{SelectedSlot, SlotActionLimits};
pub(crate) use system::{
    Changes, ContainerSlots, ItemSystem, NotBettered, NotMended, Refused, count_stocks,
    take_placed, wear_tools,
};
pub(crate) use takes::Takes;
pub use works::WorksLimits;
pub(crate) use works::{DEFAULT_WORKS_CHANGES_PER_TICK, WORKS_CHANGES_PER_TICK_RANGE};
pub(crate) use worn::{
    LetsWear, Wearing, WornChanged, WornHeard, WornItems, WornJudge, given_by, in_their_places,
    settle as settle_worn,
};

/// Default of `inventory_slots` in `server.ron`.
pub const DEFAULT_INVENTORY_SLOTS: u32 = 36;
/// Range of `inventory_slots`: never more than a player's load reads back, with the largest grid full and
/// something worn in every slot.
pub const INVENTORY_SLOTS_RANGE: RangeInclusive<u32> =
    1..=(MAX_PLAYER_STACKS - MAX_INGREDIENTS - MAX_WORN_SLOTS as usize) as u32;

/// Default of `stack_data_bytes` in `server.ron`.
pub const DEFAULT_STACK_DATA_BYTES: u32 = 16 * 1024;
/// Range of `stack_data_bytes`: never more than a load reads back.
pub const STACK_DATA_BYTES_RANGE: RangeInclusive<u32> = 0..=MAX_STACK_DATA_LEN as u32;

/// Default of `inner_stacks` in `server.ron`.
pub const DEFAULT_INNER_STACKS: u32 = 1024;
/// Range of `inner_stacks`: never more than a load reads back.
pub const INNER_STACKS_RANGE: RangeInclusive<u32> = 0..=MAX_INNER_STACKS as u32;

/// The limits of an inventory (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct InventoryLimits {
    /// The slots new stacks go into, from 0. Stacks already past them (the setting was lowered)
    /// are kept where they are.
    pub slots: u16,
    /// The bytes of data one stack carries, all mods' together (`stack_data_bytes`).
    pub data_bytes: usize,
    /// The stacks inside the stacks of one inventory or container (`inner_stacks`).
    pub inner_stacks: usize,
}

impl Default for InventoryLimits {
    fn default() -> Self {
        Self::of(DEFAULT_INVENTORY_SLOTS)
    }
}

impl InventoryLimits {
    pub(crate) fn of(slots: u32) -> Self {
        Self {
            slots: u16::try_from(slots).unwrap_or(u16::MAX),
            data_bytes: DEFAULT_STACK_DATA_BYTES as usize,
            inner_stacks: DEFAULT_INNER_STACKS as usize,
        }
    }
}

/// One stack held.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HeldStack {
    pub item: ItemId,
    /// Its type's name, what is saved: a type the content no longer has stays as it is.
    pub name: String,
    pub quantity: NonZeroU16,
    /// Uses taken from a tool that wears, 0 for the rest.
    pub wear: u16,
    /// What mods keep on it, `None` for a plain stack.
    pub data: Option<StackData>,
    /// The stacks inside it, by slot: `None` for one that holds none. Shared by the copies of an
    /// inventory until one of them changes it.
    pub inside: Option<Arc<BTreeMap<u16, HeldStack>>>,
}

/// What keeps two stacks from being one, whatever their counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Apart {
    /// Two types.
    Item,
    /// One of them holds stacks, which would be lost.
    Inside,
    /// Not as worn.
    Wear,
    /// Not the same data. Whose and which is the business of the mods that keep it.
    Data,
}

impl HeldStack {
    /// Whether `other` may be one stack with this one: of one type, as worn and with the same
    /// data, neither holding stacks, which would be lost.
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.apart_from(other).is_none()
    }

    /// The first thing that keeps `other` from being one stack with this one; `None` when they may be.
    pub(crate) fn apart_from(&self, other: &Self) -> Option<Apart> {
        if self.name != other.name {
            Some(Apart::Item)
        } else if self.holds_stacks() || other.holds_stacks() {
            Some(Apart::Inside)
        } else if self.wear != other.wear {
            Some(Apart::Wear)
        } else {
            (self.data != other.data).then_some(Apart::Data)
        }
    }

    /// Whether `other` is of one type with this one, as worn and with the same data.
    pub(crate) fn same_kind(&self, other: &Self) -> bool {
        self.name == other.name && self.wear == other.wear && self.data == other.data
    }

    /// How many stacks are inside it.
    pub(crate) fn inside_len(&self) -> usize {
        self.inside.as_deref().map_or(0, BTreeMap::len)
    }

    /// Whether stacks are inside it: it is then destroyed by nothing.
    pub fn holds_stacks(&self) -> bool {
        self.inside.is_some()
    }

    /// Whether it carries neither data nor stacks: what is taken or paid by its item's name.
    pub(crate) fn is_plain(&self) -> bool {
        self.data.is_none() && self.inside.is_none()
    }

    /// Whether it may be one stack with new items of the type `name` carrying `data`: of that
    /// type, unworn and with the same data.
    pub(crate) fn takes_new(&self, name: &str, data: Option<&StackData>) -> bool {
        self.name == name && self.wear == 0 && self.data.as_ref() == data && !self.holds_stacks()
    }
}

/// A stack as the database held it, in its slot, with those it holds. The database keeps them
/// one level deep: what is inside one holds nothing.
fn held_stack(stored: StoredStack) -> (u16, HeldStack) {
    let inside = (!stored.inside.is_empty())
        .then(|| Arc::new(stored.inside.into_iter().map(held_stack).collect()));
    let stack = HeldStack {
        item: stored.item,
        name: stored.name,
        quantity: stored.quantity,
        wear: stored.wear,
        data: stored.data.map(StackData::new),
        inside,
    };
    (stored.slot, stack)
}

/// What a player holds, by slot: on its entity, loaded with it.
#[derive(Component, Clone, Default, PartialEq, Eq, Debug)]
#[require(
    UiRequests,
    SelectedSlot,
    ScreenSession,
    BlockStock,
    HandStock,
    AskingHand,
    ToolStock,
    UseStock,
    RoomStock,
    OwedUses,
    lying::Footing,
    given::Draws,
    crate::gauges::ItemsGive,
    worn::WornToShow
)]
pub struct Inventory {
    stacks: BTreeMap<u16, HeldStack>,
    /// Raised at each change the item system makes: what a client's slot action names
    /// (ADR 0025). 0 when the player comes in, never saved.
    revision: u32,
}

impl Inventory {
    /// As the world database held it.
    pub(crate) fn from_stored(stored: Vec<StoredStack>) -> Self {
        Self {
            stacks: stored.into_iter().map(held_stack).collect(),
            revision: 0,
        }
    }

    /// The stacks inside all the stacks that hold some.
    pub(crate) fn inside_total(&self) -> usize {
        (self.stacks.values())
            .filter_map(|stack| stack.inside.as_deref())
            .map(BTreeMap::len)
            .sum()
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// Holds what `copy`, worked on from this, holds: one revision on when that differs.
    pub(crate) fn take_on(&mut self, copy: Self) {
        if self.stacks != copy.stacks {
            self.stacks = copy.stacks;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn get(&self, slot: u16) -> Option<&HeldStack> {
        self.stacks.get(&slot)
    }

    /// Every stack that is carried, in slot order: not what a player wears, which nothing is made of, paid
    /// with or counted ([`Self::all`]).
    pub fn iter(&self) -> impl Iterator<Item = (u16, &HeldStack)> {
        (self.stacks.range(..FIRST_WORN_SLOT)).map(|(&slot, stack)| (slot, stack))
    }

    /// What its player wears, by the number of the slot in the content.
    pub(crate) fn worn(&self) -> impl Iterator<Item = (u16, &HeldStack)> {
        (self.stacks.range(FIRST_WORN_SLOT..)).map(|(&slot, stack)| (slot - FIRST_WORN_SLOT, stack))
    }

    /// Every stack, carried or worn, in slot order.
    pub(crate) fn all(&self) -> impl Iterator<Item = (u16, &HeldStack)> {
        self.stacks.iter().map(|(&slot, stack)| (slot, stack))
    }

    /// The first slot below `slots` with nothing in it.
    fn free_slot(&self, slots: u16) -> Option<u16> {
        (0..slots).find(|slot| !self.stacks.contains_key(slot))
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(worn::wear_by_harm);
    begins_as_main::<DropsOnDeath>(app.world_mut());
    app.init_resource::<InventoryLimits>()
        .init_resource::<SlotActionLimits>()
        .init_resource::<crate::gaze::GazeLimits>()
        .init_resource::<PackScreens>()
        .init_resource::<crate::screens::Lists>()
        .init_resource::<crate::screens::ListLimits>()
        .init_main::<Containers>()
        .init_resource::<ContainerBlocks>()
        .init_main::<EditHolds>()
        .init_main::<lying::LyingStacks>()
        .init_main::<OwedGives>()
        .init_resource::<broken::ItemsBroken>()
        .init_main::<crate::effects::BreaksAsked>()
        .init_resource::<WorksLimits>()
        .init_resource::<MoversLimits>()
        .init_resource::<works::WorkingBlocks>()
        .init_main::<works::Works>()
        .add_systems(
            Update,
            // Once everything the tick does to the containers is done: the players in `Intents`, the
            // scripts there too, and the edits. What moves by itself, before what works on what it brings,
            // and what there is then to be counted.
            (
                works::follow_content,
                movers::run_movers,
                works::run_works,
                sensed::count_held,
            )
                .chain()
                .in_set(ServerSet::Commands)
                .after(worn::tell_worn)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // After the screen and what it shows, on one path.
            (
                works::tell_courses,
                crate::session::tell_cooldowns,
                crate::screens::send_displays,
            )
                .chain()
                .in_set(ServerSet::Send)
                .after(containers::send_containers)
                .before(sync::send_inventories)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            broken::tell_broken
                .in_set(ServerSet::Send)
                .before(crate::effects::tell::<game_protocol::ItemBroke>)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // Before the edits, which must know which blocks hold things.
            containers::follow_content
                .in_set(ServerSet::Intents)
                .before(crate::edit::apply_edit_requests)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // What the edits asked and used, before the slot actions of the same tick.
            containers::serve_containers
                .in_set(ServerSet::Intents)
                .after(crate::edit::send_edit_results)
                .before(requests::apply_ui_requests)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // After the edits, whose tick's batch they join, themselves after the intent reader
            // queued every request.
            requests::apply_ui_requests
                .in_set(ServerSet::Intents)
                .after(crate::edit::send_edit_results)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // Once what the tick opened, closed and asked is done, whoever did it.
            (
                requests::give_grids_back,
                worn::put_in_place,
                worn::tell_worn.run_if(resource_exists::<worn::WornHeard>),
            )
                .chain()
                .in_set(ServerSet::Commands)
                // Where the dead that come back stand, and after every command.
                .after(Step::FollowRights)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // After the frame's blocks are journaled, and before the frame is sent and
            // emptied.
            system::wear_tools
                .in_set(ServerSet::Intents)
                .after(crate::edit::settle_edits)
                .before(crate::edit::send_edit_results)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // Each placement's item, taken while its player is still the one that placed it.
            system::take_placed
                .in_set(ServerSet::Intents)
                .after(crate::edit::apply_edit_requests)
                .before(crate::edit::settle_edits)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            FixedLast,
            system::take_placed
                .after(crate::edit::apply_edit_requests)
                .run_if(crate::schedule::running),
        );
    app.add_systems(
        Update,
        // What the tick did to the screens, whoever did it. Before the inventories, which write
        // the same channel; after those that read the link's stream, from which the rows of the lists
        // are taken.
        crate::screens::send_screens
            .in_set(ServerSet::Send)
            .after(crate::effects::tell::<game_protocol::ItemBroke>)
            .before(sync::send_inventories)
            .run_if(crate::schedule::running),
    );
    app.add_systems(
        Update,
        // After the screens, whose opening comes first on the same channel.
        containers::send_containers
            .in_set(ServerSet::Send)
            .after(crate::screens::send_screens)
            .before(sync::send_inventories)
            .run_if(crate::schedule::running),
    );
    app.add_systems(PostUpdate, system::count_stocks)
        .add_systems(
            FixedPostUpdate,
            // What was in hand while the tick went is what counts in it.
            given::count_given
                .before(crate::gauges::GaugeStep::Goes)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            FixedPostUpdate,
            // Every tick, those simulated together in a late frame included, after its movement and what
            // each player did in it.
            (
                (lying::remember_footing, lying::leave_stacks)
                    .chain()
                    .run_if(lying::drops_somewhere)
                    .run_if(resource_exists::<game_sim::Blocks>),
                lying::lie,
            )
                .chain()
                .in_set(crate::lying::LyingTurn)
                .after(crate::gauges::GaugeStep::Told)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            FixedPostUpdate,
            // Once the dead left what they had. Every tick: none skips a player's turn.
            (
                worn::show_worn,
                improved::show_improved.before(crate::gaze::ShowsHands),
            )
                .after(crate::lying::LyingTurn),
        )
        .add_systems(
            Update,
            // Every block of the frame changed, and the frame not emptied yet.
            lying::wake
                .in_set(ServerSet::Intents)
                .after(crate::edit::settle_edits)
                .after(crate::edit::wake_creatures)
                .before(system::wear_tools)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            Update,
            // Once the frame is journaled and what lay beside its blocks woken, and with the tool that did the
            // work as it was: its last use is taken after.
            (lying::give_blocks, lying::stop_if_cut_short)
                .chain()
                .in_set(ServerSet::Intents)
                .after(lying::wake)
                .before(system::wear_tools)
                .run_if(crate::schedule::running),
        );
    app.add_systems(
        Update,
        // What the tick's commands and actions changed, told with the rest of the tick. Before
        // the chunk sends, which write the link's stream it reads.
        sync::send_inventories
            .in_set(ServerSet::Send)
            .before(crate::lying::tell_lying)
            .before(Step::SendChunks)
            .run_if(crate::schedule::running),
    );
    app.add_systems(
        PostUpdate,
        // Before the tick's commit (both queue requests to the writer), never while stopping:
        // no id is given then.
        ids::refill_item_ids
            .before(crate::world::commit_chunk_saves)
            .run_if(crate::schedule::running),
    );
}
