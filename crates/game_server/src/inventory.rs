//! The server's inventories (ADR 0024): what each player holds, authoritative while the
//! server runs and journaled in the tick that changed it. A player's [`Inventory`] comes with it
//! from the world database; [`ItemSystem`] alone changes it (INV-23); [`ItemIds`] gives the
//! never-reused ids of new stacks (INV-25).

mod actions;
mod containers;
mod data;
mod ids;
mod lying;
mod moves;
mod requests;
mod sync;
mod system;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_persistence::{MAX_PLAYER_STACKS, MAX_STACK_DATA_LEN, StoredStack};
use game_protocol::ItemId;

use crate::edit::{BlockStock, EditHolds};
use crate::schedule::ServerSet;
use crate::screens::{PackScreens, ScreenSession};

pub(crate) use containers::{ContainerBlocks, Containers};
#[cfg(test)]
pub(crate) use containers::{follow_content, serve_containers};
pub use data::StackData;
pub use ids::ItemIds;
pub(crate) use lying::DropsOnDeath;
pub(crate) use moves::{plain, room};
pub(crate) use requests::ContainerUsed;
pub(crate) use requests::{
    DEFAULT_SLOT_ACTION_BURST, DEFAULT_SLOT_ACTION_REFILL_TICKS, SLOT_ACTION_BURST_RANGE,
    SLOT_ACTION_REFILL_TICKS_RANGE, UiRequest, UiRequests,
};
pub use requests::{SelectedSlot, SlotActionLimits};
pub(crate) use system::{
    Changes, ContainerSlots, ItemSystem, Refused, count_stocks, take_placed, wear_tools,
};

/// Default of `inventory_slots` in `server.ron`.
pub const DEFAULT_INVENTORY_SLOTS: u32 = 36;
/// Range of `inventory_slots`: never more than a player's load reads back.
pub const INVENTORY_SLOTS_RANGE: RangeInclusive<u32> = 1..=MAX_PLAYER_STACKS as u32;

/// Default of `stack_data_bytes` in `server.ron`.
pub const DEFAULT_STACK_DATA_BYTES: u32 = 16 * 1024;
/// Range of `stack_data_bytes`: never more than a load reads back.
pub const STACK_DATA_BYTES_RANGE: RangeInclusive<u32> = 0..=MAX_STACK_DATA_LEN as u32;

/// The limits of an inventory (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct InventoryLimits {
    /// The slots new stacks go into, from 0. Stacks already past them (the setting was lowered)
    /// are kept where they are.
    pub slots: u16,
    /// The bytes of data one stack carries, all mods' together (`stack_data_bytes`).
    pub data_bytes: usize,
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
}

impl HeldStack {
    /// Whether `other` may be one stack with this one: of one type, as worn and with the same data.
    pub fn stacks_with(&self, other: &Self) -> bool {
        self.name == other.name && self.wear == other.wear && self.data == other.data
    }

    /// Whether it may be one stack with new items of the type `name` carrying `data`: of that
    /// type, unworn and with the same data.
    pub(crate) fn takes_new(&self, name: &str, data: Option<&StackData>) -> bool {
        self.name == name && self.wear == 0 && self.data.as_ref() == data
    }
}

/// What a player holds, by slot: on its entity, loaded with it.
#[derive(Component, Clone, Default, PartialEq, Eq, Debug)]
#[require(UiRequests, SelectedSlot, ScreenSession, BlockStock, lying::Footing)]
pub struct Inventory {
    stacks: BTreeMap<u16, HeldStack>,
    /// Raised at each change the item system makes: what a client's slot action names
    /// (ADR 0025). 0 when the player comes in, never saved.
    revision: u32,
}

impl Inventory {
    /// As the world database held it.
    pub(crate) fn from_stored(stored: Vec<StoredStack>) -> Self {
        let stacks = stored
            .into_iter()
            .map(|stored| {
                let stack = HeldStack {
                    item: stored.item,
                    name: stored.name,
                    quantity: stored.quantity,
                    wear: stored.wear,
                    data: stored.data.map(StackData::new),
                };
                (stored.slot, stack)
            })
            .collect();
        Self {
            stacks,
            revision: 0,
        }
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

    /// Every stack, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (u16, &HeldStack)> {
        self.stacks.iter().map(|(&slot, stack)| (slot, stack))
    }

