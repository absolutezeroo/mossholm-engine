//! The local player's inventory as the server last told it (ADR 0025): a copy, changed only by
//! the server's messages.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_protocol::{Container, UiToClient, WireStack};
use lightyear::prelude::MessageReceiver;

/// What the server last told of this player's inventory.
#[derive(Resource, Default, Clone, PartialEq, Eq, Debug)]
pub struct InventoryMirror {
    /// `None` until the server has sent it.
    revision: Option<u32>,
    stacks: BTreeMap<u16, WireStack>,
}

impl InventoryMirror {
    /// The revision of what the server last told, `None` before it told anything.
    pub fn revision(&self) -> Option<u32> {
        self.revision
    }

    /// The stack in `slot`, if any.
    pub fn get(&self, slot: u16) -> Option<&WireStack> {
        self.stacks.get(&slot)
    }

    /// Every stack, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (u16, &WireStack)> {
        self.stacks.iter().map(|(&slot, stack)| (slot, stack))
    }

    fn apply(&mut self, message: UiToClient) {
        match message {
            UiToClient::Slots {
                container: Container::Player,
                revision,
                clear,
                changes,
            } => {
                if clear {
                    self.stacks.clear();
                }
                for change in changes.as_slice() {
                    match change.stack {
                        Some(stack) => self.stacks.insert(change.slot, stack),
                        None => self.stacks.remove(&change.slot),
                    };
                }
                self.revision = Some(revision);
            }
            // A screen's container and the screens themselves (ADR 0071): the server opens
            // none yet.
            UiToClient::Slots {
                container: Container::Screen { .. },
                ..
            }
            | UiToClient::OpenScreen { .. }
            | UiToClient::ScreenValue { .. }
            | UiToClient::CloseScreen { .. } => {}
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<InventoryMirror>(app);
    // Every frame: lightyear drops unread messages in `Last`.
    app.init_resource::<InventoryMirror>().add_systems(
        Update,
        apply_inventory_messages.in_set(crate::schedule::ClientSet::Receive),
    );
}

fn apply_inventory_messages(
    mut links: Query<'_, '_, &mut MessageReceiver<UiToClient>>,
    mut mirror: ResMut<'_, InventoryMirror>,
) {
    for mut receiver in &mut links {
        for message in receiver.receive() {
            mirror.apply(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;

    use game_protocol::{BoundedList, ItemId, SlotChange};
    use game_voxel::ItemTypeId;

    use super::*;

    fn stack(count: u16) -> WireStack {
        WireStack {
            kind: ItemTypeId(0),
            item: ItemId::new(1).unwrap(),
            count: NonZeroU16::new(count).unwrap(),
            wear: 0,
        }
    }

    fn slots(revision: u32, clear: bool, changes: &[(u16, Option<u16>)]) -> UiToClient {
        let changes = changes
            .iter()
            .map(|&(slot, count)| SlotChange {
                slot,
                stack: count.map(stack),
            })
            .collect();
        UiToClient::Slots {
            container: Container::Player,
            revision,
            clear,
            changes: BoundedList::new(changes).unwrap(),
        }
    }

    fn held(mirror: &InventoryMirror) -> Vec<(u16, u16)> {
        mirror
            .iter()
            .map(|(slot, stack)| (slot, stack.count.get()))
            .collect()
    }

    #[test]
    fn the_copy_follows_what_the_server_tells_in_order() {
        let mut mirror = InventoryMirror::default();
        assert_eq!(mirror.revision(), None);
        mirror.apply(slots(0, true, &[(0, Some(1)), (3, Some(9))]));
        mirror.apply(slots(0, false, &[(5, Some(2))]));
        assert_eq!(held(&mirror), [(0, 1), (3, 9), (5, 2)]);
        mirror.apply(slots(1, false, &[(0, None), (3, Some(8))]));
        assert_eq!(
            (mirror.revision(), held(&mirror)),
            (Some(1), vec![(3, 8), (5, 2)])
        );
        // Sent whole again (a resync): nothing of the old copy stays.
        mirror.apply(slots(2, true, &[(1, Some(4))]));
        assert_eq!((mirror.revision(), held(&mirror)), (Some(2), vec![(1, 4)]));
        // A screen's container is not the player's inventory.
        mirror.apply(UiToClient::Slots {
            container: Container::Screen { session: 1 },
            revision: 9,
            clear: true,
            changes: BoundedList::new(Vec::new()).unwrap(),
        });
        assert_eq!((mirror.revision(), held(&mirror)), (Some(2), vec![(1, 4)]));
    }
}
