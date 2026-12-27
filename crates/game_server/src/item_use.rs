//! A player uses what it holds where nothing else answers (`ClientIntent::UseItem`): the mods'
//! scripts are told ([`ItemUsed`]) and do the rest; the engine gives such a use no effect.
//!
//! The request names the last tick its client had simulated and is answered at the next one, once the
//! edits before it are applied, as an emote is. It is refused when its player is dead or may not
//! interact (ADR 0041), when it does not hold the item where items are paid for, and when the block
//! it names is out of reach or in an area that keeps it out.
//!
//! A use may cost some of the item's own (`durability`, `costs: (use: 3)`): they are taken once the
//! scripts heard of it, in the same tick, from the very stack that was used. One worn out is refused.

use bevy::log::debug;
use bevy::prelude::*;
use game_net::{PaysForBlocks, PlayerAction};
use game_protocol::ItemId;
use game_sim::{Bodies, BodyState, Items, SimPos, TICK_HZ, Tick};
use game_voxel::{BlockPos, ItemTypeId};
use lightyear::prelude::ControlledBy;

use crate::commands::{Rights, ServerRights};
use crate::consuming::Consumes;
use crate::edit::{edit_rights, is_ahead, reaches};
use crate::gauges::Dead;
use crate::inventory::{Inventory, ItemSystem, SelectedSlot};
use crate::lying::LyingTurn;
use crate::protected::Areas;
use crate::session::{Placing, SessionPlayer};

/// Ticks between two uses of a player answered: one asked sooner waits.
const BETWEEN_USES: u32 = TICK_HZ / 5;

/// On a player: the last use its client asked for.
#[derive(Component, Default, Debug)]
pub(crate) struct UsingItem {
    /// Not answered yet, and its client's tick.
    pending: Option<(Tick, ItemTypeId, Option<BlockPos>)>,
    /// The tick the last one was answered.
    answered: Option<Tick>,
    /// What the last one answered costs, until it is taken.
    owed: Option<Owed>,
    /// The requests refused so far.
    refused: u32,
}

/// Uses to take from one stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Owed {
    slot: u16,
    item: ItemId,
    uses: u16,
}

impl UsingItem {
    /// It takes the place of the last one asked: constant work, and memory, a message.
    pub(crate) fn ask(&mut self, tick: Tick, item: ItemTypeId, at: Option<BlockPos>) {
        self.pending = Some((tick, item, at));
    }

    fn is_due(&self, now: Tick) -> bool {
        self.pending.is_some_and(|(tick, ..)| {
            let soon = (self.answered)
                .is_some_and(|answered| now.0.wrapping_sub(answered.0) < BETWEEN_USES);
            tick != now && !is_ahead(tick, now) && !soon
        })
    }
}

/// The player `player` used `item` on the block at `at`, or on none.
#[derive(Event, Debug)]
pub(crate) struct ItemUsed {
    pub player: Entity,
    pub item: String,
    pub at: Option<BlockPos>,
}

/// After what a player consumes, before what reads what it did.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Uses;

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, UsingItem>()
        .add_systems(
            FixedPostUpdate,
            (answer_uses, take_owed)
                .chain()
                .in_set(Uses)
                .after(Consumes)
                .before(LyingTurn)
                .run_if(crate::shutdown::running),
        );
}

type User = (
    Entity,
    &'static mut UsingItem,
    &'static mut PlayerAction,
    &'static SimPos,
    Option<&'static BodyState>,
    &'static SessionPlayer,
    Option<&'static ControlledBy>,
    Option<&'static Inventory>,
    Option<&'static SelectedSlot>,
    Has<PaysForBlocks>,
    Has<Dead>,
);

fn answer_uses(
    tick: Res<'_, Tick>,
    kinds: Option<Res<'_, Items>>,
    bodies: Res<'_, Bodies>,
    areas: Option<Res<'_, Areas>>,
    server: Option<Res<'_, ServerRights>>,
    rights: Query<'_, '_, &Rights>,
    mut players: Query<'_, '_, User, Without<Placing>>,
    mut commands: Commands<'_, '_>,
) {
    let now = *tick;
    for (player, mut using, mut action, pos, body, session, link, inventory, slot, pays, dead) in
        &mut players
    {
        // Read first: a mutable access marks it changed.
        if !using.is_due(now) {
            continue;
        }
        let Some((_, kind, at)) = using.pending.take() else {
            continue;
        };
        using.answered = Some(now);
        let used = (|| {
            if dead {
                return Err("its player is dead");
            }
            let rights = link.and_then(|link| rights.get(link.owner).ok());
            if !edit_rights(server.as_deref(), rights).1 {
                return Err("its player may not interact");
            }
            let item = (kinds.as_deref())
                .and_then(|kinds| kinds.get(kind))
                .ok_or("no such item")?;
            let owed = if pays {
                let slot = slot.map_or(0, |slot| slot.0);
                let held = (inventory.and_then(|inventory| inventory.get(slot)))
                    .filter(|held| held.name == item.name)
                    .ok_or("its player holds none")?;
                let uses = (item.durability.as_ref()).map_or(0, |wears| wears.costs.told);
                if uses > 0 && item.is_worn_out(held.wear) {
                    return Err("it is worn out");
                }
                let item = held.item;
                (uses > 0).then_some(Owed { slot, item, uses })
            } else {
                None
            };
            if let Some(at) = at {
                if !reaches(pos.0, &bodies.of(body), at) {
                    return Err("the block is out of reach");
                }
                let kept = (areas.as_deref())
                    .is_some_and(|areas| areas.forbids(Some(session.player), at, true));
                if kept {
                    return Err("the block is in an area that keeps it out");
                }
            }
            Ok((item.name.clone(), owed))
        })();
        match used {
            Ok((item, owed)) => {
                using.owed = owed;
                // The others see the hand move (ADR 0074).
                action.used = action.used.wrapping_add(1);
                commands.trigger(ItemUsed { player, item, at });
            }
            Err(reason) => {
                using.refused = using.refused.saturating_add(1);
                debug!(?player, reason, "an item not used");
            }
        }
    }
}

/// Takes what the uses just answered cost: after the scripts heard of them, so that a script reads the
/// stack as it was used.
fn take_owed(mut players: Query<'_, '_, (Entity, &mut UsingItem)>, mut items: ItemSystem<'_, '_>) {
    for (player, mut using) in &mut players {
        // Read first: a mutable access marks it changed.
        if using.owed.is_none() {
            continue;
        }
        if let Some(Owed { slot, item, uses }) = using.owed.take() {
            items.take_uses(player, (slot, item), uses);
        }
    }
}

#[cfg(test)]
mod tests;
