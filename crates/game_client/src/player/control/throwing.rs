//! Throwing what is in hand (ADR 0091): one item at a press, the whole stack while sneaking. Only where the
//! block bar is the inventory: elsewhere the hand holds nothing of the player's.

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, Container, SlotAction, SlotRef};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, MessageSender};
use std::num::NonZeroU16;

use super::editing::SelectedBlock;
use super::hotbar::Hotbar;
use crate::input::{Actions, action};
use crate::net::inventory::InventoryMirror;

/// What throwing from the place `slot` of the inventory asks of the server, if anything is there.
fn throw(mirror: &InventoryMirror, slot: u16, whole: bool) -> Option<SlotAction> {
    let from = mirror.seen(SlotRef {
        container: Container::Player,
        slot,
    })?;
    let count = if whole { from.count } else { NonZeroU16::MIN };
    Some(SlotAction::Drop { from, count })
}

pub(super) fn throw_in_hand(
    actions: Actions<'_, '_>,
    selected: Res<'_, SelectedBlock>,
    hotbar: Res<'_, Hotbar>,
    mirror: Option<Res<'_, InventoryMirror>>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
) {
    if !hotbar.paid || !actions.just_pressed(action::THROW) {
        return;
    }
    let thrown = u16::try_from(selected.0)
        .ok()
        .and_then(|slot| throw(mirror.as_deref()?, slot, actions.pressed(action::SNEAK)));
    if let (Some(thrown), Ok(mut sender)) = (thrown, senders.single_mut()) {
        sender.send::<IntentChannel>(ClientIntent::Slot(thrown));
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::{ItemId, WireStack};
    use game_voxel::ItemTypeId;

    use super::*;

    #[test]
    fn one_item_goes_and_all_of_them_while_sneaking() {
        let stack = WireStack {
            item: ItemId::new(4).unwrap(),
            kind: ItemTypeId(2),
            count: NonZeroU16::new(9).unwrap(),
            wear: 0,
            mark: 0,
        };
        let mirror = InventoryMirror::with(6, [(1, stack)]);
        for (whole, thrown) in [(false, 1), (true, 9)] {
            assert!(matches!(
                throw(&mirror, 1, whole),
                Some(SlotAction::Drop { from, count })
                    if from.revision == 6 && from.count.get() == 9 && count.get() == thrown
            ));
        }
        assert_eq!(throw(&mirror, 0, true), None);
    }
}
