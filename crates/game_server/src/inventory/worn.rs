//! What a player wears: the slots of its inventory from [`FIRST_WORN_SLOT`] on, one for each of those that the
//! packs declare (`game_content::worn`). They are saved, thrown, left at death and set aside with the rest, and
//! nothing is made, paid or sorted with them ([`Inventory::iter`]).
//!
//! The number of a slot is only good for the content that gave it, and none is saved: an item names the slot it
//! is worn in, so what a change of packs moved is put back where it belongs ([`settle`]), as is what became
//! another item. What is worn nowhere any more goes to the inventory; with no room there it waits, gives
//! nothing, and is tried again when the inventory changes.
//!
//! What is worn takes its share of the harms its player takes (`durability`, `costs: (harmed: ...)`).

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::items::{HeldItems, ItemRegistry};
use game_content::worn::MAX_WORN_SLOTS;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack as SavedStack};
use game_protocol::{FIRST_WORN_SLOT, ItemId};
use game_sim::{PlayModes, PlayerMode};

use super::{HeldStack, Inventory, InventoryLimits, ItemSystem, SelectedSlot, actions};
use crate::gauges::{BodyRules, GivenKinds, ItemsGive, Struck};
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

/// Where the items are worn, and what those do.
#[derive(Resource, Clone, Default, Debug)]
pub(crate) struct WornItems(pub Arc<HeldItems>);

/// Whether `held`, in the slot `number`, is where it is worn.
fn in_place(worn: &HeldItems, (number, held): (u16, &HeldStack)) -> bool {
    held.quantity == NonZeroU16::MIN
        && (worn.places_of(&held.name)).is_some_and(|places| places.contains(&number))
}

/// The statuses that the items of `inventory` give: the one in the slot `selected`, if one is said, and those
/// worn. Nothing for one that is worn out, as it mines nothing either.
pub(crate) fn given_by(
    (inventory, selected): (&Inventory, Option<SelectedSlot>),
    items: &ItemRegistry,
    (given, worn): (&GivenKinds, Option<&WornItems>),
) -> ItemsGive {
    let serves = |held: &&HeldStack| {
        let kind = items.id_of(&held.name).and_then(|id| items.get(id));
        kind.is_some_and(|kind| !kind.is_worn_out(held.wear))
    };
    let in_hand = (selected.and_then(|slot| inventory.get(slot.0)))
        .filter(serves)
        .map(|held| given.held(&held.name));
    let on = (inventory.worn())
        .filter(|&at| worn.is_some_and(|worn| in_place(&worn.0, at)))
        .map(|(_, held)| held)
        .filter(serves)
        .map(|held| given.worn(&held.name));
    ItemsGive::of(in_hand.into_iter().chain(on).flatten().copied())
}

/// Puts back where it is worn each stack of `inventory`, which is `owner`'s, that lies in another of these slots,
/// the free ones of its inventory being those below `slots`. Whether something moved.
pub(crate) fn settle(
    inventory: &mut Inventory,
    worn: &HeldItems,
    (owner, slots): (ItemOwner, u16),
    saves: &mut ChunkSaves,
) -> bool {
    let strays = |inventory: &Inventory| -> Vec<u16> {
        let astray = inventory.worn().filter(|&at| !in_place(worn, at));
        astray.map(|(number, _)| number).collect()
    };
    let found = strays(inventory);
    if found.is_empty() || !saves.accepts_edits() {
        return false;
    }
    let mut moved = false;
    'strays: for number in found {
        // One stack at least is in its place for good after each exchange.
        for _ in 0..=MAX_WORN_SLOTS {
            let Some(op) = home(inventory, worn, (number, owner, slots)) else {
                break;
            };
            if !saves.record_item_op(op.clone()) {
                break 'strays;
            }
            actions::apply(inventory, &op);
            moved = true;
        }
    }
    if moved {
        inventory.revision = inventory.revision.wrapping_add(1);
    }
    moved
}

/// What puts the stack of the slot `number` where it belongs: in a free slot where it is worn, or in the place of
/// another that is not in its own, or in the inventory. `None` when it is in its place, or has none.
fn home(
    inventory: &Inventory,
    worn: &HeldItems,
    (number, owner, slots): (u16, ItemOwner, u16),
) -> Option<ItemOp> {
    let at = |slot| ItemSlot { owner, slot };
    let slot_of = |number: u16| FIRST_WORN_SLOT.saturating_add(number);
    let stack = |slot: u16, held: &HeldStack| SavedStack {
        item: held.item,
        at: at(slot),
        quantity: held.quantity,
    };
    let held = inventory.get(slot_of(number))?;
    if in_place(worn, (number, held)) {
        return None;
    }
    let from = stack(slot_of(number), held);
    let places = (worn.places_of(&held.name))
        .filter(|_| held.quantity == NonZeroU16::MIN)
        .unwrap_or_default();
    let free = (places.clone()).find(|&place| inventory.get(slot_of(place)).is_none());
    if let Some(place) = free {
        let to = at(slot_of(place));
        return Some(ItemOp::Move { from, to });
    }
    let other = places.into_iter().find_map(|place| {
        let there = inventory.get(slot_of(place))?;
        (!in_place(worn, (place, there))).then(|| stack(slot_of(place), there))
    });
    if let Some(b) = other {
        return Some(ItemOp::Swap { a: from, b });
    }
    let to = at(inventory.free_slot(slots)?);
    Some(ItemOp::Move { from, to })
}

/// Its inventory changed while the world saved nothing: what it wears is put in place once it does.
#[derive(Component)]
pub(super) struct Unsettled;

