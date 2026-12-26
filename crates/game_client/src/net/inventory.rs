//! The local player's inventory as the server last told it (ADR 0025): a copy, changed only by
//! the server's messages. What the server tells of screens (ADR 0071) is passed on to
//! `screens`, and what the player asks of them is sent from here.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::screens::ScreenDefs;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, Container, ScreenValue, SlotAction, UiToClient, WireStack};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, MessageReceiver, MessageSender};

/// The definitions of the server's screens, from its registry snapshot: a screen's number is
/// its place among them.
#[derive(Resource, Clone, Default, Debug)]
pub(crate) struct ServerScreens(pub ScreenDefs);

/// What the server told of its screens.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub(crate) enum ScreenTold {
    Open {
        session: u16,
        screen: u16,
    },
    Value {
        session: u16,
        value: u8,
        now: ScreenValue,
    },
    Close {
        session: u16,
    },
}

/// What the player asks of screens.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub(crate) enum ScreenRequest {
    OpenInventory,
    Slot(SlotAction),
    Action { session: u16, action: u8 },
    Close { session: u16 },
}

/// What the server last told of this player's inventory.
#[derive(Resource, Default, Clone, PartialEq, Eq, Debug)]
pub struct InventoryMirror {
    /// `None` until the server has sent it.
    revision: Option<u32>,
    stacks: BTreeMap<u16, WireStack>,
}

impl InventoryMirror {
    #[cfg(test)]
    pub(crate) fn with(revision: u32, stacks: impl IntoIterator<Item = (u16, WireStack)>) -> Self {
        Self {
            revision: Some(revision),
            stacks: stacks.into_iter().collect(),
        }
    }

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

    /// Applies what is of the inventory; what is of a screen is given back.
    fn apply(&mut self, message: UiToClient) -> Option<ScreenTold> {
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
                None
            }
            // A screen's own container (a block's, later): nothing opens one yet.
            UiToClient::Slots {
                container: Container::Screen { .. },
                ..
            } => None,
            UiToClient::OpenScreen { session, screen } => {
                Some(ScreenTold::Open { session, screen })
            }
            UiToClient::ScreenValue {
                session,
                value,
                now,
            } => Some(ScreenTold::Value {
                session,
                value,
                now,
            }),
            UiToClient::CloseScreen { session } => Some(ScreenTold::Close { session }),
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<InventoryMirror>(app);
    crate::session::reset_on_leave::<ServerScreens>(app);
    // Every frame: lightyear drops unread messages in `Last`.
    app.init_resource::<InventoryMirror>()
        .init_resource::<ServerScreens>()
        .add_message::<ScreenTold>()
        .add_message::<ScreenRequest>()
        .add_systems(
            Update,
            (
                apply_inventory_messages.in_set(crate::schedule::ClientSet::Receive),
                send_screen_requests
                    .in_set(crate::schedule::ClientSet::Send)
                    // One message sender: the requests go in a fixed order.
                    .after(super::appearance::send_appearance),
            ),
        );
}

fn apply_inventory_messages(
    mut links: Query<'_, '_, &mut MessageReceiver<UiToClient>>,
    mut mirror: ResMut<'_, InventoryMirror>,
    mut told: MessageWriter<'_, ScreenTold>,
) {
    for mut receiver in &mut links {
        for message in receiver.receive() {
            if let Some(screen) = mirror.apply(message) {
                told.write(screen);
            }
        }
    }
}

/// Sends each request on the connection's intent channel (reliable, ordered).
pub(super) fn send_screen_requests(
    mut requests: MessageReader<'_, '_, ScreenRequest>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
) {
    for request in requests.read() {
        let Ok(mut sender) = senders.single_mut() else {
            debug!(?request, "no connection: screen request not sent");
            continue;
        };
        sender.send::<IntentChannel>(match request.clone() {
            ScreenRequest::OpenInventory => ClientIntent::OpenInventory,
            ScreenRequest::Slot(action) => ClientIntent::Slot(action),
            ScreenRequest::Action { session, action } => {
                ClientIntent::ScreenAction { session, action }
            }
            ScreenRequest::Close { session } => ClientIntent::CloseScreen { session },
        });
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
        // What is of a screen is passed on.
        assert_eq!(
            mirror.apply(UiToClient::OpenScreen {
                session: 1,
                screen: 0
            }),
            Some(ScreenTold::Open {
                session: 1,
                screen: 0
            })
        );
    }
}