    /// The first slot below `slots` with nothing in it.
    fn free_slot(&self, slots: u16) -> Option<u16> {
        (0..slots).find(|slot| !self.stacks.contains_key(slot))
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<InventoryLimits>()
        .init_resource::<SlotActionLimits>()
        .init_resource::<PackScreens>()
        .init_resource::<Containers>()
        .init_resource::<ContainerBlocks>()
        .init_resource::<EditHolds>()
        .init_resource::<lying::LyingStacks>()
        .add_systems(
            Update,
            // Before the edits, which must know which blocks hold things.
            containers::follow_content
                .in_set(ServerSet::Intents)
                .before(crate::edit::apply_edit_requests)
                .run_if(crate::shutdown::running),
        )
        .add_systems(
            Update,
            // What the edits asked and used, before the slot actions of the same tick.
            containers::serve_containers
                .in_set(ServerSet::Intents)
                .after(crate::edit::send_edit_results)
                .before(requests::apply_ui_requests)
                .run_if(crate::shutdown::running),
        )
        .add_systems(
            Update,
            // After the edits, whose tick's batch they join, themselves after the intent reader
            // queued every request.
            requests::apply_ui_requests
                .in_set(ServerSet::Intents)
                .after(crate::edit::send_edit_results)
                .run_if(crate::shutdown::running),
        )
        .add_systems(
            Update,
            // After the frame's blocks are journaled, and before the frame is sent and
            // emptied.
            system::wear_tools
                .in_set(ServerSet::Intents)
                .after(crate::edit::settle_edits)
                .before(crate::edit::send_edit_results)
                .run_if(crate::shutdown::running),
        )
        .add_systems(
            Update,
            // Each placement's item, taken while its player is still the one that placed it.
            system::take_placed
                .in_set(ServerSet::Intents)
                .after(crate::edit::apply_edit_requests)
                .before(crate::edit::settle_edits)
                .run_if(crate::shutdown::running),
        )
        .add_systems(
            FixedLast,
            system::take_placed
                .after(crate::edit::apply_edit_requests)
                .run_if(crate::shutdown::running),
        );
    app.add_systems(
        Update,
        // What the tick did to the screens, whoever did it. Before the inventories, which write
        // the same channel.
        crate::screens::send_screens
            .in_set(ServerSet::Send)
            .before(sync::send_inventories)
            .run_if(crate::shutdown::running),
    );
    app.add_systems(
        Update,
        // After the screens, whose opening comes first on the same channel.
        containers::send_containers
            .in_set(ServerSet::Send)
            .after(crate::screens::send_screens)
            .before(sync::send_inventories)
            .run_if(crate::shutdown::running),
    );
    app.add_systems(PostUpdate, (system::count_stocks, system::mark_paying))
        .add_systems(
            FixedPostUpdate,
            // Every tick, those simulated together in a late frame included, after its movement and what
            // each player did in it.
            (
                (lying::remember_footing, lying::leave_stacks)
                    .chain()
                    .run_if(resource_exists::<lying::DropsOnDeath>)
                    .run_if(resource_exists::<game_sim::Blocks>),
                lying::lie,
            )
                .chain()
                .in_set(crate::lying::LyingTurn)
                .after(crate::gauges::GaugeStep::Told)
                .run_if(crate::shutdown::running),
        )
        .add_systems(
            Update,
            // Every block of the frame changed, and the frame not emptied yet.
            lying::wake
                .in_set(ServerSet::Intents)
                .after(crate::edit::settle_edits)
                .before(system::wear_tools)
                .run_if(crate::shutdown::running),
        )
        .add_systems(
            Update,
            // Once the frame is journaled and what lay beside its blocks woken, and with the tool that did the
            // work as it was: its last use is taken after.
            lying::give_blocks
                .in_set(ServerSet::Intents)
                .after(lying::wake)
                .before(system::wear_tools)
                .run_if(crate::shutdown::running),
        );
    app.add_systems(
        Update,
        // What the tick's commands and actions changed, told with the rest of the tick. Before
        // the chunk sends, which write the link's stream it reads.
        sync::send_inventories
            .in_set(ServerSet::Send)
            .before(crate::lying::tell_lying)
            .before(crate::streaming::stream_chunks)
            .run_if(crate::shutdown::running),
    );
    app.add_systems(
        PostUpdate,
        // Before the tick's commit (both queue requests to the writer), never while stopping:
        // no id is given then.
        ids::refill_item_ids
            .before(crate::world::commit_chunk_saves)
            .run_if(crate::shutdown::running),
    );
}
