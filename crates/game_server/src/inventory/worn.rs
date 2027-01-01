//! What a player wears: the slots of its inventory from [`FIRST_WORN_SLOT`] on, one for each of those that the
//! packs declare (`game_content::worn`). They are saved, thrown, left at death and set aside with the rest, and
//! nothing is made, paid or sorted with them ([`Inventory::iter`]).
//!
//! The number of a slot is only good for the content that gave it, and none is saved: an item names the slot it
//! is worn in, so what a change of packs moved is put back where it belongs ([`settle`]), as is what became
//! another item. What is worn nowhere any more goes to the inventory; with no room there it waits, gives
//! nothing, and is tried again when the inventory changes.
//!
//! What a player asks that would put something on or take something off is asked of the mods' scripts before
//! ([`WornJudge`]), and what is worn otherwise than before is told once a frame, whatever did it ([`tell_worn`]).
//!
//! The others are told which items a player wears, for them to draw ([`show_worn`]).
//!
//! What is worn takes its share of the harms its player takes (`durability`, `costs: (harmed: ...)`).

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::items::{HeldItems, ItemRegistry};
use game_content::screens::MAX_WORN_SLOTS;
use game_net::PlayerWorn;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, Stack as SavedStack};
use game_protocol::{BoundedList, FIRST_WORN_SLOT, ItemId, MAX_WORN, PlayerId};
use game_sim::{Items, PlayModes, PlayerMode, Tick, VoxelWorld};

use super::{
    Draws, HeldStack, Improves, Inventory, InventoryLimits, ItemSystem, SelectedSlot, actions,
};
use crate::gauges::{BodyRules, GivenKinds, ItemsGive, Struck};
use crate::gaze::{GazeLimits, is_turn};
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

/// What `inventory` holds where it is worn, each with its slot.
pub(crate) fn in_their_places<'a>(
    inventory: &'a Inventory,
    worn: &HeldItems,
) -> impl Iterator<Item = (u16, &'a HeldStack)> {
    (inventory.worn())
        .filter(move |&at| in_place(worn, at))
        .map(|(number, held)| (FIRST_WORN_SLOT.saturating_add(number), held))
}

/// An item a player is about to put on, or to take off.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wearing<'a> {
    pub player: PlayerId,
    pub item: &'a str,
    /// The slot's name, `pack:name`.
    pub place: &'a str,
    /// Which slot of the inventory that is, from 0.
    pub slot: u16,
    /// The one of the same inventory it comes from: `None` for what is taken off or comes from elsewhere.
    pub from: Option<u16>,
    pub put_on: bool,
    /// All that the player holds, before anything is done.
    pub inventory: &'a Inventory,
}

/// Who else is asked before a player puts something on or takes it off: the mods' scripts, which may refuse it.
pub(crate) trait LetsWear: Send + Sync {
    /// Whether what `wearing` describes may be done. `world` is as it stands, to be read: it is given back as
    /// it was.
    fn lets_wear(&mut self, world: &mut VoxelWorld, wearing: &Wearing<'_>) -> bool;
}

/// The one asked, if there is one.
#[derive(Resource, Default)]
pub(crate) struct WornJudge(pub Option<Box<dyn LetsWear>>);

/// An item that some operations put on or take off.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct WornChange {
    item: String,
    slot: u16,
    from: Option<u16>,
    put_on: bool,
}

/// What `ops` put on and take off: what `after` holds where it is worn and `before` did not, and the other way
/// round, what is taken off first. One that goes from a slot to another where it is worn too stays on.
pub(super) fn worn_changes(
    (before, after): (&Inventory, &Inventory),
    (ops, owner): (&[ItemOp], ItemOwner),
    worn: &HeldItems,
) -> Vec<WornChange> {
    let mut changes = Vec::new();
    for (one, other, put_on) in [(before, after, false), (after, before, true)] {
        for (slot, held) in in_their_places(one, worn) {
            let mut there = in_their_places(other, worn);
            if there.any(|(_, there)| there.item == held.item && there.name == held.name) {
                continue;
            }
            changes.push(WornChange {
                item: held.name.clone(),
                slot,
                from: if put_on {
                    came_from(ops, ItemSlot { owner, slot })
                } else {
                    None
                },
                put_on,
            });
        }
    }
    changes
}

