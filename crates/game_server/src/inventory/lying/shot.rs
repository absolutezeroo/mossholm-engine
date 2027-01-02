//! A stack that is thrown to fly (ADR 0106): what a player takes to throw, how it leaves them, and where it lies once it
//! has flown. Each step is an operation of its tick's batch (INV-23): between the two, the world has the stack in the
//! chunk its thrower stood in, where nobody finds it until it is known where it ends.

use std::num::NonZeroU16;

use bevy::prelude::*;
use game_persistence::{ItemOp, ItemOwner, ItemSlot, LyingPlace, RealmId, Stack as SavedStack};
use game_protocol::{ItemId, LyingId, PlayerId};
use game_sim::{LyingBody, VoxelWorld};
use game_voxel::{ItemTypeId, SubBlockPos};

use super::super::actions::{Sides, apply, apply_across};
use super::super::improved::is_improved;
use super::super::opened::{inside_of, put_back};
use super::super::system::ItemSystem;
use super::super::{HeldStack, Inventory, in_their_places};
use super::{Floor, place_of};
use crate::lying::{LyingSlot, LyingSource, Stuck};

/// One of what a player carries or wears that it may throw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Ammunition {
    pub kind: ItemTypeId,
    /// The worn stack that it is in, by its slot, if it is in one.
    holder: Option<(u16, ItemId)>,
    slot: u16,
    item: ItemId,
}

impl Ammunition {
    /// The slot of its player that it leaves, or that of the worn stack it is in.
    pub(crate) fn leaves_slot(&self) -> u16 {
        self.holder.map_or(self.slot, |(slot, _)| slot)
    }
}

/// A stack of one that flies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Aloft {
    realm: RealmId,
    /// Its place in the chunk it was thrown from.
    at: LyingSlot,
    item: ItemId,
    /// Where it lies if it can lie nowhere else.
    from: SubBlockPos,
}

/// The order in which what is carried is looked through: beside the hand, then by slot.
fn beside_first(hand: u16, slot: u16) -> (bool, u16) {
    (hand.abs_diff(slot) != 1, slot)
}

impl Floor<'_> {
    /// The ticks that the stack in `at` lies there, if it goes by itself.
    fn lifetime_in(&self, (chunk, slot): LyingSlot) -> Option<u64> {
        let held = self.stacks.get(&chunk)?.get(slot)?;
        self.lifetime(&held.name, self.limits.lifetime)
    }
}

impl ItemSystem<'_, '_> {
    /// The stack in the hand of `player`, its slot `hand`, to be thrown itself.
    pub(crate) fn in_hand(&self, player: Entity, hand: u16) -> Option<Ammunition> {
        let held = self
            .held(player, hand)
            .filter(|held| !held.holds_stacks())?;
        Some(Ammunition {
            kind: self.items.as_ref()?.id_of(&held.name)?,
            holder: None,
            slot: hand,
            item: held.item,
        })
    }

    /// What `player`, whose hand is the slot `hand`, takes to throw of what `takes` lets: beside its hand first, then in
    /// the order of its slots, then in what it wears that supplies it.
    pub(crate) fn ammunition(
        &self,
        player: Entity,
        hand: u16,
        takes: impl Fn(ItemTypeId) -> bool,
    ) -> Option<Ammunition> {
        let items = self.items.as_ref()?;
        let (_, inventory) = self.players.get(player).ok()?;
        let fits = |held: &HeldStack| {
            let kind = items.id_of(&held.name).filter(|&kind| takes(kind))?;
            (!held.holds_stacks()).then_some(kind)
        };
        let carried = inventory.iter().filter_map(|(slot, held)| {
            let one = Ammunition {
                kind: fits(held)?,
                holder: None,
                slot,
                item: held.item,
            };
            Some((beside_first(hand, slot), one))
        });
        if let Some((_, found)) = carried.min_by_key(|(order, _)| *order) {
            return Some(found);
        }
        let (worn, holders) = (self.worn.as_ref()?, self.holders.as_ref()?);
        in_their_places(inventory, &worn.0)
            .filter(|(_, held)| holders.0.supplies(&held.name))
            .find_map(|(at, held)| {
                held.inside
                    .iter()
                    .flat_map(|inside| inside.iter())
                    .find_map(|(&slot, one)| {
                        Some(Ammunition {
                            kind: fits(one)?,
                            holder: Some((at, held.item)),
                            slot,
                            item: one.item,
                        })
                    })
            })
    }