/// Each player whose inventory changed, or could not be settled when it did.
type ToSettle<'a> = (Entity, &'a SessionPlayer, &'a mut Inventory, Has<Unsettled>);

/// [`settle`] for each player whose inventory changed: what it wears became another item, or came back from what
/// it had set aside under other packs.
pub(super) fn put_in_place(
    worn: Option<Res<'_, WornItems>>,
    limits: Res<'_, InventoryLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut players: Query<'_, '_, ToSettle<'_>, Or<(Changed<Inventory>, With<Unsettled>)>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(worn) = worn else {
        return;
    };
    let saving = saves.accepts_edits();
    for (player, session, mut inventory, waits) in &mut players {
        if !saving {
            if !waits {
                commands.entity(player).try_insert(Unsettled);
            }
            continue;
        }
        if waits {
            commands.entity(player).try_remove::<Unsettled>();
        }
        // Marked changed only when something moved: what waits for room would be tried again for ever.
        let whose = (ItemOwner::Player(session.player), limits.slots);
        let held = inventory.bypass_change_detection();
        if settle(held, &worn.0, whose, saves.bypass_change_detection()) {
            inventory.set_changed();
            saves.set_changed();
        }
    }
}

impl ItemSystem<'_, '_> {
    /// One of the stack `item`, in the slot `slot` of `player`, is put on: in a free slot where it is worn, or in
    /// place of what is in the first of them. Whether it was: not when it is another stack, is worn nowhere, or
    /// when what it takes the place of has nowhere to go.
    pub(crate) fn put_on(&mut self, player: Entity, (slot, item): (u16, ItemId)) -> bool {
        let slots = self.limits.slots;
        let (Some(worn), Some(ids)) = (&self.worn, &mut self.ids) else {
            return false;
        };
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return false;
        };
        let owner = ItemOwner::Player(session.player);
        let ops = putting_on(&inventory, &worn.0, (owner, slots), (slot, item), || {
            ids.allocate()
        });
        let Some(ops) = ops.filter(|_| self.saves.accepts_edits()) else {
            return false;
        };
        for op in ops {
            // Never refused here: the saves accept edits, and only a reply halts them.
            if !self.saves.record_item_op(op.clone()) {
                return false;
            }
            actions::apply(&mut inventory, &op);
        }
        inventory.revision = inventory.revision.wrapping_add(1);
        true
    }
}

fn putting_on(
    inventory: &Inventory,
    worn: &HeldItems,
    (owner, slots): (ItemOwner, u16),
    (slot, item): (u16, ItemId),
    new_id: impl FnOnce() -> Option<ItemId>,
) -> Option<Vec<ItemOp>> {
    let at = |slot| ItemSlot { owner, slot };
    // What is worn already is not put on.
    let held = (inventory.get(slot)).filter(|held| held.item == item && slot < FIRST_WORN_SLOT)?;
    let places = worn.places_of(&held.name)?;
    let from = SavedStack {
        item,
        at: at(slot),
        quantity: held.quantity,
    };
    let mut places = places.map(|number| FIRST_WORN_SLOT.saturating_add(number));
    let first = places.clone().next()?;
    let free = places.find(|&place| inventory.get(place).is_none());
    let to = at(free.unwrap_or(first));
    let there = (inventory.get(to.slot)).map(|there| SavedStack {
        item: there.item,
        at: to,
        quantity: there.quantity,
    });
    let alone = held.quantity == NonZeroU16::MIN;
    Some(match there {
        None if alone => vec![ItemOp::Move { from, to }],
        Some(b) if alone => vec![ItemOp::Swap { a: from, b }],
        there => {
            let mut ops = Vec::new();
            if let Some(there) = there {
                let to = at(inventory.free_slot(slots)?);
                ops.push(ItemOp::Move { from: there, to });
            }
            ops.push(ItemOp::Split {
                from,
                count: NonZeroU16::MIN,
                into: new_id()?,
                to,
            });
            ops
        }
    })
}

/// A harm took something from a player, whoever dealt it: what it wears takes the uses that this costs.
pub(super) fn wear_by_harm(
    struck: On<'_, '_, Struck>,
    (bodies, modes): (Option<Res<'_, BodyRules>>, PlayModes<'_>),
    players: Query<'_, '_, Option<&PlayerMode>>,
    mut items: ItemSystem<'_, '_>,
) {
    let Struck { player, harm } = *struck;
    let (Some(bodies), Ok(mode)) = (bodies, players.get(player)) else {
        return;
    };
    if modes.rules(mode).free_items {
        return;
    }
    for (slot, item, uses) in items.worn_by(player, |costs| {
        bodies.touch.nearest(harm, |name| costs.get(name).copied())
    }) {
        items.take_uses(player, (slot, item), uses);
    }
}

impl ItemSystem<'_, '_> {
    /// Each stack that `player` wears in its place and that `cost` finds a cost for, in what the harms cost its
    /// item: its slot, which it is, and how many uses.
    fn worn_by(
        &self,
        player: Entity,
        cost: impl Fn(&BTreeMap<String, u16>) -> Option<u16>,
    ) -> Vec<(u16, ItemId, u16)> {
        let (Some(items), Some(worn), Ok((_, inventory))) =
            (&self.items, &self.worn, self.players.get(player))
        else {
            return Vec::new();
        };
        (inventory.worn())
            .filter(|&at| in_place(&worn.0, at))
            .filter_map(|(number, held)| {
                let kind = items.id_of(&held.name).and_then(|id| items.get(id))?;
                let uses = cost(&kind.durability.as_ref()?.costs.harmed)?;
                let slot = FIRST_WORN_SLOT.saturating_add(number);
                Some((slot, held.item, uses))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