/// The slot of the same owner that what `ops` leave in `into` comes from.
fn came_from(ops: &[ItemOp], into: ItemSlot) -> Option<u16> {
    let from = ops.iter().rev().find_map(|op| match op {
        ItemOp::Move { from, to } | ItemOp::Split { from, to, .. } if *to == into => Some(from.at),
        ItemOp::Swap { a, b } if b.at == into => Some(a.at),
        ItemOp::Swap { a, b } if a.at == into => Some(b.at),
        _ => None,
    })?;
    (from.owner == into.owner).then_some(from.slot)
}

/// Whether `ask` lets `player`, who holds `inventory`, do all of `changes`: the first refusal keeps them all.
fn all_let(
    changes: &[WornChange],
    (player, inventory): (PlayerId, &Inventory),
    worn: &HeldItems,
    mut ask: impl FnMut(&Wearing<'_>) -> bool,
) -> bool {
    changes.iter().all(|change| {
        // Only what is worn somewhere is ever put on or taken off.
        worn.worn_in(&change.item).is_none_or(|place| {
            ask(&Wearing {
                player,
                item: &change.item,
                place,
                slot: change.slot,
                from: change.from,
                put_on: change.put_on,
                inventory,
            })
        })
    })
}

/// Somebody hears [`WornChanged`]: without it, nothing looks at what is worn.
#[derive(Resource, Default)]
pub(crate) struct WornHeard;

/// On a player: what it wore when that was last told, by slot, each with its item's name.
#[derive(Component, Default)]
pub(super) struct WornKnown(BTreeMap<u16, (ItemId, String)>);

/// The player `player` wears something it did not wear, or no longer wears something, whatever did it.
#[derive(Event, Clone, PartialEq, Eq, Debug)]
pub(crate) struct WornChanged {
    pub player: Entity,
    pub item: String,
    /// The slot's name, `pack:name`.
    pub place: String,
    /// Which slot of the inventory, from 0.
    pub slot: u16,
    pub on: bool,
}

/// Each player whose inventory changed, with what it was known to wear.
type ToTell<'a> = (Entity, &'a Inventory, Option<&'a mut WornKnown>);

/// Says what each player whose inventory changed wears otherwise than when this last ran: what is taken off first.
/// Nothing of what one comes into the world with.
pub(super) fn tell_worn(
    worn: Option<Res<'_, WornItems>>,
    mut players: Query<'_, '_, ToTell<'_>, Changed<Inventory>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(worn) = worn else {
        return;
    };
    for (player, inventory, known) in &mut players {
        let now: BTreeMap<u16, (ItemId, String)> = in_their_places(inventory, &worn.0)
            .map(|(slot, held)| (slot, (held.item, held.name.clone())))
            .collect();
        let Some(mut known) = known else {
            commands.entity(player).try_insert(WornKnown(now));
            continue;
        };
        if known.0 == now {
            continue;
        }
        for (one, other, on) in [(&known.0, &now, false), (&now, &known.0, true)] {
            for (&slot, held) in one {
                if other.values().any(|there| there == held) {
                    continue;
                }
                let Some(place) = worn.0.worn_in(&held.1) else {
                    continue;
                };
                commands.trigger(WornChanged {
                    player,
                    item: held.1.clone(),
                    place: place.to_owned(),
                    slot,
                    on,
                });
            }
        }
        known.0 = now;
    }
}

/// On a player: its inventory changed since the others were told what it wears.
#[derive(Component, Default, Debug)]
#[require(PlayerWorn)]
pub struct WornToShow(bool);