    /// Whether something improves `what`, of `player`.
    pub(crate) fn is_improved(&self, player: Entity, what: &Ammunition) -> bool {
        let found = self.inventory_of(player).and_then(|inventory| {
            let Some((slot, _)) = what.holder else {
                return inventory.get(what.slot);
            };
            let inside = inventory.get(slot)?.inside.as_ref()?;
            inside
                .iter()
                .find_map(|(&at, held)| (at == what.slot).then_some(held))
        });
        (found.zip(self.items.as_ref()))
            .is_some_and(|(held, items)| is_improved(held.data.as_ref(), &items.0))
    }

    /// Whether a stack thrown from `from` of `realm` has where to lie meanwhile: asked before it is worn by it, since what refuses
    /// that takes nothing.
    pub(crate) fn has_place(&mut self, realm: RealmId, from: SubBlockPos) -> bool {
        let (Some(items), Some(mut floor)) = (&self.items, self.ground.open(realm)) else {
            return false;
        };
        let chunk = LyingBody::still(from).cell().chunk();
        floor.slot(chunk, items, &mut self.saves).is_some()
    }

    /// One of `what` leaves `player`, whose eyes are at `from`. `keeps`: it may lie somewhere once it has flown; else it is no
    /// more. Why not, in words, having done nothing.
    pub(crate) fn leaves(
        &mut self,
        player: Entity,
        what: &Ammunition,
        (from, keeps): (SubBlockPos, bool),
    ) -> Result<Option<Aloft>, &'static str> {
        if !self.saves.accepts_edits() {
            return Err("it could not be saved");
        }
        let realm = self.realm_of(player);
        let (Some(items), Some(ids)) = (&self.items, &mut self.ids) else {
            return Err("the server has no items");
        };
        let (session, mut inventory) =
            (self.players.get_mut(player)).map_err(|_| "its player holds nothing")?;
        let own = ItemOwner::Player(session.player);
        // Out of what it wears, as out of a container: a copy, put back once it is done.
        let mut inside = match what.holder {
            Some(at) => Some(inside_of(&inventory, at).ok_or("its holder is gone")?),
            None => None,
        };
        let owner = what.holder.map_or(own, |(_, item)| ItemOwner::Item(item));
        let stacks: &mut Inventory = inside.as_mut().unwrap_or(&mut inventory);
        let held = (stacks.get(what.slot))
            .filter(|held| held.item == what.item && !held.holds_stacks())
            .ok_or("its stack is gone")?;
        let stack = SavedStack {
            item: held.item,
            at: ItemSlot {
                owner,
                slot: what.slot,
            },
            quantity: held.quantity,
        };
        let body = LyingBody::still(from);
        let chunk = body.cell().chunk();
        let mut floor = self.ground.open(realm).filter(|_| keeps);
        let (op, aloft) = if keeps {
            let floor = floor.as_mut().ok_or("nothing lies in this world")?;
            let to = (floor.slot(chunk, items, &mut self.saves))
                .ok_or("too many stacks lie around its player")?;
            let last = stack.quantity == NonZeroU16::MIN;
            let into = if last {
                stack.item
            } else {
                ids.allocate().ok_or("the server ran out of item ids")?
            };
            let op = if last {
                ItemOp::Move { from: stack, to }
            } else {
                ItemOp::Split {
                    from: stack,
                    count: NonZeroU16::MIN,
                    into,
                    to,
                }
            };
            let aloft = Aloft {
                realm,
                at: (chunk, to.slot),
                item: into,
                from,
            };
            (op, Some(aloft))
        } else {
            let op = ItemOp::Destroy {
                from: stack,
                count: NonZeroU16::MIN,
            };
            (op, None)
        };
        let recorded = if what.holder.is_some() {
            self.saves.record_inside(op.clone(), session.player)
        } else {
            self.saves.record_item_op(op.clone())
        };
        if !recorded {
            return Err("it could not be saved");
        }
        match (&aloft, floor.as_mut()) {
            (Some(aloft), Some(floor)) => {
                let mut sides = Sides {
                    own: (owner, &mut *stacks),
                    other: None,
                    ground: Some((ItemOwner::Lying(realm, chunk), floor.inventory(chunk))),
                };
                apply_across(&mut sides, &op);
                floor.lying.flies(aloft.at, aloft.item);
                let left = floor.lifetime_in(aloft.at);
                let place = LyingPlace {
                    at: from,
                    left,
                    gathered: None,
                };
                self.saves
                    .of_mut(realm)
                    .record_lying(chunk, aloft.item, place);
            }
            _ => apply(stacks, &op),
        }
        if let (Some(inside), Some((_, holder))) = (inside, what.holder) {
            put_back(&mut inventory, holder, inside.stacks);
        }
        inventory.revision = inventory.revision.wrapping_add(1);
        Ok(aloft)
    }

    /// The stack `aloft`, thrown by `thrower`, has flown and lies as `body` says, `stuck` if it is: in the chunk that is, if
    /// that one is loaded and has room, else where it was thrown from. Nothing when its chunk left the memory meanwhile:
    /// it lies there. Its number among what lies.
    pub(crate) fn lands(
        &mut self,
        aloft: &Aloft,
        (body, stuck): (LyingBody, Option<Stuck>),
        thrower: PlayerId,
        world: &VoxelWorld,
    ) -> Option<LyingId> {
        let (Some(items), Some(mut floor)) = (&self.items, self.ground.open(aloft.realm)) else {
            return None;
        };
        if !floor.lying.is_flying(aloft.at, aloft.item) {
            return None;
        }
        let (chunk, slot) = aloft.at;
        floor.lying.landed(aloft.at);
        let to = body.cell().chunk();
        let mut there = (to == chunk).then_some((chunk, slot));
        if there.is_none() && world.chunk(to).is_some() {
            let place = floor.slot(to, items, &mut self.saves);
            there = place.and_then(|place| {
                let held = floor.stacks.get(&chunk)?.get(slot)?;
                let from = SavedStack {
                    item: held.item,
                    at: place_of(aloft.realm, chunk, slot),
                    quantity: held.quantity,
                };
                let op = ItemOp::Move { from, to: place };
                if !self.saves.record_item_op(op.clone()) {
                    return None;
                }
                let mut left = floor.stacks.remove(&chunk)?;
                let mut sides = Sides {
                    own: (ItemOwner::Lying(aloft.realm, chunk), &mut left),
                    other: Some((place.owner, floor.inventory(to))),
                    ground: None,
                };
                apply_across(&mut sides, &op);
                floor.keep(chunk, left);
                Some((to, place.slot))
            });
        }
        let (at, body, stuck) = match there {
            Some(at) => (at, body, stuck),
            None => ((chunk, slot), LyingBody::still(aloft.from), None),
        };
        let lifetime = floor.lifetime_in(at);
        let source = (Some(LyingSource::Player), Some(thrower));
        floor.comes(at, (body, stuck, lifetime), source, items, &mut self.saves)
    }

    /// The stack `aloft` has flown and is no more.
    pub(crate) fn spent(&mut self, aloft: &Aloft) {
        let Some(mut floor) = self.ground.open(aloft.realm) else {
            return;
        };
        if !floor.lying.is_flying(aloft.at, aloft.item) {
            return;
        }
        let (chunk, slot) = aloft.at;
        let Some(held) = floor.stacks.get(&chunk).and_then(|there| there.get(slot)) else {
            return;
        };
        let op = ItemOp::Destroy {
            from: SavedStack {
                item: held.item,
                at: place_of(aloft.realm, chunk, slot),
                quantity: held.quantity,
            },
            count: held.quantity,
        };
        // Refused, it is where it was thrown from once the world is opened again.
        if self.saves.record_item_op(op.clone()) {
            apply(floor.inventory(chunk), &op);
            floor.tidy(chunk);
            floor.lying.landed(aloft.at);
        }
    }
}