/// Tells the others which items each player wears, those in their places alone, at that player's turn, as for what
/// is in its hand (`crate::gaze`): changing clothes at every message is seen no more often than turning one's head.
/// Nothing is looked at while an inventory stays as it is.
pub(super) fn show_worn(
    tick: Res<'_, Tick>,
    limits: Res<'_, GazeLimits>,
    (items, worn): (Option<Res<'_, Items>>, Option<Res<'_, WornItems>>),
    mut players: Query<'_, '_, (Entity, Ref<'_, Inventory>, &mut WornToShow, &mut PlayerWorn)>,
) {
    let (Some(items), Some(worn)) = (items, worn) else {
        return;
    };
    for (player, inventory, mut to_show, mut shown) in &mut players {
        if inventory.is_changed() {
            to_show.0 = true;
        }
        if !to_show.0 || !is_turn(player, *tick, limits.every) {
            continue;
        }
        to_show.0 = false;
        let numbers = in_their_places(&inventory, &worn.0)
            .filter_map(|(_, held)| items.0.id_of(&held.name))
            // The content has no more slots than that.
            .take(MAX_WORN)
            .collect();
        shown.set_if_neq(PlayerWorn {
            items: BoundedList::new(numbers).unwrap_or_default(),
        });
    }
}

/// The statuses that the items of `inventory` give: the one in the slot `selected`, if one is said, and those
/// worn, and what these carry. Nothing for one that is worn out, as it mines nothing either.
pub(crate) fn given_by(
    (inventory, selected): (&Inventory, Option<SelectedSlot>),
    items: &ItemRegistry,
    (given, worn, improves): (&GivenKinds, Option<&WornItems>, Option<&Improves>),
) -> ItemsGive {
    let serves = |held: &&HeldStack| {
        let kind = items.id_of(&held.name).and_then(|id| items.get(id));
        kind.is_some_and(|kind| !kind.is_worn_out(held.wear))
    };
    let carries = |held: &HeldStack| {
        let carried = improves.map(|improves| improves.of(held, items).gives);
        carried.unwrap_or_default()
    };
    let in_hand = (selected.and_then(|slot| inventory.get(slot.0))).filter(serves);
    let on = (inventory.worn())
        .filter(|&at| worn.is_some_and(|worn| in_place(&worn.0, at)))
        .map(|(_, held)| held)
        .filter(serves);
    let mut gives = Vec::new();
    if let Some(held) = in_hand {
        gives.extend_from_slice(given.held(&held.name));
        // What is made to be worn gives what it carries where it is worn alone.
        if worn.is_none_or(|worn| worn.0.worn_in(&held.name).is_none()) {
            gives.extend(carries(held));
        }
    }
    for held in on {
        gives.extend_from_slice(given.worn(&held.name));
        gives.extend(carries(held));
    }
    ItemsGive::of(gives)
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
    /// place of what is in the first of them. Whether it was: not when it is another stack, is worn nowhere,
    /// when what it takes the place of has nowhere to go, or when `ask` refuses what that would change.
    pub(crate) fn put_on(
        &mut self,
        player: Entity,
        (slot, item): (u16, ItemId),
        ask: impl FnMut(&Wearing<'_>) -> bool,
    ) -> bool {
        let slots = self.limits.slots;
        let (Some(worn), Some(ids)) = (&self.worn, &mut self.ids) else {
            return false;
        };
        let Ok((session, mut inventory)) = self.players.get_mut(player) else {
            return false;
        };
        let owner = ItemOwner::Player(session.player);
        if !self.saves.accepts_edits() {
            return false;
        }
        let held: &Inventory = &inventory;
        // Worked out twice: an id is taken only for what is let.
        let plan = |new_id: &mut dyn FnMut() -> Option<ItemId>| {
            putting_on(held, &worn.0, (owner, slots), (slot, item), new_id)
        };
        let Some(asked) = plan(&mut || ItemId::new(u64::MAX)) else {
            return false;
        };
        let mut after = held.clone();
        for op in &asked {
            actions::apply(&mut after, op);
        }
        let changes = worn_changes((held, &after), (&asked, owner), &worn.0);
        if !all_let(&changes, (session.player, held), &worn.0, ask) {
            return false;
        }
        let Some(ops) = plan(&mut || ids.allocate()) else {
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

impl ItemSystem<'_, '_> {
    /// Whether `ask` lets `player` do all of `changes`.
    pub(super) fn lets_wear(
        &self,
        player: Entity,
        changes: &[WornChange],
        ask: impl FnMut(&Wearing<'_>) -> bool,
    ) -> bool {
        let (Some(worn), Ok((session, inventory))) = (&self.worn, self.players.get(player)) else {
            return changes.is_empty();
        };
        all_let(changes, (session.player, inventory), &worn.0, ask)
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

/// A harm took something from a player, whoever dealt it: what it wears takes the uses that this costs, and so does
/// what it draws (`guard`).
pub(super) fn wear_by_harm(
    struck: On<'_, '_, Struck>,
    (bodies, modes): (Option<Res<'_, BodyRules>>, PlayModes<'_>),
    players: Query<'_, '_, (Option<&PlayerMode>, Option<&Draws>)>,
    mut items: ItemSystem<'_, '_>,
) {
    let Struck { player, harm } = *struck;
    let (Some(bodies), Ok((mode, draws))) = (bodies, players.get(player)) else {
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
    let slot = draws.and_then(|draws| draws.0);
    let guarded = slot.and_then(|slot| {
        let held = items.held(player, slot)?;
        let kinds = items.items.as_ref()?;
        let kind = kinds.get(kinds.id_of(&held.name)?)?;
        Some((slot, held.item, kind.durability.as_ref()?.costs.guard))
    });
    if let Some((slot, item, uses)) = guarded {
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
